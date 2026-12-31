//! The [`MpvBackend`] seam: everything a session needs from "a player", plus
//! a recording fake.
//!
//! The session state machine ([`super::session::PlayerSession`]) owns the
//! clock, the generation counter, the throttling and the end-of-file rules,
//! and it drives a backend through this trait. Two implementations exist:
//!
//! - [`super::real::RealMpvBackend`] — the real libmpv handle, its single
//!   `mpv_wait_event` thread, and the SPEC §7.3 teardown order.
//! - [`FakeMpvBackend`] — records every call and lets a test inject backend
//!   events with explicit generations, so `cargo test` proves command
//!   ordering, the closing guard, stale-generation discards, throttling and
//!   concurrent closes without libmpv, a video file or a GPU.
//!
//! A backend pushes state changes to the session through an [`EventSink`]
//! registered with [`MpvBackend::set_event_sink`]. The sink runs on the
//! backend's own thread (the real event thread, or the test thread for the
//! fake), never on a thread that holds the session lock when it is registered.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::ffi::MpvHandle;

use super::model::{MediaSource, TrackKind};

pub use super::model::BackendError;

/// A backend state change, stamped with the load generation it belongs to.
///
/// The generation is how stale callbacks are discarded: a session reloads (or
/// replaces its file), bumps the counter, and every event tagged with an older
/// one is dropped instead of overwriting the new file's state (issue #7).
#[derive(Debug, Clone, PartialEq)]
pub struct BackendEvent {
    /// The session's generation when the backend produced the event.
    pub generation: u64,
    /// What happened.
    pub kind: BackendEventKind,
}

impl BackendEvent {
    /// An event tagged with `generation`.
    pub fn new(generation: u64, kind: BackendEventKind) -> Self {
        Self { generation, kind }
    }
}

/// Why a file stopped (`mpv_end_file_reason`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndFileReason {
    /// End of file reached: run the end action.
    Eof,
    /// An external stop.
    Stop,
    /// The `quit` command or a core shutdown.
    Quit,
    /// Playback failed; [`EndFileEvent::error`] says why.
    Error,
    /// Replaced by a redirect.
    Redirect,
    /// A reason this build does not know.
    Unknown,
}

/// The payload of [`BackendEventKind::EndFile`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndFileEvent {
    /// Why the file ended.
    pub reason: EndFileReason,
    /// A human-readable error when `reason` is [`EndFileReason::Error`].
    pub error: Option<String>,
}

/// Everything a backend can report to its session.
#[derive(Debug, Clone, PartialEq)]
pub enum BackendEventKind {
    /// `time-pos` in milliseconds.
    PositionMs(i64),
    /// `duration` in milliseconds.
    DurationMs(i64),
    /// `pause`.
    Paused(bool),
    /// `volume` in percent, as mpv reports it (the played volume).
    VolumePercent(f64),
    /// `mute`.
    Muted(bool),
    /// `speed`.
    Rate(f64),
    /// `eof-reached`: the current file has no more frames.
    EofReached(bool),
    /// The decoded picture width in pixels (`0` for audio-only).
    VideoWidth(u32),
    /// The decoded picture height in pixels (`0` for audio-only).
    VideoHeight(u32),
    /// The selected `aid` (`None` = no audio track).
    AudioTrack(Option<i64>),
    /// The selected `sid` (`None` = no subtitle track).
    SubtitleTrack(Option<i64>),
    /// A new file finished opening.
    FileLoaded,
    /// Playback restarted after a seek or a stall ended.
    PlaybackRestart,
    /// A seek completed: publish the position immediately (SPEC §7.3.4).
    SeekCompleted,
    /// The current file ended.
    EndFile(EndFileEvent),
    /// libmpv is going away; no command may touch the handle afterwards
    /// (SPEC §7.3.3).
    Shutdown,
}

/// The session's receiver of backend events.
pub type EventSink = Arc<dyn Fn(BackendEvent) + Send + Sync>;

