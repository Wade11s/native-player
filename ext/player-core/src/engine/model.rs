//! The session model: what a cell plays, how it plays, and the units that
//! cross the Rust → TSX bridge.
//!
//! Times are integer milliseconds everywhere (SPEC §5.4): libmpv's
//! `time-pos`/`duration` seconds are divided by 1000 exactly once, at the
//! backend boundary in [`super::real`]. Playback-state strings are the
//! upstream `VideoInitialState` values (`playing`/`paused`/`stopped`) and the
//! transient runtime statuses (`loading`/`ready`/`ended`/`error`) are kept
//! apart from them, because a paused session can be loading its next file and
//! an ended session can be paused on its last frame (SPEC §7.7).
//!
//! Volume follows the upstream model in SPEC §6.4: the persisted `volume`
//! setting is a **multiplier** (`1.0` = 100 %) while mpv's `volume` property
//! and the UI take **percent**. [`volume_multiplier_to_percent`] and
//! [`volume_percent_to_multiplier`] are the only conversion, and the played
//! volume is `min(requested, volume_max)` so lowering the cap never destroys
//! the user's requested level (SPEC §6.3).

use std::fmt;
use std::path::Path;

/// Upstream `MIN_RATE` (`gridplayer/models/video.py`): slowest allowed speed.
pub const MIN_RATE: f64 = 0.2;
/// Upstream `MAX_RATE`: fastest allowed speed.
pub const MAX_RATE: f64 = 12.0;
/// Upstream `VOLUME_MAXIMUMS`: the only volume caps the UI offers.
pub const VOLUME_MAXIMUMS: [u16; 3] = [100, 150, 200];
/// The default cap (`video_defaults/volume_max = 100`).
pub const DEFAULT_VOLUME_MAX_PERCENT: u16 = 100;
/// The default **requested** volume: the upstream `video_defaults/volume`
/// multiplier `1.0` as a percent (`volume_multiplier_to_percent(1.0)`), not
/// the cap it happens to equal today. mpv's own default `volume-max` is
/// raised to [`VOLUME_MAXIMUMS`]' maximum at handle creation, so this value
/// is what a new session actually plays.
pub const DEFAULT_VOLUME_PERCENT: f64 = 100.0;
/// The highest requested volume a UI control may ask for.
pub const MAX_VOLUME_PERCENT: f64 = 200.0;
/// Upstream `video_defaults/end_action`: repeat the current file.
pub const DEFAULT_END_ACTION: VideoEndAction = VideoEndAction::LoopFile;
/// Upstream `video_defaults/muted = true`: a new video starts muted.
pub const DEFAULT_MUTED: bool = true;
/// Upstream `video_defaults/rate = 1.0`.
pub const DEFAULT_RATE: f64 = 1.0;

/// One cell's media: the `MediaSource` seam of SPEC §5.6.
///
/// For local playback `uri` is a plain absolute path — libmpv's `loadfile`
/// accepts one directly, and passing a plain path avoids the URL-encoding
/// pitfalls of `#`, `%` and `?` in file names (SPEC §5.6). A `file://` URI is
/// decoded to that same plain path at intake; any other scheme is refused
/// here, so a streaming URL can never reach mpv by accident.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaSource {
    /// A local plain path (or, in a future phase, a direct media URL).
    pub uri: String,
    /// Per-file mpv options (`key`, `value`). Empty for local files.
    pub options: Vec<(String, String)>,
}

