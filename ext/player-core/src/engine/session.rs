//! One cell's session: state machine, command serialization, position
//! throttling, and the end-of-file actions that only affect this cell.
//!
//! The rules this type enforces, from SPEC §7.3 and the upstream
//! `mpv_player/player.py` it mirrors:
//!
//! - **One command lock** (`_telling`) per session. Every command and every
//!   backend callback takes [`PlayerSession::core`] and checks `is_closing`
//!   **inside** the lock before touching the backend (SPEC §7.3.1), so a
//!   command that raced a close can never reach a destroyed handle.
//! - **One generation counter.** A reload or a replaced file bumps it; an
//!   event stamped with an older generation is counted (`stale_events`) and
//!   dropped, so a late `time-pos` from the previous file can never rewind
//!   the new one's position.
//! - **Position reporting at ≤ 5 Hz** while playing (upstream
//!   `TIME_REPORT_MS = 200`), flushed immediately on pause/play, seek
//!   completion, rate change, file load and end of file (SPEC §7.3.4). The
//!   throttle lives here, not in the backend, so `cargo test` proves it with
//!   an injected clock and no libmpv.
//! - **Never hold the lock across a callback into TSX**: a change sets a
//!   "dirty" flag and, after the lock is released, calls the engine's
//!   notifier — which only pushes a token to a queue another thread drains.
//!
//! The clock is an argument (`now: Instant`), never read inside the state
//! machine, so every rule above is deterministic in tests.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::ffi::MpvHandle;

use super::backend::{BackendEvent, BackendEventKind, EndFileReason, EventSink, MpvBackend};
use super::model::{
    clamp_rate, is_valid_volume_max, volume_multiplier_to_percent, MediaSource, PlaybackState,
    SessionError, SessionSnapshot, SessionStatus, TrackKind, VideoEndAction, DEFAULT_END_ACTION,
    DEFAULT_MUTED, DEFAULT_RATE, DEFAULT_VOLUME_MAX_PERCENT, DEFAULT_VOLUME_PERCENT,
    MAX_VOLUME_PERCENT,
};

/// The GUI-facing position report cadence while playing (upstream
/// `TIME_REPORT_MS = 200`).
pub const POSITION_REPORT_INTERVAL: Duration = Duration::from_millis(200);

/// What the engine calls when a session has something new to publish.
///
/// It runs after the session lock is released and must be cheap and
/// non-blocking: in the app it pushes one token into the engine's event queue
/// (which wakes the NSH engine thread), never a `Signal` write.
pub type DirtyNotifier = Arc<dyn Fn() + Send + Sync>;

/// The mutable state of one session, behind the session's single lock.
struct Core {
    is_closing: bool,
    generation: u64,
    source: MediaSource,
    status: SessionStatus,
    playback: PlaybackState,
    live_position_ms: i64,
    published_position_ms: i64,
    duration_ms: i64,
    rate: f64,
    volume_percent: f64,
    volume_max_percent: u16,
    muted: bool,
    end_action: VideoEndAction,
    loop_start_ms: Option<i64>,
    loop_end_ms: Option<i64>,
    video_width: u32,
    video_height: u32,
    audio_track: Option<i64>,
    subtitle_track: Option<i64>,
    error: Option<String>,
    last_position_publish: Option<Instant>,
    stale_events: u64,
    /// Set when the end action was [`VideoEndAction::Close`], or when the
    /// backend shut down: the engine reaps the session on its next publish.
    wants_close: bool,
    /// Whether a blocking backend teardown already ran. A non-blocking close
    /// (the quit path) leaves it false so a later blocking close can wait for
    /// the backend — but several racing closes still tear down exactly once.
    blocking_shutdown_done: bool,
}

impl Core {
    fn snapshot(&self, id: &str) -> SessionSnapshot {
        SessionSnapshot {
            id: id.to_owned(),
            uri: self.source.uri.clone(),
            title: self.source.display_name(),
            status: self.status,
            playback: self.playback,
            position_ms: self.published_position_ms,
            live_position_ms: self.live_position_ms,
            duration_ms: self.duration_ms,
            rate: self.rate,
            volume_percent: self.volume_percent,
            volume_max_percent: self.volume_max_percent,
            muted: self.muted,
            end_action: self.end_action,
            loop_start_ms: self.loop_start_ms,
            loop_end_ms: self.loop_end_ms,
            video_width: self.video_width,
            video_height: self.video_height,
            audio_track: self.audio_track,
            subtitle_track: self.subtitle_track,
            error: self.error.clone(),
            generation: self.generation,
        }
    }