/// What a session asks of a player.
///
/// Every method may block for a short, bounded time (the real backend queues
/// asynchronous mpv commands, so in practice none blocks at all) and is called
/// with the session's command lock held, after the `is_closing` check
/// (SPEC §7.3.1). Implementations must be `Send + Sync`: commands arrive from
/// TSX's thread and from session close.
pub trait MpvBackend: Send + Sync + std::fmt::Debug {
    /// Load `source`, replacing whatever the handle played.
    fn load(&self, source: &MediaSource) -> Result<(), BackendError>;
    /// Start playing.
    fn play(&self) -> Result<(), BackendError>;
    /// Pause.
    fn pause(&self) -> Result<(), BackendError>;
    /// Stop playback, keeping the file loaded.
    fn stop(&self) -> Result<(), BackendError>;
    /// Seek to an absolute position in milliseconds.
    fn seek_absolute_ms(&self, position_ms: i64, exact: bool) -> Result<(), BackendError>;
    /// Seek by a relative delta in milliseconds.
    fn seek_relative_ms(&self, delta_ms: i64, exact: bool) -> Result<(), BackendError>;
    /// Set the played volume in percent.
    fn set_volume_percent(&self, percent: f64) -> Result<(), BackendError>;
    /// Set the mute flag.
    fn set_muted(&self, muted: bool) -> Result<(), BackendError>;
    /// Set the playback speed.
    fn set_rate(&self, rate: f64) -> Result<(), BackendError>;
    /// Select (`Some(id)`) or disable (`None`) an audio or subtitle track.
    fn select_track(&self, kind: TrackKind, id: Option<i64>) -> Result<(), BackendError>;
    /// Set any mpv property by name (P2.2): the parameters panel's
    /// `audio-delay`, `sub-delay`, `af` and `sub-*` options, which have no
    /// typed method on this seam. The default accepts nothing, so a backend
    /// that has no properties (the recording fake before P2.2) still compiles.
    fn set_custom_property(&self, _name: &str, _value: &str) -> Result<(), BackendError> {
        Ok(())
    }
    /// Run any mpv command (`audio-add`, `sub-add`, `sub-remove`,
    /// `af-command`, `sub-reload`), for the parameters panel only.
    fn run_custom_command(&self, _args: &[&str]) -> Result<(), BackendError> {
        Ok(())
    }
    /// Read any mpv property as a string, where the backend can.
    fn custom_property_string(&self, _name: &str) -> Result<Option<String>, BackendError> {
        Ok(None)
    }
    /// The current `track-list` as JSON, for the panel's track Select. An
    /// empty array where the backend cannot read one.
    fn track_list_json(&self) -> Result<String, BackendError> {
        Ok("[]".to_owned())
    }
    /// The current `chapter-list` as JSON (`[{"title", "time"}]`, time in
    /// seconds), for the bookmarks/chapters feature (issue #20). `None` where
    /// the backend has no such property to read.
    fn chapter_list_json(&self) -> Result<Option<String>, BackendError> {
        Ok(None)
    }
    /// Interrupt a blocking `wait_event`: used on close and quit.
    fn wake(&self) {}
    /// Register the session's event sink.
    fn set_event_sink(&self, _sink: EventSink) {}
    /// The load generation to stamp events with. The session bumps it before
    /// every `load`, and event threads read it per event.
    fn set_generation(&self, _generation: u64) {}
    /// Stop the backend and release its player: bounded, safe to call twice.
    fn shutdown(&self) {}
    /// Like [`MpvBackend::shutdown`] but must return immediately (quit path,
    /// SPEC §7.3.6).
    fn shutdown_nonblocking(&self) {}
    /// The session's live libmpv handle, for a frame capture (P2.6, issue
    /// #21) — `None` for a backend that has none (the fake).
    ///
    /// [`super::session::PlayerSession::capture_handle`] calls this with the
    /// session's command lock held and `is_closing` already checked inside it
    /// (SPEC §7.3.1), so a capture can never be handed a destroyed handle.
    fn capture_handle(&self) -> Option<Arc<MpvHandle>> {
        None
    }
    /// Whether the player can still accept commands.
    fn is_alive(&self) -> bool {
        true
    }

    /// Seek to `at_s` seconds with libmpv `seek` flags (issue #16).
    ///
    /// The loop and the step planner need sub-millisecond and key-frame seeks:
    /// [`MpvBackend::seek_absolute_ms`] can only format whole milliseconds, so
    /// this is the seam for the exact (`absolute+exact`) and key-frame
    /// (`absolute+keyframes`) commands the planner builds. The default answers
    /// that this backend cannot, rather than silently seeking somewhere else.
    fn seek_seconds(&self, at_s: f64, flags: &str) -> Result<(), BackendError> {
        let _ = (at_s, flags);
        Err(BackendError::local(
            "this backend has no second-precision seek",
        ))
    }