impl MediaSource {
    /// Rejects non-local URIs, `file://` URLs with remote hosts or embedded
    /// schemes, NUL bytes, mpv's `"-"` stdin token, and pseudo-protocol prefixes.
    pub fn local(uri: impl Into<String>) -> Result<Self, SessionError> {
        let uri = uri.into();
        if uri.trim().is_empty() {
            return Err(SessionError::EmptyUri);
        }
        if uri.contains('\0') {
            return Err(SessionError::MalformedUri("NUL byte in media URI".to_owned()));
        }
        match uri.find("://") {
            Some(scheme_end) => {
                let scheme = &uri[..scheme_end];
                if !scheme.eq_ignore_ascii_case("file") {
                    return Err(SessionError::UnsupportedScheme(scheme.to_owned()));
                }
                let rest = &uri[scheme_end + 3..];
                let raw_path = if rest.starts_with('/') {
                    rest
                } else if rest.len() >= 9
                    && rest[..9].eq_ignore_ascii_case("localhost")
                    && rest.as_bytes().get(9) == Some(&b'/')
                {
                    &rest[9..]
                } else if rest.is_empty() || rest.eq_ignore_ascii_case("localhost") {
                    return Err(SessionError::EmptyUri);
                } else {
                    return Err(SessionError::UnsupportedScheme(
                        "file (remote authority)".to_owned(),
                    ));
                };
                let path = percent_decode(raw_path)?;
                if path.trim().is_empty() {
                    return Err(SessionError::EmptyUri);
                }
                if path.contains('\0') {
                    return Err(SessionError::MalformedUri("NUL byte in decoded file URI".to_owned()));
                }
                if !path.starts_with('/') {
                    return Err(SessionError::MalformedUri(
                        "decoded file URI path must be absolute".to_owned(),
                    ));
                }
                if path.contains("://") {
                    return Err(SessionError::UnsupportedScheme(
                        "embedded scheme in file URI".to_owned(),
                    ));
                }
                Ok(Self {
                    uri: path,
                    options: Vec::new(),
                })
            }
            None => {
                let trimmed = uri.trim();
                if trimmed == "-" {
                    return Err(SessionError::UnsupportedScheme("stdin (-)".to_owned()));
                }
                if has_disallowed_protocol_prefix(&uri) {
                    let prefix = uri.split(':').next().unwrap_or("unknown");
                    return Err(SessionError::UnsupportedScheme(prefix.to_owned()));
                }
                Ok(Self {
                    uri,
                    options: Vec::new(),
                })
            }
        }
    }

    /// A local source with per-file options applied at load time.
    pub fn with_options(
        uri: impl Into<String>,
        options: Vec<(String, String)>,
    ) -> Result<Self, SessionError> {
        let mut source = Self::local(uri)?;
        source.options = options;
        Ok(source)
    }

    /// The file name shown in the overlay title.
    pub fn display_name(&self) -> String {
        Path::new(&self.uri)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.uri.clone())
    }
}

/// Whether the session is playing, paused, or stopped — the upstream
/// `VideoInitialState` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackState {
    /// Playing.
    Playing,
    /// Paused (including paused on the last frame of an ended file).
    Paused,
    /// Stopped: the file is loaded but not playing.
    Stopped,
}

impl PlaybackState {
    /// The exact upstream enum string.
    pub fn as_str(self) -> &'static str {
        match self {
            PlaybackState::Playing => "playing",
            PlaybackState::Paused => "paused",
            PlaybackState::Stopped => "stopped",
        }
    }

    /// Parse one upstream enum string.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "playing" => Some(PlaybackState::Playing),
            "paused" => Some(PlaybackState::Paused),
            "stopped" => Some(PlaybackState::Stopped),
            _ => None,
        }
    }
}

impl fmt::Display for PlaybackState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The transient runtime status of a session: what the cell's overlay shows
/// on top of the playback state (spinner, picture, error banner, last frame).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    /// The file is opening: show the spinner, never a black hole.
    Loading,
    /// A file is decoded and playable.
    Ready,
    /// The file reached its end; the end action decides what happens next.
    Ended,
    /// Playback failed; [`SessionSnapshot::error`] carries the reason.
    Error,
    /// The session was closed (or its mpv core shut down); commands are
    /// refused from here on.
    Closed,
}

impl SessionStatus {
    /// The bridge string (`loading`, `ready`, `ended`, `error`, `closed`).
    pub fn as_str(self) -> &'static str {
        match self {
            SessionStatus::Loading => "loading",
            SessionStatus::Ready => "ready",
            SessionStatus::Ended => "ended",
            SessionStatus::Error => "error",
            SessionStatus::Closed => "closed",
        }
    }
}

