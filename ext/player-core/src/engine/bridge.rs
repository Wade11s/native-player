//! The TSX-facing module: `PlayerEngine` — commands in, two `Signal`
//! accessors out.
//!
//! Shape (SPEC §5.4): every command is a synchronous `#[module]` function
//! returning `Result<T, String>`, so a refusal throws a friendly `Error` in
//! JSX instead of failing silently. The two reactive channels are
//! `cx`-taking functions returning `Signal<T>` (`Promise<Accessor<T>>` in
//! TSX):
//!
//! - [`PlayerEngine::roster`] — the session list and everything that changes
//!   rarely.
//! - [`PlayerEngine::progress`] — the throttled positions only, so one
//!   playing cell's 5 Hz ticks re-run that cell's time text and scrubber.
//!
//! TSX acquires each accessor **once** (in `src/runtime/engineStore.ts`) and
//! never inside a component body: every accessor call creates a Rust effect
//! that lives until TSX releases it (`mixed.md`).
//!
//! Updates reach the signals through [`PlayerEngine::pump`] — an `async`
//! module function that runs as an NSH task on the **engine thread**, awaits
//! the [`super::queue::EventQueue`] (whose waker any thread may fire) and
//! writes the globals there. That is the only sound crossing: signals are not
//! `Send`, and a write from an mpv event thread has no reactive graph to write
//! to.
//!
//! Rust-side ownership stays in [`super::engine_handle`]'s `OnceLock`, so a
//! TSX hot reload tears down the accessor effects and nothing else: playback
//! keeps running and the re-created accessors read the surviving sessions.

use std::collections::BTreeMap;

use nsh_core::prelude::*;

use super::engine::engine_handle;
use super::model::{MediaSource, PlaybackState, SessionSnapshot, TrackKind};
use super::session::PlayerSession;

/// One session as TSX sees it: everything except the throttled position
/// channel, which is [`SessionProgressView`].
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct SessionSummary {
    /// The session id (a UUID string created by Rust).
    pub id: String,
    /// The media URI (a plain local path).
    pub uri: String,
    /// The file name to show in the cell title.
    pub title: String,
    /// `loading`, `ready`, `ended`, `error` or `closed`.
    pub status: String,
    /// `playing`, `paused` or `stopped` (the upstream `VideoInitialState`
    /// values).
    pub playback: String,
    /// The last position published to TSX, in milliseconds.
    pub position_ms: i64,
    /// The duration in milliseconds (`0` until known).
    pub duration_ms: i64,
    /// Playback speed.
    pub rate: f64,
    /// The requested volume as a percentage (may exceed the cap).
    pub volume_percent: f64,
    /// The volume cap: 100, 150 or 200 percent.
    pub volume_max_percent: u16,
    /// Whether the session is muted.
    pub muted: bool,
    /// `loop_file`, `next_file`, `previous_file`, `shuffle_file`, `pause`,
    /// `stop` or `close`.
    pub end_action: String,
    /// The loop start in milliseconds, when set.
    pub loop_start_ms: Option<i64>,
    /// The loop end in milliseconds, when set.
    pub loop_end_ms: Option<i64>,
    /// Decoded picture width in pixels (`0` for audio-only).
    pub video_width: u32,
    /// Decoded picture height in pixels.
    pub video_height: u32,
    /// The selected audio track id, when one is selected.
    pub audio_track: Option<i64>,
    /// The selected subtitle track id, when one is selected.
    pub subtitle_track: Option<i64>,
    /// A friendly error message when `status` is `error`.
    pub error: Option<String>,
    /// The load generation (bumped by `reload`).
    pub generation: u64,
}