    /// libmpv's own `frame-back-step` (one frame back by the video's frames).
    fn step_frame_back(&self) -> Result<(), BackendError> {
        Err(BackendError::local("this backend cannot step a frame back"))
    }

    /// The live `RenderSurface` backing this backend, when `vo=libmpv` is active.
    fn render_surface(&self) -> Option<Arc<dyn crate::render::surface::RenderSurface>> {
        None
    }

    /// Free the current render context on the render worker thread (hwdec recovery).
    fn free_render_context(&self) -> Result<(), BackendError> {
        Ok(())
    }

    /// Recreate a software render context on the render worker thread (hwdec recovery).
    fn create_software_render_context(&self) -> Result<(), BackendError> {
        Ok(())
    }

    /// The latest observed `hwdec-current` property from libmpv, if any.
    fn hwdec_current(&self) -> Option<String> {
        None
    }
}

/// A recorded backend call: the fake's proof of command ordering.
#[derive(Debug, Clone, PartialEq)]
pub enum BackendCall {
    /// [`MpvBackend::load`].
    Load {
        /// The URI the session passed.
        uri: String,
        /// The per-source options.
        options: Vec<(String, String)>,
    },
    /// [`MpvBackend::play`].
    Play,
    /// [`MpvBackend::pause`].
    Pause,
    /// [`MpvBackend::stop`].
    Stop,
    /// [`MpvBackend::seek_absolute_ms`].
    SeekAbsolute {
        /// Target in milliseconds.
        position_ms: i64,
        /// Whether exact seeking was requested.
        exact: bool,
    },
    /// [`MpvBackend::seek_relative_ms`].
    SeekRelative {
        /// Delta in milliseconds.
        delta_ms: i64,
        /// Whether exact seeking was requested.
        exact: bool,
    },
    /// [`MpvBackend::set_volume_percent`].
    VolumePercent(f64),
    /// [`MpvBackend::set_muted`].
    Muted(bool),
    /// [`MpvBackend::set_rate`].
    Rate(f64),
    /// [`MpvBackend::free_render_context`].
    FreeRenderContext,
    /// [`MpvBackend::create_software_render_context`].
    CreateSoftwareRenderContext,
    /// [`MpvBackend::select_track`].
    Track {
        /// Audio or subtitle.
        kind: TrackKind,
        /// The selected id, `None` for "no".
        id: Option<i64>,
    },
    /// [`MpvBackend::shutdown`].
    Shutdown,
}

/// A backend that records its calls and lets a test inject events.
///
/// Every call is appended to [`FakeMpvBackend::calls`] before it returns, so a
/// test can assert exact ordering and arguments. `fail_next` makes the next
/// call return an error, which is how the friendly-message and error-status
/// paths are tested.
#[derive(Default)]
pub struct FakeMpvBackend {
    calls: Mutex<Vec<BackendCall>>,
    sink: Mutex<Option<EventSink>>,
    generation: Mutex<u64>,
    fail_next: Mutex<Option<BackendError>>,
    alive: AtomicBool,
    shutdowns: AtomicUsize,
    nonblocking_shutdowns: AtomicUsize,
    custom_property_calls: Mutex<Vec<(String, String)>>,
    custom_command_calls: Mutex<Vec<Vec<String>>>,
    fake_track_list: Mutex<String>,
    // Issue #16's seam: the second-precision seeks and frame steps the loop and
    // step planners issue. `BackendCall` keeps its exact shape, so every
    // existing test's command log is unchanged.
    seek_seconds_calls: Mutex<Vec<(f64, String)>>,
    frame_back_steps: AtomicUsize,
}

impl std::fmt::Debug for FakeMpvBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeMpvBackend")
            .field("calls", &self.call_count())
            .field("alive", &self.is_alive())
            .finish()
    }
}