    /// Record a live position; publish it at once when paused or when the
    /// report interval has passed. Returns whether TSX must be told.
    fn note_position(&mut self, position_ms: i64, now: Instant) -> bool {
        self.live_position_ms = position_ms.max(0);
        if self.playback != PlaybackState::Playing {
            return self.flush_position(now);
        }
        match self.last_position_publish {
            Some(last) if now.saturating_duration_since(last) < POSITION_REPORT_INTERVAL => false,
            _ => self.flush_position(now),
        }
    }

    /// Publish the live position now if it differs from the published one.
    fn flush_position(&mut self, now: Instant) -> bool {
        self.last_position_publish = Some(now);
        if self.published_position_ms == self.live_position_ms {
            return false;
        }
        self.published_position_ms = self.live_position_ms;
        true
    }

    /// Stop position reports until the next seek/load (loop jumps and new
    /// files restart the cadence, per SPEC §7.5's `forget_reports`).
    fn forget_reports(&mut self) {
        self.last_position_publish = None;
    }
}

/// One cell's playback session. Shared as `Arc<PlayerSession>`; the engine's
/// map is the only owner and a TSX `gpuView` looks it up by id.
pub struct PlayerSession {
    id: String,
    backend: Arc<dyn MpvBackend>,
    core: Mutex<Core>,
    dirty: DirtyNotifier,
}

impl std::fmt::Debug for PlayerSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlayerSession")
            .field("id", &self.id)
            .field("backend", &self.backend)
            .field("closing", &self.is_closing())
            .finish()
    }
}

impl PlayerSession {
    /// Open `source` on `backend` and return the shared session.
    ///
    /// `autoplay` issues one `play` after the load (a dropped file starts
    /// playing, like upstream); Rust tests pass `false` for a clean command
    /// log. Every failure here has already shut the backend down, so a half
    /// open session never leaks an mpv core.
    pub fn open(
        id: String,
        source: MediaSource,
        backend: Arc<dyn MpvBackend>,
        dirty: DirtyNotifier,
        autoplay: bool,
    ) -> Result<Arc<Self>, SessionError> {
        let loaded_source = source.clone();
        let session = Arc::new(Self {
            id,
            backend,
            core: Mutex::new(Core {
                is_closing: false,
                generation: 1,
                source,
                status: SessionStatus::Loading,
                playback: if autoplay {
                    PlaybackState::Playing
                } else {
                    PlaybackState::Stopped
                },
                live_position_ms: 0,
                published_position_ms: 0,
                duration_ms: 0,
                rate: DEFAULT_RATE,
                volume_percent: DEFAULT_VOLUME_PERCENT,
                volume_max_percent: DEFAULT_VOLUME_MAX_PERCENT,
                muted: DEFAULT_MUTED,
                end_action: DEFAULT_END_ACTION,
                loop_start_ms: None,
                loop_end_ms: None,
                video_width: 0,
                video_height: 0,
                audio_track: None,
                subtitle_track: None,
                error: None,
                last_position_publish: None,
                stale_events: 0,
                wants_close: false,
                blocking_shutdown_done: false,
            }),
            dirty,
        });

        // The sink holds a weak reference: the backend may outlive the call
        // only as a field of the session, so a cycle would keep the core (and
        // libmpv) alive forever.
        let weak = Arc::downgrade(&session);
        let sink: EventSink = Arc::new(move |event| {
            if let Some(session) = weak.upgrade() {
                session.handle_backend_event_at(event, Instant::now());
            }
        });
        session.backend.set_event_sink(sink);

        session.backend.set_generation(session.generation());
        if let Err(error) = session.backend.load(&loaded_source) {
            let mut core = session.lock();
            core.status = SessionStatus::Error;
            core.error = Some(error.to_string());
            core.is_closing = true;
            drop(core);
            session.backend.shutdown();
            return Err(SessionError::Backend(error));
        }
        if autoplay
            && let Err(error) = session.backend.play()
        {
            let mut core = session.lock();
            core.status = SessionStatus::Error;
            core.error = Some(error.to_string());
            core.is_closing = true;
            drop(core);
            session.backend.shutdown();
            return Err(SessionError::Backend(error));
        }
        Ok(session)
    }

    /// The session id (a UUID string created by Rust).
    pub fn id(&self) -> &str {
        &self.id
    }