impl From<&SessionSnapshot> for SessionSummary {
    fn from(snapshot: &SessionSnapshot) -> Self {
        Self {
            id: snapshot.id.clone(),
            uri: snapshot.uri.clone(),
            title: snapshot.title.clone(),
            status: snapshot.status.as_str().to_owned(),
            playback: snapshot.playback.as_str().to_owned(),
            position_ms: snapshot.position_ms,
            duration_ms: snapshot.duration_ms,
            rate: snapshot.rate,
            volume_percent: snapshot.volume_percent,
            volume_max_percent: snapshot.volume_max_percent,
            muted: snapshot.muted,
            end_action: snapshot.end_action.as_str().to_owned(),
            loop_start_ms: snapshot.loop_start_ms,
            loop_end_ms: snapshot.loop_end_ms,
            video_width: snapshot.video_width,
            video_height: snapshot.video_height,
            audio_track: snapshot.audio_track,
            subtitle_track: snapshot.subtitle_track,
            error: snapshot.error.clone(),
            generation: snapshot.generation,
        }
    }
}

/// The roster channel's value: every session, plus whether the engine is
/// shutting down.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct EngineRosterView {
    /// Bumped on every roster change (a debug counter; TSX needs no logic on
    /// it).
    pub revision: u64,
    /// The engine is shutting down: commands throw.
    pub shutting_down: bool,
    /// The sessions, in id order.
    pub sessions: Vec<SessionSummary>,
}

/// One entry of the throttled position channel.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct SessionProgressView {
    /// The session id.
    pub id: String,
    /// The published position in milliseconds (≤ 5 Hz while playing).
    pub position_ms: i64,
    /// The duration in milliseconds.
    pub duration_ms: i64,
    /// Whether the session is playing. A paused position never moves.
    pub playing: bool,
}

impl From<&SessionSnapshot> for SessionProgressView {
    fn from(snapshot: &SessionSnapshot) -> Self {
        Self {
            id: snapshot.id.clone(),
            position_ms: snapshot.position_ms,
            duration_ms: snapshot.duration_ms,
            playing: snapshot.playback == PlaybackState::Playing,
        }
    }
}

impl From<&super::engine::SessionProgress> for SessionProgressView {
    fn from(progress: &super::engine::SessionProgress) -> Self {
        Self {
            id: progress.id.clone(),
            position_ms: progress.position_ms,
            duration_ms: progress.duration_ms,
            playing: progress.playing,
        }
    }
}

/// The playback engine: every cell's libmpv session lives here, in Rust
/// module scope, so TSX hot reload, overlay re-renders and layout reshuffles
/// never interrupt playback.
#[module]
pub struct PlayerEngine;

#[module]
impl PlayerEngine {
    /// The sessions (id, file, transport state, volume, rate, tracks, error).
    ///
    /// Call once and keep the accessor: each call makes a Rust effect.
    pub fn roster(_cx: &mut ModuleCx) -> Signal<EngineRosterView> {
        refresh_signals();
        global::<EngineRosterView>()
    }

    /// Only the throttled positions, so a playing cell's 5 Hz ticks re-run
    /// that cell's time text and scrubber and nothing else.
    pub fn progress(_cx: &mut ModuleCx) -> Signal<Vec<SessionProgressView>> {
        refresh_signals();
        global::<Vec<SessionProgressView>>()
    }

    /// Apply pending backend changes to the two signals. Resolves (with the
    /// number of coalesced notifications) once something changed.
    ///
    /// The store runs this in a loop for the app's life; it is a task on the
    /// engine thread, so it is where signals may be written.
    pub async fn pump() -> u32 {
        let tokens = engine_handle().queue().wait().await;
        refresh_signals();
        u32::try_from(tokens).unwrap_or(u32::MAX)
    }

    /// The roster as a plain value: for a first paint and for tests.
    pub fn snapshot() -> Vec<SessionSummary> {
        engine_handle()
            .roster()
            .sessions
            .iter()
            .map(SessionSummary::from)
            .collect()
    }