impl FakeMpvBackend {
    /// A fresh fake, owned by an `Arc` so a session can hold it too.
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            alive: AtomicBool::new(true),
            ..Self::default()
        })
    }

    /// Every call so far, in order.
    pub fn calls(&self) -> Vec<BackendCall> {
        self.calls
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    /// Every call so far, draining the recorder.
    pub fn take_calls(&self) -> Vec<BackendCall> {
        std::mem::take(
            &mut *self
                .calls
                .lock()
                .unwrap_or_else(|error| error.into_inner()),
        )
    }

    /// How many [`BackendCall`]s were recorded.
    pub fn call_count(&self) -> usize {
        self.calls
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .len()
    }

    /// Every second-precision seek recorded, in order: `(seconds, flags)`.
    pub fn seek_seconds_calls(&self) -> Vec<(f64, String)> {
        self.seek_seconds_calls
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    /// How many `frame-back-step` commands ran.
    pub fn frame_back_step_count(&self) -> usize {
        self.frame_back_steps.load(Ordering::SeqCst)
    }

    /// How many times [`MpvBackend::shutdown`] ran.
    pub fn shutdown_count(&self) -> usize {
        self.shutdowns.load(Ordering::SeqCst)
    }

    /// How many times [`MpvBackend::shutdown_nonblocking`] ran.
    pub fn nonblocking_shutdown_count(&self) -> usize {
        self.nonblocking_shutdowns.load(Ordering::SeqCst)
    }

    /// Make the next call fail with `error`.
    pub fn fail_next(&self, error: BackendError) {
        *self
            .fail_next
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(error);
    }

    /// The generation the session last announced.
    pub fn generation(&self) -> u64 {
        *self
            .generation
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    /// Push `event` to the session's sink, as the real event thread would.
    ///
    /// Returns whether a sink was registered (a session that was never opened
    /// has none).
    pub fn emit(&self, event: BackendEvent) -> bool {
        let sink = self
            .sink
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        match sink {
            Some(sink) => {
                sink(event);
                true
            }
            None => false,
        }
    }

    /// Push an event stamped with the session's current generation.
    pub fn emit_current(&self, kind: BackendEventKind) -> bool {
        let generation = self.generation();
        self.emit(BackendEvent::new(generation, kind))
    }

    /// Every custom property set, in order.
    pub fn custom_property_calls(&self) -> Vec<(String, String)> {
        self.custom_property_calls
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    /// Every custom property set so far, draining the recorder.
    pub fn take_custom_property_calls(&self) -> Vec<(String, String)> {
        std::mem::take(
            &mut *self
                .custom_property_calls
                .lock()
                .unwrap_or_else(|error| error.into_inner()),
        )
    }

    /// Every custom command run, in order.
    pub fn custom_command_calls(&self) -> Vec<Vec<String>> {
        self.custom_command_calls
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    /// Inject the `track-list` JSON a session should report.
    pub fn set_fake_track_list(&self, json: &str) {
        *self
            .fake_track_list
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = json.to_owned();
    }

    /// Take the pending forced failure, if any: the seam's calls honour it the
    /// same way [`FakeMpvBackend::record`] does.
    fn take_failure(&self) -> Result<(), BackendError> {
        match self
            .fail_next
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
        {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    fn record(&self, call: BackendCall) -> Result<(), BackendError> {
        self.calls
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(call);
        let failure = self
            .fail_next
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        match failure {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// The forced failure, if a test asked for one: the custom calls obey the
    /// same `fail_next` rule the recorded ones do.
    fn take_forced_failure(&self) -> Result<(), BackendError> {
        let failure = self
            .fail_next
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        match failure {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

impl MpvBackend for FakeMpvBackend {
    fn load(&self, source: &MediaSource) -> Result<(), BackendError> {
        self.record(BackendCall::Load {
            uri: source.uri.clone(),
            options: source.options.clone(),
        })
    }

    fn play(&self) -> Result<(), BackendError> {
        self.record(BackendCall::Play)
    }

    fn pause(&self) -> Result<(), BackendError> {
        self.record(BackendCall::Pause)
    }

    fn stop(&self) -> Result<(), BackendError> {
        self.record(BackendCall::Stop)
    }

    fn seek_absolute_ms(&self, position_ms: i64, exact: bool) -> Result<(), BackendError> {
        self.record(BackendCall::SeekAbsolute { position_ms, exact })
    }

    fn seek_relative_ms(&self, delta_ms: i64, exact: bool) -> Result<(), BackendError> {
        self.record(BackendCall::SeekRelative { delta_ms, exact })
    }

    fn set_volume_percent(&self, percent: f64) -> Result<(), BackendError> {
        self.record(BackendCall::VolumePercent(percent))
    }

    fn set_muted(&self, muted: bool) -> Result<(), BackendError> {
        self.record(BackendCall::Muted(muted))
    }

    fn set_rate(&self, rate: f64) -> Result<(), BackendError> {
        self.record(BackendCall::Rate(rate))
    }

    fn select_track(&self, kind: TrackKind, id: Option<i64>) -> Result<(), BackendError> {
        self.record(BackendCall::Track { kind, id })
    }

    fn set_custom_property(&self, name: &str, value: &str) -> Result<(), BackendError> {
        self.custom_property_calls
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push((name.to_owned(), value.to_owned()));
        self.take_forced_failure()
    }

    fn run_custom_command(&self, args: &[&str]) -> Result<(), BackendError> {
        self.custom_command_calls
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(args.iter().map(|arg| (*arg).to_owned()).collect());
        self.take_forced_failure()
    }

    fn track_list_json(&self) -> Result<String, BackendError> {
        let json = self
            .fake_track_list
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        Ok(if json.is_empty() { "[]".to_owned() } else { json })
    }

    fn seek_seconds(&self, at_s: f64, flags: &str) -> Result<(), BackendError> {
        self.seek_seconds_calls
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push((at_s, flags.to_owned()));
        self.take_failure()
    }

    fn step_frame_back(&self) -> Result<(), BackendError> {
        self.frame_back_steps.fetch_add(1, Ordering::SeqCst);
        self.take_failure()
    }

    fn set_event_sink(&self, sink: EventSink) {
        *self
            .sink
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(sink);
    }

    fn set_generation(&self, generation: u64) {
        *self
            .generation
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = generation;
    }

    fn shutdown(&self) {
        self.shutdowns.fetch_add(1, Ordering::SeqCst);
        self.alive.store(false, Ordering::SeqCst);
    }

    fn shutdown_nonblocking(&self) {
        self.nonblocking_shutdowns.fetch_add(1, Ordering::SeqCst);
        self.alive.store(false, Ordering::SeqCst);
    }

    fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    fn free_render_context(&self) -> Result<(), BackendError> {
        self.record(BackendCall::FreeRenderContext)
    }

    fn create_software_render_context(&self) -> Result<(), BackendError> {
        self.record(BackendCall::CreateSoftwareRenderContext)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_are_recorded_in_order_with_their_arguments() {
        let backend = FakeMpvBackend::new();
        backend
            .load(&MediaSource::local("/tmp/a.mp4").unwrap())
            .expect("load");
        backend.play().expect("play");
        backend.seek_absolute_ms(1500, true).expect("seek");
        assert_eq!(
            backend.calls(),
            vec![
                BackendCall::Load {
                    uri: "/tmp/a.mp4".into(),
                    options: Vec::new(),
                },
                BackendCall::Play,
                BackendCall::SeekAbsolute {
                    position_ms: 1500,
                    exact: true,
                },
            ]
        );
    }

    #[test]
    fn a_forced_failure_is_reported_once_and_still_recorded() {
        let backend = FakeMpvBackend::new();
        backend.fail_next(BackendError::new(-13, "mpv: out of memory"));
        let error = backend.play().expect_err("the forced failure");
        assert_eq!(error.code, -13);
        assert!(backend.play().is_ok(), "only the next call failed");
        assert_eq!(backend.call_count(), 2);
    }

    #[test]
    fn events_reach_the_registered_sink_or_are_reported_undelivered() {
        let backend = FakeMpvBackend::new();
        assert!(!backend.emit_current(BackendEventKind::FileLoaded));
        let seen: Arc<Mutex<Vec<BackendEvent>>> = Arc::default();
        let sink_seen = Arc::clone(&seen);
        backend.set_event_sink(Arc::new(move |event| {
            sink_seen
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(event);
        }));
        backend.set_generation(7);
        assert!(backend.emit_current(BackendEventKind::PositionMs(1200)));
        assert_eq!(
            seen.lock()
                .unwrap_or_else(|error| error.into_inner())
                .as_slice(),
            &[BackendEvent::new(7, BackendEventKind::PositionMs(1200))]
        );
    }

    #[test]
    fn shutdown_flags_the_backend_dead_once_per_call() {
        let backend = FakeMpvBackend::new();
        assert!(backend.is_alive());
        backend.shutdown();
        assert!(!backend.is_alive());
        assert_eq!(backend.shutdown_count(), 1);
        backend.shutdown_nonblocking();
        assert_eq!(backend.nonblocking_shutdown_count(), 1);
    }
}