    /// A point-in-time view for the bridge and for tests.
    pub fn snapshot(&self) -> SessionSnapshot {
        self.lock().snapshot(&self.id)
    }

    /// The load generation (bumped by [`PlayerSession::reload`]).
    pub fn generation(&self) -> u64 {
        self.lock().generation
    }

    /// How many stale-generation events were discarded (the discard is
    /// otherwise invisible, which is exactly what it should be to the UI).
    pub fn stale_event_count(&self) -> u64 {
        self.lock().stale_events
    }

    /// Whether the session is closing: no command may touch the backend.
    pub fn is_closing(&self) -> bool {
        self.lock().is_closing
    }

    /// Whether the engine should drop this session (its end action was
    /// `close`, or libmpv shut down).
    pub fn wants_close(&self) -> bool {
        self.lock().wants_close
    }

    /// The live position, ignoring the 200 ms report throttle. Loop and sync
    /// logic reads this, never the interpolated UI value (SPEC §7.5).
    pub fn live_position_ms(&self) -> i64 {
        self.lock().live_position_ms
    }

    /// The last position published to TSX.
    pub fn published_position_ms(&self) -> i64 {
        self.lock().published_position_ms
    }

    // -- playback -------------------------------------------------------

    /// Start (or resume) playback.
    pub fn play(&self) -> Result<(), SessionError> {
        self.command(|core, backend| {
            backend.play()?;
            let was_playing = core.playback == PlaybackState::Playing;
            core.playback = PlaybackState::Playing;
            if core.status == SessionStatus::Ended {
                core.status = SessionStatus::Ready;
            }
            core.forget_reports();
            let publish = !was_playing || core.flush_position(Instant::now());
            Ok(publish)
        })
    }

    /// Pause.
    pub fn pause(&self) -> Result<(), SessionError> {
        self.command(|core, backend| {
            backend.pause()?;
            let was_playing = core.playback == PlaybackState::Playing;
            core.playback = PlaybackState::Paused;
            // A pause publishes the current position immediately (SPEC §7.3.4).
            let publish = was_playing || core.flush_position(Instant::now());
            Ok(publish)
        })
    }

    /// Flip between playing and paused; anything else starts playing.
    pub fn toggle_pause(&self) -> Result<(), SessionError> {
        self.command(|core, backend| {
            let was_playing = core.playback == PlaybackState::Playing;
            if was_playing {
                backend.pause()?;
                core.playback = PlaybackState::Paused;
            } else {
                backend.play()?;
                core.playback = PlaybackState::Playing;
                if core.status == SessionStatus::Ended {
                    core.status = SessionStatus::Ready;
                }
            }
            let publish = core.flush_position(Instant::now());
            core.forget_reports();
            Ok(publish)
        })
    }

    /// Stop playback but keep the file loaded (upstream `stop`).
    pub fn stop(&self) -> Result<(), SessionError> {
        self.command(|core, backend| {
            backend.stop()?;
            core.playback = PlaybackState::Stopped;
            core.live_position_ms = 0;
            core.forget_reports();
            core.flush_position(Instant::now());
            Ok(true)
        })
    }

    /// Seek to an absolute position in milliseconds.
    pub fn seek_absolute_ms(&self, position_ms: i64, exact: bool) -> Result<(), SessionError> {
        let position_ms = position_ms.max(0);
        self.command(|core, backend| {
            backend.seek_absolute_ms(position_ms, exact)?;
            // A seek publishes at once: the scrubber must not lag 200 ms
            // behind the user (SPEC §7.3.4).
            core.live_position_ms = position_ms;
            core.forget_reports();
            core.flush_position(Instant::now());
            Ok(true)
        })
    }

    /// Seek by a relative delta in milliseconds.
    pub fn seek_relative_ms(&self, delta_ms: i64, exact: bool) -> Result<(), SessionError> {
        self.command(|core, backend| {
            backend.seek_relative_ms(delta_ms, exact)?;
            // The optimistic position is only honest once the duration is
            // known; before that the next `time-pos` report corrects it and
            // the scrubber must not jump to a guessed value.
            if core.duration_ms > 0 {
                core.live_position_ms = (core.live_position_ms + delta_ms).clamp(0, core.duration_ms);
            }
            core.forget_reports();
            core.flush_position(Instant::now());
            Ok(true)
        })
    }