    /// Open `uri` in a new session and return its id (a UUID created in Rust).
    ///
    /// `options_json` is a JSON object of per-file mpv option strings
    /// (`{"hwdec":"auto"}`); omit it for local files. The session starts
    /// playing, like a dropped file in upstream GridPlayer.
    pub fn create_session(uri: String, options_json: Option<String>) -> Result<String, String> {
        let options = parse_options(options_json)?;
        let source = MediaSource::with_options(uri, options).map_err(message)?;
        engine_handle()
            .open_session(source, true)
            .map_err(message)
    }

    /// Open `uri` but leave it paused: the first frame is decoded, nothing is
    /// heard, which is what an automated verification run needs.
    pub fn create_session_paused(
        uri: String,
        options_json: Option<String>,
    ) -> Result<String, String> {
        let options = parse_options(options_json)?;
        let source = MediaSource::with_options(uri, options).map_err(message)?;
        engine_handle()
            .open_session(source, false)
            .map_err(message)
    }

    /// Close one session: its backend shuts down with a bounded wait, and the
    /// cell leaves the roster.
    pub fn close_session(id: String) -> Result<(), String> {
        engine_handle().close_session(&id).map_err(message)
    }

    /// Close every session.
    pub fn close_all() {
        engine_handle().close_all();
    }

    /// Start (or resume) playback.
    pub fn play(id: String) -> Result<(), String> {
        session(&id)?.play().map_err(message)
    }

    /// Pause.
    pub fn pause(id: String) -> Result<(), String> {
        session(&id)?.pause().map_err(message)
    }

    /// Flip between playing and paused.
    pub fn toggle_pause(id: String) -> Result<(), String> {
        session(&id)?.toggle_pause().map_err(message)
    }

    /// Stop playback, keeping the file loaded.
    pub fn stop(id: String) -> Result<(), String> {
        session(&id)?.stop().map_err(message)
    }

    /// Seek to an absolute position in milliseconds.
    pub fn seek_absolute(id: String, position_ms: i64, exact: bool) -> Result<(), String> {
        session(&id)?
            .seek_absolute_ms(position_ms, exact)
            .map_err(message)
    }

    /// Seek by a relative delta in milliseconds.
    pub fn seek_relative(id: String, delta_ms: i64, exact: bool) -> Result<(), String> {
        session(&id)?
            .seek_relative_ms(delta_ms, exact)
            .map_err(message)
    }

    /// Reload the current file (a new generation, so stale events are
    /// discarded).
    pub fn reload(id: String) -> Result<(), String> {
        session(&id)?.reload().map_err(message)
    }

    /// Set the requested volume in percent (the cap still applies).
    pub fn set_volume_percent(id: String, percent: f64) -> Result<(), String> {
        session(&id)?.set_volume_percent(percent).map_err(message)
    }

    /// Set the volume as the upstream multiplier (`1.0` = 100 %).
    pub fn set_volume_multiplier(id: String, multiplier: f64) -> Result<(), String> {
        session(&id)?
            .set_volume_multiplier(multiplier)
            .map_err(message)
    }

    /// Set the volume cap: 100, 150 or 200 percent.
    pub fn set_volume_max(id: String, percent: u16) -> Result<(), String> {
        session(&id)?.set_volume_max(percent).map_err(message)
    }

    /// Mute or unmute.
    pub fn set_muted(id: String, muted: bool) -> Result<(), String> {
        session(&id)?.set_muted(muted).map_err(message)
    }

    /// Flip the mute flag.
    pub fn toggle_mute(id: String) -> Result<(), String> {
        session(&id)?.toggle_mute().map_err(message)
    }

    /// Set the playback speed (clamped to 0.2–12.0).
    pub fn set_rate(id: String, rate: f64) -> Result<(), String> {
        session(&id)?.set_rate(rate).map_err(message)
    }

    /// Store the A-B loop range in milliseconds; `null` clears a side.
    pub fn set_loop_range(
        id: String,
        start_ms: Option<i64>,
        end_ms: Option<i64>,
    ) -> Result<(), String> {
        session(&id)?
            .set_loop_range(start_ms, end_ms)
            .map_err(message)
    }