impl fmt::Display for SessionStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What to do when the current file ends (upstream `VideoEndAction`,
/// SPEC §7.7). The navigation values are carried by the model now and handled
/// by the list/folder work (issue #9); the per-cell values work here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub enum VideoEndAction {
    /// Repeat the current file from its beginning (or `loop_start`).
    LoopFile,
    /// Advance to the cell's next list entry (issue #9).
    NextFile,
    /// Go back to the session's previous list entry (issue #9).
    PreviousFile,
    /// Advance to a random list entry (issue #9).
    ShuffleFile,
    /// Hold the last frame, paused.
    Pause,
    /// Stop the session; the file stays loaded.
    Stop,
    /// Close the session (the cell becomes empty).
    Close,
}

impl VideoEndAction {
    /// The exact upstream enum string.
    pub fn as_str(self) -> &'static str {
        match self {
            VideoEndAction::LoopFile => "loop_file",
            VideoEndAction::NextFile => "next_file",
            VideoEndAction::PreviousFile => "previous_file",
            VideoEndAction::ShuffleFile => "shuffle_file",
            VideoEndAction::Pause => "pause",
            VideoEndAction::Stop => "stop",
            VideoEndAction::Close => "close",
        }
    }

    /// Parse an upstream enum string (friendly error for anything else).
    pub fn parse(text: &str) -> Result<Self, SessionError> {
        match text {
            "loop_file" => Ok(VideoEndAction::LoopFile),
            "next_file" => Ok(VideoEndAction::NextFile),
            "previous_file" => Ok(VideoEndAction::PreviousFile),
            "shuffle_file" => Ok(VideoEndAction::ShuffleFile),
            "pause" => Ok(VideoEndAction::Pause),
            "stop" => Ok(VideoEndAction::Stop),
            "close" => Ok(VideoEndAction::Close),
            other => Err(SessionError::InvalidEndAction(other.to_owned())),
        }
    }

    /// Whether the action only affects this cell (so P1.1 can run it).
    pub fn is_per_cell(self) -> bool {
        matches!(
            self,
            VideoEndAction::LoopFile | VideoEndAction::Pause | VideoEndAction::Stop
        ) || self == VideoEndAction::Close
    }
}

impl fmt::Display for VideoEndAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Which track list a selection applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackKind {
    /// `aid`.
    Audio,
    /// `sid`.
    Subtitle,
}

impl TrackKind {
    /// The mpv property the backend sets.
    pub fn property(self) -> &'static str {
        match self {
            TrackKind::Audio => "aid",
            TrackKind::Subtitle => "sid",
        }
    }
}

/// Why a command was refused (or a session could not open).
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SessionError {
    /// The session is closing or closed: no command may touch the handle.
    #[error("session `{id}` is closed")]
    Closed {
        /// The session id.
        id: String,
    },
    /// No session has that id.
    #[error("no session with id `{id}`")]
    UnknownSession {
        /// The session id the caller used.
        id: String,
    },
    /// The engine is shutting down.
    #[error("the player engine is shutting down")]
    ShuttingDown,
    /// An empty URI.
    #[error("no media URI was given")]
    EmptyUri,
    /// A non-local URI: NativePlayer is local-only (SPEC §2.2, §5.6).
    #[error("`{0}://` playback is not supported: NativePlayer plays local files only")]
    UnsupportedScheme(String),
    /// A malformed `file://` URI (bad percent escape).
    #[error("malformed file URI: {0}")]
    MalformedUri(String),
    /// Not an end action value.
    #[error("`{0}` is not a video end action")]
    InvalidEndAction(String),
    /// Not one of [`VOLUME_MAXIMUMS`].
    #[error("volume cap must be one of 100, 150, 200 (got {0})")]
    InvalidVolumeMax(u16),
    /// A loop range whose end is before its start.
    #[error("loop end ({end} ms) is before loop start ({start} ms)")]
    InvalidLoopRange {
        /// Loop start in milliseconds.
        start: i64,
        /// Loop end in milliseconds.
        end: i64,
    },
    /// The backend (libmpv) refused the call.
    #[error("player backend: {0}")]
    Backend(#[from] BackendError),
    /// The backend could not be created (no libmpv, out of memory).
    #[error("cannot start the player: {0}")]
    BackendUnavailable(String),
}

/// An error libmpv reported, with its numeric code and `mpv_error_string`
/// text (SPEC §7.3: human-readable messages, never bare codes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackendError {
    /// The negative mpv error code, or `0` for an error we made ourselves.
    pub code: i32,
    /// Human-readable text (`mpv_error_string` when available).
    pub message: String,
}