    /// Reload the current source: a new generation, so stale events from the
    /// replaced file are discarded.
    pub fn reload(&self) -> Result<(), SessionError> {
        self.command(|core, backend| {
            core.generation += 1;
            backend.set_generation(core.generation);
            core.status = SessionStatus::Loading;
            core.error = None;
            core.live_position_ms = 0;
            core.published_position_ms = 0;
            core.duration_ms = 0;
            core.video_width = 0;
            core.video_height = 0;
            core.forget_reports();
            let source = core.source.clone();
            backend.load(&source)?;
            if core.playback == PlaybackState::Playing {
                backend.play()?;
            }
            Ok(true)
        })
    }

    // -- volume, mute, rate, tracks, loops ------------------------------

    /// Set the requested volume in percent (the played volume is capped by
    /// `volume_max`, without destroying the request).
    pub fn set_volume_percent(&self, percent: f64) -> Result<(), SessionError> {
        let requested = if percent.is_finite() {
            percent.clamp(0.0, MAX_VOLUME_PERCENT)
        } else {
            0.0
        };
        self.command(|core, backend| {
            core.volume_percent = requested;
            backend.set_volume_percent(core.volume_percent.min(f64::from(core.volume_max_percent)))?;
            Ok(true)
        })
    }

    /// The requested volume as the upstream multiplier (`1.0` = 100 %).
    pub fn set_volume_multiplier(&self, multiplier: f64) -> Result<(), SessionError> {
        self.set_volume_percent(volume_multiplier_to_percent(multiplier))
    }

    /// Set the volume cap (100/150/200 %). Lowering it quiets the output and
    /// raising it restores the requested level (SPEC §6.3).
    pub fn set_volume_max(&self, percent: u16) -> Result<(), SessionError> {
        if !is_valid_volume_max(percent) {
            return Err(SessionError::InvalidVolumeMax(percent));
        }
        self.command(|core, backend| {
            core.volume_max_percent = percent;
            backend.set_volume_percent(core.volume_percent.min(f64::from(percent)))?;
            Ok(true)
        })
    }

    /// Set the mute flag.
    pub fn set_muted(&self, muted: bool) -> Result<(), SessionError> {
        self.command(|core, backend| {
            backend.set_muted(muted)?;
            core.muted = muted;
            Ok(true)
        })
    }

    /// Flip the mute flag.
    pub fn toggle_mute(&self) -> Result<(), SessionError> {
        let muted = !self.lock().muted;
        self.set_muted(muted)
    }

    /// Set the playback speed, clamped to `MIN_RATE`..=`MAX_RATE`.
    pub fn set_rate(&self, rate: f64) -> Result<(), SessionError> {
        let rate = clamp_rate(rate);
        self.command(|core, backend| {
            backend.set_rate(rate)?;
            core.rate = rate;
            // A rate change flushes the position: the estimate's slope moved.
            core.forget_reports();
            core.flush_position(Instant::now());
            Ok(true)
        })
    }

    /// Select (`Some(id)`) or disable (`None`) an audio or subtitle track.
    pub fn select_track(
        &self,
        kind: TrackKind,
        id: Option<i64>,
    ) -> Result<(), SessionError> {
        self.command(|core, backend| {
            backend.select_track(kind, id)?;
            match kind {
                TrackKind::Audio => core.audio_track = id,
                TrackKind::Subtitle => core.subtitle_track = id,
            }
            Ok(true)
        })
    }

    /// Store the A-B loop range in milliseconds (`None` clears one side).
    ///
    /// The range drives the end-of-file loop target now; the frame-accurate
    /// `TimeAhead` loop timer is issue #16 (§7.5, §7.7), which is why no mpv
    /// `ab-loop-*` property is set here.
    pub fn set_loop_range(
        &self,
        start_ms: Option<i64>,
        end_ms: Option<i64>,
    ) -> Result<(), SessionError> {
        self.command(|core, _backend| {
            let next_start = start_ms.map(|ms| ms.max(0));
            let next_end = end_ms.map(|ms| ms.max(0));
            if let (Some(start), Some(end)) = (next_start, next_end)
                && end < start
            {
                return Err(SessionError::InvalidLoopRange { start, end });
            }
            core.loop_start_ms = next_start;
            core.loop_end_ms = next_end;
            Ok(true)
        })
    }

    /// Clear both loop bounds.
    pub fn clear_loop(&self) -> Result<(), SessionError> {
        self.set_loop_range(None, None)
    }

    // -- exact seeking and frame stepping (issue #16) --------------------