    /// Clear both loop bounds.
    pub fn clear_loop(id: String) -> Result<(), String> {
        session(&id)?.clear_loop().map_err(message)
    }

    /// Set the end-of-file action (`loop_file`, `pause`, `stop`, `close`, and
    /// the list-navigation values issue #9 handles).
    pub fn set_end_action(id: String, action: String) -> Result<(), String> {
        let action = super::model::VideoEndAction::parse(&action).map_err(message)?;
        session(&id)?.set_end_action(action).map_err(message)
    }

    /// Select a track: `kind` is `audio` or `subtitle`, `track_id` `null`
    /// disables it.
    pub fn select_track(
        id: String,
        kind: String,
        track_id: Option<i64>,
    ) -> Result<(), String> {
        let kind = match kind.as_str() {
            "audio" => TrackKind::Audio,
            "subtitle" => TrackKind::Subtitle,
            other => return Err(format!("`{other}` is not `audio` or `subtitle`")),
        };
        session(&id)?
            .select_track(kind, track_id)
            .map_err(message)
    }

    /// Set the hardware decoding mode (`hwdec`) and lookahead frames on a live session.
    pub fn set_decode_mode(id: String, hwdec: String, extra_frames: String) -> Result<(), String> {
        const ALLOWED_HWDEC: &[&str] = &[
            "no",
            "auto",
            "auto-safe",
            "auto-copy",
            "videotoolbox",
            "videotoolbox-copy",
        ];
        if !ALLOWED_HWDEC.contains(&hwdec.as_str()) {
            return Err(format!("unsupported hwdec value `{hwdec}`"));
        }
        let frames: u32 = extra_frames
            .trim()
            .parse()
            .map_err(|_| format!("hwdec-extra-frames must be a number: `{extra_frames}`"))?;
        if frames > 64 {
            return Err(format!("hwdec-extra-frames out of range (0..=64): {frames}"));
        }
        let s = session(&id)?;
        s.set_av_property("hwdec", &hwdec).map_err(message)?;
        s.set_av_property("hwdec-extra-frames", &frames.to_string())
            .map_err(message)
    }

    /// Set an allowlisted mpv property on a live session.
    pub fn set_property(id: String, name: String, value: String) -> Result<(), String> {
        if !ALLOWED_SESSION_OPTIONS.contains(&name.as_str()) {
            return Err(format!("mpv property `{name}` is not allowed"));
        }
        session(&id)?
            .set_av_property(&name, &value)
            .map_err(message)
    }

    /// The quit hook: mark everything closing and return at once (well under
    /// NSH's 200 ms `Application.on("quit")` budget). The OS finishes the
    /// teardown; libmpv is never called synchronously here.
    pub fn shutdown_nonblocking() {
        engine_handle().shutdown_nonblocking();
    }
}

/// One session by id, with the bridge's friendly message.
fn session(id: &str) -> Result<std::sync::Arc<PlayerSession>, String> {
    engine_handle().session(id).map_err(message)
}

/// Session errors are already user-readable (`SessionError`'s `Display`).
fn message(error: super::model::SessionError) -> String {
    error.to_string()
}

/// Allowlisted per-file mpv option names accepted from `options_json`.
const ALLOWED_SESSION_OPTIONS: &[&str] = &[
    "af",
    "aid",
    "ao",
    "brightness",
    "contrast",
    "end",
    "gamma",
    "hue",
    "hwdec",
    "hwdec-codecs",
    "hwdec-extra-frames",
    "keep-open",
    "loop-file",
    "mute",
    "pause",
    "saturation",
    "sid",
    "speed",
    "start",
    "sub-visibility",
    "vf",
    "video-aspect-override",
    "video-rotate",
    "vo",
    "volume",
    "volume-max",
];