impl BackendError {
    /// An error with an mpv code.
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// An error about the backend itself (no code).
    pub fn local(message: impl Into<String>) -> Self {
        Self {
            code: 0,
            message: message.into(),
        }
    }
}

impl fmt::Display for BackendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for BackendError {}

/// A point-in-time view of one session — the source of the bridge DTO.
///
/// This is a Rust value, not a bridge type: the JSON-facing DTO lives in
/// [`super::bridge`], so the runtime model never depends on the bridge's
/// naming rules (SPEC §5.4).
#[derive(Debug, Clone, PartialEq)]
pub struct SessionSnapshot {
    /// The session id (a UUID string created by Rust).
    pub id: String,
    /// The media source's URI (plain local path).
    pub uri: String,
    /// The file name for the overlay title.
    pub title: String,
    /// The transient runtime status.
    pub status: SessionStatus,
    /// Playing / paused / stopped.
    pub playback: PlaybackState,
    /// The last position published to TSX (≤ 5 Hz while playing).
    pub position_ms: i64,
    /// The live position, as of the last backend report.
    pub live_position_ms: i64,
    /// Total duration in ms (`0` until known).
    pub duration_ms: i64,
    /// Playback speed.
    pub rate: f64,
    /// The requested volume in percent (may exceed the cap).
    pub volume_percent: f64,
    /// The volume cap in percent (100/150/200).
    pub volume_max_percent: u16,
    /// Whether the session is muted.
    pub muted: bool,
    /// What to do at end of file.
    pub end_action: VideoEndAction,
    /// Loop start in ms, if set.
    pub loop_start_ms: Option<i64>,
    /// Loop end in ms, if set.
    pub loop_end_ms: Option<i64>,
    /// Decoded video width in pixels (`0` for audio-only).
    pub video_width: u32,
    /// Decoded video height in pixels.
    pub video_height: u32,
    /// The selected audio track id, or `None` for "no".
    pub audio_track: Option<i64>,
    /// The selected subtitle track id, or `None` for "no".
    pub subtitle_track: Option<i64>,
    /// A friendly error message when [`SessionStatus::Error`].
    pub error: Option<String>,
    /// The load generation: every reload and every new file bumps it, and
    /// events stamped with an older one are discarded.
    pub generation: u64,
}

impl SessionSnapshot {
    /// The volume libmpv actually plays: `min(requested, cap)`, as a percent.
    pub fn played_volume_percent(&self) -> f64 {
        self.volume_percent.min(f64::from(self.volume_max_percent))
    }

    /// The requested volume as the upstream multiplier (`1.0` = 100 %).
    pub fn volume_multiplier(&self) -> f64 {
        volume_percent_to_multiplier(self.volume_percent)
    }
}

/// Convert the upstream `volume` multiplier to the percent mpv and the UI use.
pub fn volume_multiplier_to_percent(multiplier: f64) -> f64 {
    multiplier * 100.0
}

/// Convert a percent volume to the upstream `volume` multiplier.
pub fn volume_percent_to_multiplier(percent: f64) -> f64 {
    percent / 100.0
}

/// Clamp a requested speed into [`MIN_RATE`]..=[`MAX_RATE`] (non-finite values
/// fall back to the default, so a NaN can never reach mpv).
pub fn clamp_rate(rate: f64) -> f64 {
    if !rate.is_finite() {
        return DEFAULT_RATE;
    }
    rate.clamp(MIN_RATE, MAX_RATE)
}

/// The lowest volume cap a session accepts.
pub fn is_valid_volume_max(percent: u16) -> bool {
    VOLUME_MAXIMUMS.contains(&percent)
}

/// True if a plain string (not starting with `/`) uses an mpv pseudo-protocol
/// or bare `file:` prefix rather than a local filesystem path.
fn has_disallowed_protocol_prefix(uri: &str) -> bool {
    if uri.starts_with('/') {
        return false;
    }
    let Some((prefix, _)) = uri.split_once(':') else {
        return false;
    };
    matches!(
        prefix.to_ascii_lowercase().as_str(),
        "file"
            | "edl"
            | "ytdl"
            | "av"
            | "fd"
            | "fdclose"
            | "memory"
            | "hex"
            | "lavf"
            | "mf"
            | "archive"
            | "appending"
            | "slice"
            | "null"
            | "http"
            | "https"
            | "rtsp"
            | "rtmp"
            | "ftp"
            | "smb"
            | "sftp"
            | "mms"
            | "mmsh"
            | "rtp"
            | "srt"
    )
}