    /// Seek to an absolute time in **seconds** with libmpv `seek` flags.
    ///
    /// The loop's jump, the key-frame seek and its exact fallback all need a
    /// precision [`PlayerSession::seek_absolute_ms`] cannot give: it formats
    /// whole milliseconds, which would round a half-frame offset away. The
    /// flags are the planner's (`absolute+exact`, `absolute+keyframes`), so the
    /// decision about *how* exact a seek is stays in
    /// [`crate::looping::seek_precision`] and this method only guards and
    /// serializes it like every other command (SPEC §7.3.1).
    pub fn seek_seconds(&self, at_s: f64, flags: &str) -> Result<(), SessionError> {
        let at_s = if at_s.is_finite() { at_s.max(0.0) } else { 0.0 };
        self.command(|core, backend| {
            backend.seek_seconds(at_s, flags)?;
            // A seek publishes at once, exactly like the millisecond one.
            core.live_position_ms = (at_s * 1000.0).round() as i64;
            core.forget_reports();
            core.flush_position(Instant::now());
            Ok(true)
        })
    }

    /// libmpv's own `frame-back-step`: one frame back by the video's frames
    /// (upstream `_send_step`, `player.py:1250`).
    pub fn step_frame_back(&self) -> Result<(), SessionError> {
        self.command(|core, backend| {
            backend.step_frame_back()?;
            core.forget_reports();
            core.flush_position(Instant::now());
            Ok(true)
        })
    }

    /// Change what happens at end of file.
    pub fn set_end_action(&self, end_action: VideoEndAction) -> Result<(), SessionError> {
        self.command(|core, _backend| {
            core.end_action = end_action;
            Ok(true)
        })
    }

    // -- audio & subtitle parameters (P2.2) ------------------------------

    /// Set one mpv property by name (`audio-delay`, `sub-delay`, `af`, the
    /// `sub-*` style options) through the session's own lock.
    ///
    /// The command returns `Ok(false)`: none of these properties is part of
    /// [`SessionSnapshot`], so nothing TSX reads changed and there is no point
    /// waking the pump. The lock and the `is_closing` check are the same ones
    /// every other command takes (SPEC §7.3.1), which is why the panel may not
    /// touch a raw `MpvHandle`.
    pub fn set_av_property(&self, name: &str, value: &str) -> Result<(), SessionError> {
        self.command(|_core, backend| {
            backend.set_custom_property(name, value)?;
            Ok(false)
        })
    }

    /// Run one mpv command (`audio-add`, `sub-add`, `sub-remove`,
    /// `af-command`, `sub-reload`) through the session's lock.
    ///
    /// A track that appears or disappears is reported by mpv's own property
    /// events, so the snapshot is not published optimistically here.
    pub fn run_av_command(&self, args: &[String]) -> Result<(), SessionError> {
        if let Some((cmd, rest)) = args.split_first() {
            if matches!(cmd.as_str(), "sub-add" | "audio-add") {
                let path = rest.first().ok_or(SessionError::EmptyUri)?;
                MediaSource::local(path.as_str())?;
            }
        }
        self.command(|_core, backend| {
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            backend.run_custom_command(&refs)?;
            Ok(false)
        })
    }

    /// The current `track-list` as JSON, read under the same lock (so the
    /// handle cannot be torn down between the check and the read).
    ///
    /// The answer is captured inside the command closure because the backend
    /// must not be reached outside it (ADR `0005`).
    pub fn av_track_list_json(&self) -> Result<String, SessionError> {
        let mut slot: Option<Result<String, SessionError>> = None;
        self.command(|_core, backend| {
            slot = Some(backend.track_list_json().map_err(SessionError::Backend));
            Ok(false)
        })?;
        slot.unwrap_or(Ok("[]".to_owned()))
    }

    /// The current `chapter-list` as JSON, read under the same lock (issue
    /// #20): the chapters feature reads it on file load and on a poll tick, so
    /// the engine never has to observe a property for it.
    ///
    /// `None` where the backend cannot read the property at all; an empty
    /// array for a file without chapters.
    pub fn chapter_list_json(&self) -> Result<Option<String>, SessionError> {
        let mut slot: Option<Result<Option<String>, SessionError>> = None;
        self.command(|_core, backend| {
            slot = Some(backend.chapter_list_json().map_err(SessionError::Backend));
            Ok(false)
        })?;
        slot.unwrap_or(Ok(None))
    }