/// `{"hwdec":"auto"}` → the `MediaSource` option pairs.
fn parse_options(options_json: Option<String>) -> Result<Vec<(String, String)>, String> {
    let Some(json) = options_json else {
        return Ok(Vec::new());
    };
    if json.trim().is_empty() {
        return Ok(Vec::new());
    }
    let parsed: BTreeMap<String, String> = serde_json::from_str(&json)
        .map_err(|error| format!("per-file options must be a JSON object of strings: {error}"))?;
    for key in parsed.keys() {
        if !ALLOWED_SESSION_OPTIONS.contains(&key.as_str()) {
            return Err(format!("per-file mpv option `{key}` is not allowed"));
        }
    }
    Ok(parsed.into_iter().collect())
}

/// Write whatever changed into the two globals TSX reads.
///
/// Runs on the engine thread only (an op, or the pump task): `global::<T>()`
/// panics off it, which is the soundness guard NSH gives us for free.
fn refresh_signals() {
    let updates = engine_handle().take_updates();
    if let Some(roster) = updates.roster {
        let view = EngineRosterView {
            revision: roster.revision,
            shutting_down: roster.shutting_down,
            sessions: roster.sessions.iter().map(SessionSummary::from).collect(),
        };
        global::<EngineRosterView>().set(view);
    }
    if let Some(progress) = updates.progress {
        let view: Vec<SessionProgressView> = progress.iter().map(SessionProgressView::from).collect();
        global::<Vec<SessionProgressView>>().set(view);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::model::SessionStatus;

    #[test]
    fn options_json_parses_into_pairs_and_rejects_other_shapes() {
        assert_eq!(parse_options(None).expect("none"), Vec::new());
        assert_eq!(parse_options(Some("  ".into())).expect("blank"), Vec::new());
        let pairs = parse_options(Some(r#"{"hwdec":"auto","vo":""}"#.into())).expect("object");
        assert_eq!(
            pairs,
            vec![
                ("hwdec".to_owned(), "auto".to_owned()),
                ("vo".to_owned(), String::new()),
            ]
        );
        assert!(parse_options(Some("[1,2]".into())).is_err());
        assert!(parse_options(Some(r#"{"hwdec":1}"#.into())).is_err());
        for dangerous in [
            r#"{"ytdl":"yes"}"#,
            r#"{"script":"/tmp/evil.lua"}"#,
            r#"{"scripts":"/tmp/evil"}"#,
            r#"{"stream-record":"/tmp/out.mkv"}"#,
            r#"{"ao-pcm-file":"/tmp/out.wav"}"#,
            r#"{"config":"yes"}"#,
        ] {
            assert!(
                parse_options(Some(dangerous.into())).is_err(),
                "expected rejection for {dangerous}"
            );
        }
    }

    #[test]
    fn a_snapshot_becomes_the_camel_case_view() {
        let snapshot = SessionSnapshot {
            id: "id-1".into(),
            uri: "/tmp/clip.mp4".into(),
            title: "clip.mp4".into(),
            status: SessionStatus::Ready,
            playback: PlaybackState::Playing,
            position_ms: 1500,
            live_position_ms: 1600,
            duration_ms: 30_000,
            rate: 1.5,
            volume_percent: 80.0,
            volume_max_percent: 150,
            muted: true,
            end_action: super::super::model::VideoEndAction::LoopFile,
            loop_start_ms: Some(1000),
            loop_end_ms: None,
            video_width: 1920,
            video_height: 1080,
            audio_track: Some(1),
            subtitle_track: None,
            error: None,
            generation: 3,
        };
        let view = SessionSummary::from(&snapshot);
        assert_eq!(view.status, "ready");
        assert_eq!(view.playback, "playing");
        assert_eq!(view.end_action, "loop_file");
        assert_eq!(view.loop_start_ms, Some(1000));
        assert_eq!(view.loop_end_ms, None);
        assert_eq!(view.generation, 3);
        // The published position, never the live one: the throttle is what
        // TSX sees.
        assert_eq!(view.position_ms, 1500);

        let progress = SessionProgressView::from(&snapshot);
        assert!(progress.playing);
        assert_eq!(progress.position_ms, 1500);
    }
}