/// Decode `%XX` escapes in a `file://` URI path (`%23` → `#`, `%25` → `%`).
fn percent_decode(input: &str) -> Result<String, SessionError> {
    if !input.contains('%') {
        return Ok(input.to_owned());
    }
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = bytes.get(index + 1..index + 3).ok_or_else(|| {
                SessionError::MalformedUri(format!("truncated escape at byte {index}"))
            })?;
            let text = std::str::from_utf8(hex).map_err(|_| {
                SessionError::MalformedUri(format!("bad escape at byte {index}"))
            })?;
            let value = u8::from_str_radix(text, 16).map_err(|_| {
                SessionError::MalformedUri(format!("bad escape `%{text}` at byte {index}"))
            })?;
            out.push(value);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).map_err(|error| SessionError::MalformedUri(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_path_is_taken_as_it_is() {
        let source = MediaSource::local("/Users/me/Clips/a #b %c?.mp4").expect("local path");
        assert_eq!(source.uri, "/Users/me/Clips/a #b %c?.mp4");
        assert!(source.options.is_empty());
        assert_eq!(source.display_name(), "a #b %c?.mp4");
    }

    #[test]
    fn a_file_uri_is_decoded_to_a_plain_path() {
        let source = MediaSource::local("file:///Users/me/a%20b%23c%25.mp4").expect("file uri");
        assert_eq!(source.uri, "/Users/me/a b#c%.mp4");
        let localhost = MediaSource::local("file://localhost/tmp/x.mp4").expect("localhost");
        assert_eq!(localhost.uri, "/tmp/x.mp4");
    }

    #[test]
    fn a_network_uri_is_refused_with_a_friendly_message() {
        let error = MediaSource::local("https://example.com/a.m3u8").expect_err("refused");
        assert!(matches!(error, SessionError::UnsupportedScheme(ref scheme) if scheme == "https"));
        assert!(error.to_string().contains("local files only"));

        let error = MediaSource::local("rtsp://example.com/a").expect_err("refused");
        assert!(error.to_string().contains("rtsp://"));
    }

    #[test]
    fn an_empty_uri_is_refused() {
        assert_eq!(
            MediaSource::local("   ").expect_err("empty"),
            SessionError::EmptyUri
        );
        assert_eq!(
            MediaSource::local("file://").expect_err("empty file uri"),
            SessionError::EmptyUri
        );
    }

    #[test]
    fn a_malformed_escape_is_structured_not_a_panic() {
        let error = MediaSource::local("file:///tmp/a%zz.mp4").expect_err("bad escape");
        assert!(matches!(error, SessionError::MalformedUri(_)));
        let truncated = MediaSource::local("file:///tmp/a%2").expect_err("truncated");
        assert!(matches!(truncated, SessionError::MalformedUri(_)));
    }

    #[test]
    fn file_uri_smuggling_and_pseudo_protocols_are_rejected() {
        assert_eq!(
            MediaSource::local("file:///tmp/ok.mp4").expect("local file uri").uri,
            "/tmp/ok.mp4"
        );
        assert_eq!(
            MediaSource::local("file://localhost/tmp/ok.mp4")
                .expect("localhost file uri")
                .uri,
            "/tmp/ok.mp4"
        );
        for bad in [
            "file://https://attacker.com/live.m3u8",
            "file://%68%74%74%70://attacker.com/live.m3u8",
            "file:///tmp/https://attacker.com/live.m3u8",
            "file://evil.com/share/a.mp4",
            "file:///tmp/a%00b.mp4",
            "/tmp/a\0b.mp4",
            "-",
            " - ",
            "file:/tmp/a.mp4",
            "file:https://attacker.com/live.m3u8",
            "edl://foo",
            "ytdl:abc",
        ] {
            assert!(
                MediaSource::local(bad).is_err(),
                "expected rejection for {bad:?}"
            );
        }
    }

    #[test]
    fn playback_state_strings_are_the_upstream_ones() {
        for (state, text) in [
            (PlaybackState::Playing, "playing"),
            (PlaybackState::Paused, "paused"),
            (PlaybackState::Stopped, "stopped"),
        ] {
            assert_eq!(state.as_str(), text);
            assert_eq!(PlaybackState::parse(text), Some(state));
        }
        assert_eq!(PlaybackState::parse("Playing"), None);
    }

    #[test]
    fn every_end_action_round_trips_and_legacy_strings_are_rejected() {
        for action in [
            VideoEndAction::LoopFile,
            VideoEndAction::NextFile,
            VideoEndAction::PreviousFile,
            VideoEndAction::ShuffleFile,
            VideoEndAction::Pause,
            VideoEndAction::Stop,
            VideoEndAction::Close,
        ] {
            assert_eq!(VideoEndAction::parse(action.as_str()), Ok(action));
        }
        // Legacy names are migrated by the playlist codec (§6.5), never here.
        assert!(VideoEndAction::parse("none").is_err());
        assert!(VideoEndAction::parse("loop").is_err());
    }

    #[test]
    fn per_cell_end_actions_are_the_ones_p1_1_runs() {
        assert!(VideoEndAction::LoopFile.is_per_cell());
        assert!(VideoEndAction::Pause.is_per_cell());
        assert!(VideoEndAction::Stop.is_per_cell());
        assert!(VideoEndAction::Close.is_per_cell());
        assert!(!VideoEndAction::NextFile.is_per_cell());
        assert!(!VideoEndAction::ShuffleFile.is_per_cell());
    }

    #[test]
    fn volume_multiplier_and_percent_are_inverse() {
        assert_eq!(volume_multiplier_to_percent(1.0), 100.0);
        assert_eq!(volume_percent_to_multiplier(100.0), 1.0);
        // The default requested volume is the multiplier 1.0, never the cap.
        assert_eq!(volume_multiplier_to_percent(1.0), DEFAULT_VOLUME_PERCENT);
        assert_eq!(volume_percent_to_multiplier(DEFAULT_VOLUME_PERCENT), 1.0);
        assert!((volume_percent_to_multiplier(2.0) - 0.02).abs() < f64::EPSILON);
        assert!((volume_multiplier_to_percent(0.5) - 50.0).abs() < f64::EPSILON);
    }

    #[test]
    fn rate_bounds_clamp_and_reject_nan() {
        assert_eq!(clamp_rate(0.1), MIN_RATE);
        assert_eq!(clamp_rate(99.0), MAX_RATE);
        assert_eq!(clamp_rate(1.75), 1.75);
        assert_eq!(clamp_rate(f64::NAN), DEFAULT_RATE);
        assert_eq!(clamp_rate(f64::INFINITY), DEFAULT_RATE);
    }

    #[test]
    fn only_the_three_offered_volume_caps_are_valid() {
        assert!(is_valid_volume_max(100));
        assert!(is_valid_volume_max(150));
        assert!(is_valid_volume_max(200));
        assert!(!is_valid_volume_max(0));
        assert!(!is_valid_volume_max(175));
    }

    #[test]
    fn the_played_volume_never_exceeds_the_cap_but_the_request_survives() {
        let snapshot = SessionSnapshot {
            id: "s".into(),
            uri: "/tmp/a.mp4".into(),
            title: "a.mp4".into(),
            status: SessionStatus::Ready,
            playback: PlaybackState::Playing,
            position_ms: 0,
            live_position_ms: 0,
            duration_ms: 0,
            rate: 1.0,
            volume_percent: 180.0,
            volume_max_percent: 100,
            muted: false,
            end_action: VideoEndAction::LoopFile,
            loop_start_ms: None,
            loop_end_ms: None,
            video_width: 0,
            video_height: 0,
            audio_track: None,
            subtitle_track: None,
            error: None,
            generation: 1,
        };
        assert_eq!(snapshot.played_volume_percent(), 100.0);
        assert!((snapshot.volume_multiplier() - 1.8).abs() < f64::EPSILON);
    }
}