    /// Read one mpv property as a string, under the lock (`track-list` is
    /// available as JSON above; this is for capability probes such as an
    /// option's metadata).
    pub fn av_property_string(&self, name: &str) -> Result<Option<String>, SessionError> {
        let mut slot: Option<Result<Option<String>, SessionError>> = None;
        self.command(|_core, backend| {
            slot = Some(
                backend
                    .custom_property_string(name)
                    .map_err(SessionError::Backend),
            );
            Ok(false)
        })?;
        slot.unwrap_or(Ok(None))
    }

    // -- lifecycle -------------------------------------------------------

    /// Close the session: mark it closing under the lock, then shut the
    /// backend down outside it (bounded; SPEC §7.3.5). Idempotent, so several
    /// threads may race a close.
    pub fn close(&self) {
        let (newly_marked, needs_shutdown) = {
            let mut core = self.lock();
            let newly_marked = !core.is_closing;
            if newly_marked {
                core.is_closing = true;
                core.status = SessionStatus::Closed;
                core.playback = PlaybackState::Stopped;
                core.wants_close = true;
            }
            let needs_shutdown = !core.blocking_shutdown_done;
            core.blocking_shutdown_done = true;
            (newly_marked, needs_shutdown)
        };
        if needs_shutdown {
            self.backend.shutdown();
        }
        if newly_marked || needs_shutdown {
            (self.dirty)();
        }
    }

    /// Mark the session closing and hand the teardown to the backend's own
    /// thread, returning immediately (the quit path, SPEC §7.3.6).
    pub fn begin_close_nonblocking(&self) -> bool {
        let marked = {
            let mut core = self.lock();
            if core.is_closing {
                false
            } else {
                core.is_closing = true;
                core.status = SessionStatus::Closed;
                core.wants_close = true;
                true
            }
        };
        if marked {
            self.backend.wake();
            self.backend.shutdown_nonblocking();
            (self.dirty)();
        }
        marked
    }

    // -- backend events --------------------------------------------------

    /// Apply one backend event at `now`.
    ///
    /// Called by the backend's event thread in the app, and directly (with an
    /// injected clock) by tests. A stale generation is counted and dropped; a
    /// closed session ignores everything.
    pub fn handle_backend_event_at(&self, event: BackendEvent, now: Instant) {
        let publish;
        {
            let mut core = self.lock();
            if core.is_closing {
                return;
            }
            if event.generation != core.generation {
                core.stale_events += 1;
                return;
            }
            publish = self.apply(&mut core, event.kind, now);
        }
        if publish {
            (self.dirty)();
        }
    }

    /// The event-to-state mapping. Returns whether TSX must be told.
    fn apply(&self, core: &mut Core, kind: BackendEventKind, now: Instant) -> bool {
        match kind {
            BackendEventKind::PositionMs(position_ms) => {
                if core.status == SessionStatus::Loading {
                    // A position before `file-loaded` belongs to the outgoing
                    // file: keep the spinner and do not move the scrubber.
                    return false;
                }
                core.note_position(position_ms, now)
            }
            BackendEventKind::DurationMs(duration_ms) => {
                let duration = duration_ms.max(0);
                if core.duration_ms == duration {
                    return false;
                }
                core.duration_ms = duration;
                true
            }
            BackendEventKind::Paused(paused) => {
                let playback = if paused {
                    PlaybackState::Paused
                } else {
                    PlaybackState::Playing
                };
                if core.playback == playback {
                    return false;
                }
                core.playback = playback;
                if !paused && core.status == SessionStatus::Ended {
                    core.status = SessionStatus::Ready;
                }
                // The toggle wins over any in-flight position report.
                core.forget_reports();
                core.flush_position(now);
                true
            }
            BackendEventKind::VolumePercent(percent) => {
                // mpv reports the played volume; the requested volume stays
                // ours (it may be above the cap), so only reflect a change the
                // user did not make through this session.
                let played = percent.clamp(0.0, MAX_VOLUME_PERCENT);
                if (core.volume_percent.min(f64::from(core.volume_max_percent)) - played).abs()
                    < f64::EPSILON
                {
                    return false;
                }
                core.volume_percent = played;
                true
            }
            BackendEventKind::Muted(muted) => {
                if core.muted == muted {
                    return false;
                }
                core.muted = muted;
                true
            }
            BackendEventKind::Rate(rate) => {
                let rate = clamp_rate(rate);
                if (core.rate - rate).abs() < f64::EPSILON {
                    return false;
                }
                core.rate = rate;
                core.forget_reports();
                core.flush_position(now);
                true
            }
            BackendEventKind::EofReached(reached) => {
                if reached {
                    core.live_position_ms = core.duration_ms.max(core.live_position_ms);
                    core.flush_position(now);
                }
                true
            }
            BackendEventKind::VideoWidth(width) => {
                if core.video_width == width {
                    return false;
                }
                core.video_width = width;
                true
            }
            BackendEventKind::VideoHeight(height) => {
                if core.video_height == height {
                    return false;
                }
                core.video_height = height;
                true
            }
            BackendEventKind::AudioTrack(track) => {
                if core.audio_track == track {
                    return false;
                }
                core.audio_track = track;
                true
            }
            BackendEventKind::SubtitleTrack(track) => {
                if core.subtitle_track == track {
                    return false;
                }
                core.subtitle_track = track;
                true
            }
            BackendEventKind::FileLoaded => {
                core.status = SessionStatus::Ready;
                core.error = None;
                core.live_position_ms = 0;
                core.published_position_ms = 0;
                core.forget_reports();
                true
            }
            BackendEventKind::PlaybackRestart => {
                if core.status == SessionStatus::Loading {
                    core.status = SessionStatus::Ready;
                }
                core.forget_reports();
                core.flush_position(now);
                true
            }
            BackendEventKind::SeekCompleted => {
                core.forget_reports();
                core.flush_position(now);
                true
            }
            BackendEventKind::EndFile(end) => self.apply_end_file(core, end, now),
            BackendEventKind::Shutdown => {
                core.is_closing = true;
                core.status = SessionStatus::Closed;
                core.playback = PlaybackState::Stopped;
                core.wants_close = true;
                true
            }
        }
    }

    /// The end-of-file rules that belong to one cell (SPEC §7.7).
    fn apply_end_file(
        &self,
        core: &mut Core,
        end: super::backend::EndFileEvent,
        now: Instant,
    ) -> bool {
        match end.reason {
            EndFileReason::Error => {
                core.status = SessionStatus::Error;
                core.error = Some(
                    end.error
                        .unwrap_or_else(|| "playback failed without a reason".to_owned()),
                );
                core.playback = PlaybackState::Stopped;
                return true;
            }
            EndFileReason::Quit => {
                core.is_closing = true;
                core.status = SessionStatus::Closed;
                core.wants_close = true;
                return true;
            }
            // A stop the app asked for is already reflected in the state.
            EndFileReason::Stop | EndFileReason::Redirect | EndFileReason::Unknown => {
                return false;
            }
            EndFileReason::Eof => {}
        }

        core.status = SessionStatus::Ended;
        core.live_position_ms = core.duration_ms.max(core.live_position_ms);
        core.forget_reports();
        core.flush_position(now);

        match core.end_action {
            VideoEndAction::LoopFile => {
                let target = core.loop_start_ms.unwrap_or(0).max(0);
                // The loop jump is exact and keeps the playing state
                // (SPEC §7.7).
                let was_playing = core.playback == PlaybackState::Playing;
                if let Err(error) = self.backend.seek_absolute_ms(target, true) {
                    core.status = SessionStatus::Error;
                    core.error = Some(error.to_string());
                    return true;
                }
                core.live_position_ms = target;
                core.published_position_ms = target;
                core.status = SessionStatus::Ready;
                core.forget_reports();
                if was_playing && let Err(error) = self.backend.play() {
                    core.status = SessionStatus::Error;
                    core.error = Some(error.to_string());
                }
            }
            VideoEndAction::Pause => {
                if let Err(error) = self.backend.pause() {
                    core.error = Some(error.to_string());
                    core.status = SessionStatus::Error;
                }
                core.playback = PlaybackState::Paused;
            }
            VideoEndAction::Stop => {
                if let Err(error) = self.backend.stop() {
                    core.error = Some(error.to_string());
                    core.status = SessionStatus::Error;
                }
                core.playback = PlaybackState::Stopped;
            }
            VideoEndAction::Close => {
                core.wants_close = true;
            }
            // Navigation through a cell's list/folder is issue #9: the model
            // value is carried, the end-of-list action stays with that work.
            VideoEndAction::NextFile
            | VideoEndAction::PreviousFile
            | VideoEndAction::ShuffleFile => {}
        }
        true
    }

    // -- plumbing --------------------------------------------------------

    fn lock(&self) -> MutexGuard<'_, Core> {
        // A panicking command must not deadlock every later close
        // (SPEC §7.3.1).
        self.core
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Run `f` with the lock held and the closing guard applied, then notify
    /// the engine if the session has something to publish.
    fn command(
        &self,
        f: impl FnOnce(&mut Core, &dyn MpvBackend) -> Result<bool, SessionError>,
    ) -> Result<(), SessionError> {
        let (publish, result) = {
            let mut core = self.lock();
            if core.is_closing {
                return Err(SessionError::Closed { id: self.id.clone() });
            }
            // `f` runs inside the lock: `is_closing` was checked after
            // acquiring it, so no command can touch a destroyed handle.
            let outcome = f(&mut core, self.backend.as_ref());
            let publish = outcome.as_ref().copied().unwrap_or(false);
            (publish, outcome.map(|_| ()))
        };
        if publish {
            (self.dirty)();
        }
        result
    }
}

// -- the snapshot seam (P2.6, issue #21) -----------------------------
//
// Strictly additional: no existing line, field, lock order or test above
// changed. It exists so a screenshot of a **live** session can be taken
// without any pixel ever crossing into TSX.

/// Reaching a live session's libmpv handle for a frame capture.
///
/// [`PlayerSession::capture_handle`] takes the session's one command lock and
/// checks `is_closing` **inside** it, exactly like every other command
/// (SPEC §7.3.1, `ffi/handle.rs:41-48`), and only then clones the
/// `Arc<MpvHandle>` the backend owns. That gives a capture two invariants:
///
/// - a close that won the lock first makes the accessor answer `Err`, so the
///   capture never issues `screenshot-raw` on a closing session; and
/// - the clone keeps the core alive for the capture's duration:
///   `MpvHandle::terminate_destroy(mut self)` (`ffi/handle.rs:476`) consumes
///   the handle, so the teardown's `Arc::try_unwrap` cannot succeed while a
///   capture holds a clone — the worker's `mpv_command_ret` therefore never
///   races `mpv_terminate_destroy`.
///
/// The lock is released before the capture runs: `mpv_command_ret` is
/// thread-safe on one handle (libmpv serializes it; see `ffi/handle.rs`'s
/// `unsafe impl Send`/`Sync` note), and holding the session lock for a whole
/// capture would also block `close`.
impl PlayerSession {
    /// The live libmpv handle behind this session, for a capture.
    ///
    /// A clean `Err` (never a panic) when the session is closing, when the
    /// backend has released its handle, or when the backend has none at all.
    pub fn capture_handle(&self) -> Result<Arc<MpvHandle>, String> {
        let core = self.lock();
        if core.is_closing {
            return Err(SessionError::Closed { id: self.id.clone() }.to_string());
        }
        match self.backend.capture_handle() {
            Some(handle) => Ok(handle),
            None => Err(format!("session `{}` has no live libmpv handle", self.id)),
        }
    }

    /// The `RenderSurface` backing this session for `VideoGpuRenderer`.
    pub fn render_surface(&self) -> Option<Arc<dyn crate::render::surface::RenderSurface>> {
        self.backend.render_surface()
    }

    /// Free this session's failed render context on its render worker thread.
    pub fn free_render_context(&self) -> Result<(), SessionError> {
        self.command(|_, backend| {
            backend.free_render_context()?;
            Ok(false)
        })
    }

    /// Recreate a software render context on this session's render worker thread.
    pub fn create_software_render_context(&self) -> Result<(), SessionError> {
        self.command(|_, backend| {
            backend.create_software_render_context()?;
            Ok(false)
        })
    }

    /// Latest observed `hwdec-current` string from the backend.
    pub fn hwdec_current(&self) -> Option<String> {
        self.backend.hwdec_current()
    }

    /// Frames rendered and published by this session's render surface.
    pub fn frames_rendered(&self) -> u64 {
        self.render_surface()
            .map(|surface| surface.frames_rendered())
            .unwrap_or(0)
    }
}

impl super::engine::Engine {
    /// The live handle of this engine's session `session_id`: an unknown,
    /// closed or handle-less session is a clean `Err`.
    pub fn session_handle(&self, session_id: &str) -> Result<Arc<MpvHandle>, String> {
        let session = self
            .session(session_id)
            .map_err(|error| error.to_string())?;
        session.capture_handle()
    }
}

/// The app engine's live handle for `session_id` — what the `Snapshot`
/// bridge calls, and what makes a capture of the session on screen possible.
pub fn session_mpv_handle(session_id: &str) -> Result<Arc<MpvHandle>, String> {
    super::engine::engine_handle().session_handle(session_id)
}

#[cfg(test)]
mod tests;
