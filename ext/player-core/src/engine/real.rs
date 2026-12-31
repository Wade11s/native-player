//! The real libmpv adapter: one handle, one event thread, the SPEC §7.3
//! teardown order.
//!
//! This is the only file in the engine that touches libmpv. It mirrors the
//! P0.3 source layer (`render/source.rs`) deliberately: the same single
//! `mpv_wait_event` thread per handle (ADR
//! `0000-libmpv-dynamic-loading.md` §10), the same `mpv_wakeup` on close, and
//! the same rule that `mpv_terminate_destroy` runs on a background thread with
//! a bounded wait and is abandoned rather than blocking the app.
//!
//! Two option decisions worth the paragraph:
//!
//! - **`pause=yes` before `mpv_initialize`.** A session's `loadfile` then
//!   starts paused, so a state machine command (`play`) is the only thing that
//!   makes sound; a session opened with `autoplay` issues exactly one `play`
//!   right after the load. Without it, a file would start playing before the
//!   session had applied the mute/volume the UI shows.
//! - **`volume-max=200` before `mpv_initialize`.** mpv's own default is 130:
//!   a `set volume 150` is then **rejected outright**, so SPEC §6.4's 150/200 %
//!   caps would never reach the player and the session's hold logic would
//!   never see the level it asked for. Upstream raises it the same way
//!   (`player.py:887-889`, `"volume_max": max(VOLUME_MAXIMUMS)`, "mpv refuses
//!   a volume past 130% otherwise").
//! - **No `vo` option at all.** libmpv picks its render API output when a
//!   render context attaches (SPEC §7.2); the P0.3 bridge owns that, and a
//!   playback handle must never end up with `vo=null`.
//!
//! Every command goes through `mpv_command_async` with an argument **array**
//! (`["loadfile", path, "replace"]`), never a concatenated string: a path with
//! spaces, quotes, `#`, `%` or a leading `-` cannot be reinterpreted as an
//! option or a shell word (SPEC §5.6).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::ffi::{abi, LoadedLibmpv, MpvError, MpvEventSnapshot, MpvHandle};
use crate::render::pixels::software_format;
use crate::render::surface::{RenderPipeline, RenderSurface};

use super::backend::{BackendError, BackendEvent, BackendEventKind, EndFileReason, EventSink, MpvBackend};
use super::model::{MediaSource, TrackKind, DEFAULT_MUTED, DEFAULT_VOLUME_PERCENT};

/// How long one `mpv_wait_event` waits before the loop re-checks the closing
/// flag: short enough that a close never waits on mpv, long enough not to spin.
const EVENT_WAIT_SECONDS: f64 = 0.2;
/// The bounded wait of the SPEC §7.3.5 teardown (upstream's abandon rule).
const STOP_WAIT: Duration = Duration::from_secs(5);
/// mpv's `volume-max` for a playback handle: upstream's
/// `max(VOLUME_MAXIMUMS)`, i.e. the highest cap the UI offers. With mpv's own
/// default of 130 a 150/200 % set is rejected (verified against libmpv 0.42),
/// so the SPEC §6.4 caps would be unreachable; a level mpv forced down would
/// also be adopted as a user change by the session's volume observer.
const VOLUME_MAX_OPTION_PERCENT: u16 = 200;

/// Everything set **before** `mpv_initialize` — the handle's option contract.
///
/// Pure on purpose: the option set is exactly what mpv sees, so a unit test
/// asserts it without libmpv and `tests/real_session.rs` proves the real
/// library accepts it (property reads and a 150 % volume set).
///
/// - `keep-open=always` and `osd-level=0` mirror upstream
///   (`player.py:880,890`): a `stop` keeps the last frame instead of clearing
///   the output, and seek/pause never burns OSD text or a progress bar into
///   the video.
/// - `volume` is the default **requested** volume (the multiplier `1.0`), not
///   the cap; `volume-max` is the highest cap, so a later `setVolumeMax(200)`
///   is not clamped by mpv.
pub fn pre_init_options(extra: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut options: Vec<(String, String)> = vec![
        ("vo".to_owned(), "libmpv".to_owned()),
        ("hwdec".to_owned(), "no".to_owned()),
        ("hwdec-extra-frames".to_owned(), "0".to_owned()),
        ("config".to_owned(), "no".to_owned()),
        ("load-scripts".to_owned(), "no".to_owned()),
        ("idle".to_owned(), "yes".to_owned()),
        ("keep-open".to_owned(), "always".to_owned()),
        ("keepaspect".to_owned(), "no".to_owned()),
        ("osd-level".to_owned(), "0".to_owned()),
        ("video-timing-offset".to_owned(), "0".to_owned()),
        ("vd-lavc-threads".to_owned(), "4".to_owned()),
        ("vd-lavc-dr".to_owned(), "no".to_owned()),
        ("audio-fallback-to-null".to_owned(), "yes".to_owned()),
        ("input-default-bindings".to_owned(), "no".to_owned()),
        ("terminal".to_owned(), "no".to_owned()),
        ("pause".to_owned(), "yes".to_owned()),
        ("volume".to_owned(), format!("{DEFAULT_VOLUME_PERCENT}")),
        (
            "volume-max".to_owned(),
            VOLUME_MAX_OPTION_PERCENT.to_string(),
        ),
        ("mute".to_owned(), if DEFAULT_MUTED { "yes" } else { "no" }.to_owned()),
    ];
    options.extend(
        extra
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
    );
    options
}

/// Option keys forwarded from `MediaSource::options` before `mpv_initialize`.
const PRE_INIT_SOURCE_KEYS: &[&str] = &[
    "vo",
    "ao",
    "hwdec",
    "hwdec-extra-frames",
    "mute",
    "volume",
    "volume-max",
    "loop-file",
    "sws-allow-zimg",
    "sws-scaler",
];

/// State shared with the event thread. Nothing here needs the session lock,
/// so the event thread never competes with commands.
struct Shared {
    closing: AtomicBool,
    generation: AtomicU64,
    sink: Mutex<Option<EventSink>>,
    hwdec_current: Mutex<Option<String>>,
    pipeline: Mutex<Option<Arc<RenderPipeline>>>,
}

impl Shared {
    fn sink(&self) -> Option<EventSink> {
        self.sink
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    fn emit(&self, kind: BackendEventKind) {
        let generation = self.generation.load(Ordering::SeqCst);
        if let Some(sink) = self.sink() {
            sink(BackendEvent::new(generation, kind));
        }
    }
}

/// A session's real libmpv player.
pub struct RealMpvBackend {
    state: Arc<Shared>,
    handle: Mutex<Option<Arc<MpvHandle>>>,
    events: Mutex<Option<JoinHandle<()>>>,
    pipeline: Mutex<Option<Arc<RenderPipeline>>>,
    library_path: String,
}

impl std::fmt::Debug for RealMpvBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RealMpvBackend")
            .field("library", &self.library_path)
            .field("closing", &self.state.closing.load(Ordering::SeqCst))
            .finish()
    }
}

impl RealMpvBackend {
    /// Create the handle, initialize it with the session's defaults, and start
    /// its one event thread.
    pub fn open(source: &MediaSource) -> Result<Arc<Self>, BackendError> {
        Self::open_with_options(source, &[])
    }

    /// [`RealMpvBackend::open`] with extra pre-initialize options.
    ///
    /// `ao=null` lives here, not in the app's defaults: a playback handle must
    /// keep the system audio output (SPEC §7.2), while an automated run — the
    /// integration test in `tests/real_session.rs` — must be able to prove
    /// playback without ever making a sound.
    pub fn open_with_options(
        source: &MediaSource,
        extra_options: &[(&str, &str)],
    ) -> Result<Arc<Self>, BackendError> {
        let library = LoadedLibmpv::load().map_err(|error| BackendError::local(error.to_string()))?;
        let library_path = library.path().to_owned();

        let mut merged_extras: Vec<(&str, &str)> = Vec::new();
        for (name, value) in &source.options {
            if PRE_INIT_SOURCE_KEYS.contains(&name.as_str()) {
                merged_extras.push((name.as_str(), value.as_str()));
            }
        }
        merged_extras.extend_from_slice(extra_options);

        let options = pre_init_options(&merged_extras);
        let effective_vo = options
            .iter()
            .rev()
            .find(|(name, _)| name == "vo")
            .map(|(_, value)| value.as_str())
            .unwrap_or("libmpv");
        let use_render_api = effective_vo == "libmpv";
        let has_zimg = if use_render_api {
            crate::render::sources().has_zimg()
        } else {
            false
        };
        let mut final_options = options;
        if use_render_api && has_zimg {
            if !final_options.iter().any(|(k, _)| k == "sws-allow-zimg") {
                final_options.push(("sws-allow-zimg".to_owned(), "no".to_owned()));
            }
            if !final_options.iter().any(|(k, _)| k == "sws-scaler") {
                final_options.push(("sws-scaler".to_owned(), "fast-bilinear".to_owned()));
            }
        }
        let pairs: Vec<(&str, &str)> = final_options
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        let handle = library
            .create_initialized_handle(pairs)
            .map_err(to_backend_error)?;
        let handle = Arc::new(handle);

        let pipeline = if use_render_api {
            let format = software_format(has_zimg);
            let id = format!("session-{}", uuid::Uuid::new_v4());
            match RenderPipeline::start(Arc::clone(&handle), id, format) {
                Ok(pipeline) => Some(pipeline),
                Err(error) => {
                    if let Ok(handle) = Arc::try_unwrap(handle) {
                        terminate_bounded(handle);
                    }
                    return Err(BackendError::local(error));
                }
            }
        } else {
            None
        };

        let state = Arc::new(Shared {
            closing: AtomicBool::new(false),
            generation: AtomicU64::new(1),
            sink: Mutex::new(None),
            hwdec_current: Mutex::new(None),
            pipeline: Mutex::new(pipeline.clone()),
        });
        let events = std::thread::Builder::new()
            .name("mpv-session-events".to_owned())
            .spawn({
                let handle = Arc::clone(&handle);
                let state = Arc::clone(&state);
                move || event_worker(handle, state)
            })
            .map_err(|error| {
                if let Some(p) = pipeline.as_ref() {
                    p.shutdown();
                }
                BackendError::local(format!("spawn the event thread: {error}"))
            })?;

        Ok(Arc::new(Self {
            state,
            handle: Mutex::new(Some(handle)),
            events: Mutex::new(Some(events)),
            pipeline: Mutex::new(pipeline),
            library_path,
        }))
    }

    /// The dylib backing this session (Checkup and logs).
    pub fn library_path(&self) -> &str {
        &self.library_path
    }

    fn handle(&self) -> Option<Arc<MpvHandle>> {
        self.handle
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    fn events(&self) -> MutexGuard<'_, Option<JoinHandle<()>>> {
        self.events
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    /// One async mpv command with an argv array.
    fn command(&self, args: &[&str]) -> Result<(), BackendError> {
        let Some(handle) = self.handle() else {
            return Err(BackendError::local("the player was shut down"));
        };
        handle
            .command_async(0, args)
            .map_err(to_backend_error)
    }

    fn set(&self, name: &str, value: &str) -> Result<(), BackendError> {
        self.command(&["set", name, value])
    }
}

impl MpvBackend for RealMpvBackend {
    fn load(&self, source: &MediaSource) -> Result<(), BackendError> {
        // Per-source options first: they must be in place when the file opens
        // (SPEC §7.8's timing rule for tracks and devices).
        for (name, value) in &source.options {
            self.set(name, value)?;
        }
        self.command(&["loadfile", &source.uri, "replace"])
    }

    fn play(&self) -> Result<(), BackendError> {
        self.set("pause", "no")
    }

    fn pause(&self) -> Result<(), BackendError> {
        self.set("pause", "yes")
    }

    fn stop(&self) -> Result<(), BackendError> {
        self.command(&["stop"])
    }

    fn seek_absolute_ms(&self, position_ms: i64, exact: bool) -> Result<(), BackendError> {
        let seconds = format!("{:.3}", position_ms.max(0) as f64 / 1000.0);
        let flags = if exact { "absolute+exact" } else { "absolute" };
        self.command(&["seek", seconds.as_str(), flags])
    }

    fn seek_relative_ms(&self, delta_ms: i64, exact: bool) -> Result<(), BackendError> {
        let seconds = format!("{:.3}", delta_ms as f64 / 1000.0);
        let flags = if exact { "relative+exact" } else { "relative" };
        self.command(&["seek", seconds.as_str(), flags])
    }

    fn set_volume_percent(&self, percent: f64) -> Result<(), BackendError> {
        let value = format!("{:.2}", percent.clamp(0.0, 200.0));
        self.set("volume", &value)
    }

    fn set_muted(&self, muted: bool) -> Result<(), BackendError> {
        self.set("mute", if muted { "yes" } else { "no" })
    }

    fn set_rate(&self, rate: f64) -> Result<(), BackendError> {
        let value = format!("{rate:.4}");
        self.set("speed", &value)
    }

    fn select_track(&self, kind: TrackKind, id: Option<i64>) -> Result<(), BackendError> {
        match id {
            Some(id) => {
                let value = id.to_string();
                self.set(kind.property(), &value)
            }
            None => self.set(kind.property(), "no"),
        }
    }

    fn set_custom_property(&self, name: &str, value: &str) -> Result<(), BackendError> {
        // mpv's `set` is asynchronous: a filter graph it refuses (as Homebrew's
        // FFmpeg refuses `sofalizer`) is reported on the event thread, never
        // here, so this cannot panic on a rejected filter.
        self.set(name, value)
    }

    fn run_custom_command(&self, args: &[&str]) -> Result<(), BackendError> {
        self.command(args)
    }

    fn custom_property_string(&self, name: &str) -> Result<Option<String>, BackendError> {
        let Some(handle) = self.handle() else {
            return Err(BackendError::local("the player was shut down"));
        };
        match handle.get_property_string(name) {
            Ok(value) => Ok(Some(value)),
            // `PROPERTY_UNAVAILABLE` before a file loads is not an error the
            // panel should show; any other code keeps its message.
            Err(error) if error.code == abi::error::PROPERTY_UNAVAILABLE => Ok(None),
            Err(error) => Err(to_backend_error(error)),
        }
    }

    fn track_list_json(&self) -> Result<String, BackendError> {
        let Some(handle) = self.handle() else {
            return Err(BackendError::local("the player was shut down"));
        };
        let node = handle.get_property_node("track-list").map_err(to_backend_error)?;
        Ok(track_list_json_of(&node.view()))
    }

    fn chapter_list_json(&self) -> Result<Option<String>, BackendError> {
        let Some(handle) = self.handle() else {
            return Err(BackendError::local("the player was shut down"));
        };
        match handle.get_property_node("chapter-list") {
            Ok(node) => Ok(Some(chapter_list_json_of(&node.view()))),
            // No file loaded yet, or one that lists no chapters at all.
            Err(error) if error.code == abi::error::PROPERTY_UNAVAILABLE => Ok(None),
            Err(error) => Err(to_backend_error(error)),
        }
    }

    fn seek_seconds(&self, at_s: f64, flags: &str) -> Result<(), BackendError> {
        // Issue #16: `f64`'s `Display` is the shortest text that parses back to
        // the same value, which is what an exact seek needs — the `{:.3}` in
        // `seek_absolute_ms` would round a half-frame offset away. mpv accepts
        // both, and `-0` is normalized because a command argument should not
        // depend on the sign of a zero.
        let seconds = if at_s == 0.0 {
            "0".to_owned()
        } else {
            format!("{at_s}")
        };
        self.command(&["seek", seconds.as_str(), flags])
    }

    fn step_frame_back(&self) -> Result<(), BackendError> {
        self.command(&["frame-back-step"])
    }

    fn wake(&self) {
        if let Some(handle) = self.handle() {
            // Interrupt the event thread's `mpv_wait_event` at once
            // (SPEC §7.3.3).
            handle.wakeup();
        }
    }

    /// The live handle behind this session, for a snapshot capture
    /// (P2.6, issue #21). Cloning the `Arc` keeps the core alive: the
    /// teardown's `terminate_destroy` consumes the handle
    /// (`ffi/handle.rs:476`), so it cannot run while a capture holds a
    /// clone, and it is called with the session's command lock held after its
    /// `is_closing` check (`ffi/handle.rs:41-48`, SPEC §7.3.1).
    fn capture_handle(&self) -> Option<Arc<MpvHandle>> {
        self.handle()
    }

    fn set_event_sink(&self, sink: EventSink) {
        *self
            .state
            .sink
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(sink);
    }

    fn set_generation(&self, generation: u64) {
        self.state.generation.store(generation, Ordering::SeqCst);
    }

    fn shutdown(&self) {
        self.begin_teardown();
        // Free the render context on its worker thread BEFORE terminating the core (SPEC §7.3.5).
        if let Some(pipeline) = self
            .pipeline
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
        {
            pipeline.shutdown();
        }
        self.state
            .pipeline
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        if let Some(events) = self.events().take() {
            // After a non-blocking shutdown this is the detached teardown
            // thread (bounded by its own terminate wait); otherwise it is the
            // event loop, which waits at most one `EVENT_WAIT_SECONDS` before
            // it sees the closing flag.
            let _ = events.join();
        }
        if let Some(handle) = self
            .handle
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
        {
            match Arc::try_unwrap(handle) {
                Ok(handle) => terminate_bounded(handle),
                Err(handle) => {
                    // A stuck event thread still owns a reference: leave the
                    // core to it rather than destroying it underneath
                    // (SPEC §7.3.5).
                    eprintln!("nativeplayer: a handle reference outlived its event thread");
                    drop(handle);
                }
            }
        }
    }

    fn shutdown_nonblocking(&self) {
        self.begin_teardown();
        let pipeline = self
            .pipeline
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        self.state
            .pipeline
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        let handle = self
            .handle
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        let events = self.events().take();
        let spawned = std::thread::Builder::new()
            .name("mpv-session-teardown".to_owned())
            .spawn(move || {
                if let Some(pipeline) = pipeline {
                    pipeline.shutdown();
                }
                if let Some(events) = events {
                    let _ = events.join();
                }
                // Bounded exactly like the blocking path: a hung core is
                // abandoned after `STOP_WAIT` instead of parking this thread
                // (and, through the quit loop, every later session's teardown)
                // forever (SPEC §7.3.5).
                if let Some(handle) = handle
                    && let Ok(handle) = Arc::try_unwrap(handle)
                {
                    terminate_bounded(handle);
                }
            });
        match spawned {
            // Kept so a later blocking `shutdown` (the quit teardown thread)
            // can wait for the core to be down, bounded by the terminate wait.
            Ok(thread) => *self.events() = Some(thread),
            Err(error) => {
                eprintln!("nativeplayer: cannot spawn the mpv teardown thread: {error}");
            }
        }
    }

    fn render_surface(&self) -> Option<Arc<dyn RenderSurface>> {
        self.pipeline
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
            .map(|p| p as Arc<dyn RenderSurface>)
    }

    fn free_render_context(&self) -> Result<(), BackendError> {
        let Some(pipeline) = self
            .pipeline
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
        else {
            return Ok(());
        };
        pipeline
            .free_render_context()
            .map_err(BackendError::local)
    }

    fn create_software_render_context(&self) -> Result<(), BackendError> {
        let Some(pipeline) = self
            .pipeline
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
        else {
            return Ok(());
        };
        pipeline
            .create_software_render_context()
            .map_err(BackendError::local)
    }

    fn hwdec_current(&self) -> Option<String> {
        self.state
            .hwdec_current
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    fn is_alive(&self) -> bool {
        !self.state.closing.load(Ordering::SeqCst)
    }
}

/// Serialize an `mpv_node` `track-list` into the panel's JSON shape.
///
/// Only the fields the panel shows and resolves are kept; a missing one is
/// simply absent, and a node of an unexpected kind yields an empty array rather
/// than a panic (the panel then shows no tracks, which is honest).
fn track_list_json_of(node: &crate::ffi::MpvNodeRef<'_>) -> String {
    let Some(list) = node.as_list() else {
        return "[]".to_owned();
    };
    let tracks: Vec<serde_json::Value> = list
        .iter()
        .filter_map(|(_, entry)| {
            let mut object = serde_json::Map::new();
            if let Some(id) = entry.get("id").and_then(|value| value.as_i64()) {
                object.insert("id".to_owned(), serde_json::json!(id));
            } else {
                return None;
            }
            if let Some(kind) = entry.get("type").and_then(|value| value.as_str()) {
                object.insert("type".to_owned(), serde_json::json!(kind));
            }
            for key in ["lang", "title", "codec", "external-filename"] {
                if let Some(value) = entry.get(key).and_then(|value| value.as_str())
                    && !value.is_empty()
                {
                    object.insert(key.to_owned(), serde_json::json!(value));
                }
            }
            for key in ["external", "default", "forced", "selected", "image"] {
                if let Some(value) = entry.get(key).and_then(|value| value.as_flag()) {
                    object.insert(key.to_owned(), serde_json::json!(value));
                }
            }
            for key in ["channels", "samplerate"] {
                if let Some(value) = entry.get(key).and_then(|value| value.as_i64()) {
                    object.insert(key.to_owned(), serde_json::json!(value));
                }
            }
            Some(serde_json::Value::Object(object))
        })
        .collect();
    serde_json::Value::Array(tracks).to_string()
}

/// Serialize an `mpv_node` `chapter-list` into the chapters feature's JSON
/// shape (issue #20): `[{"title": ..., "time": seconds}, …]`.
///
/// `title` is left out where mpv has none rather than written as `null`, and a
/// node of an unexpected kind yields an empty array (which reads as "no
/// chapters", the honest answer). A `time` that is neither a number nor a
/// double is left out, so no chapter is ever placed at a made-up time.
fn chapter_list_json_of(node: &crate::ffi::MpvNodeRef<'_>) -> String {
    let Some(list) = node.as_list() else {
        return "[]".to_owned();
    };
    let chapters: Vec<serde_json::Value> = list
        .iter()
        .filter_map(|(_, entry)| {
            let mut object = serde_json::Map::new();
            let time = entry
                .get("time")
                .and_then(|value| value.as_f64().or_else(|| value.as_i64().map(|s| s as f64)));
            object.insert("time".to_owned(), serde_json::json!(time?));
            if let Some(title) = entry.get("title").and_then(|value| value.as_str()) {
                object.insert("title".to_owned(), serde_json::json!(title));
            }
            Some(serde_json::Value::Object(object))
        })
        .collect();
    serde_json::Value::Array(chapters).to_string()
}

impl RealMpvBackend {
    /// Flag closing and wake the event thread: no command may reach the handle
    /// afterwards, because the session set `is_closing` under its own lock
    /// before calling this.
    fn begin_teardown(&self) {
        self.state.closing.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle() {
            handle.wakeup();
        }
    }
}

/// `mpv_terminate_destroy` blocks until the core is down, so it never runs on
/// the thread that asked to close; the wait is bounded and a stuck core is
/// logged and left to finish on its own (SPEC §7.3.5).
///
/// Both teardown paths (blocking `shutdown` and the non-blocking quit thread)
/// use it, so one hung core can delay the rest of the quit loop by at most
/// `STOP_WAIT` instead of parking it forever.
fn terminate_bounded(handle: MpvHandle) {
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    let spawned = std::thread::Builder::new()
        .name("mpv-session-terminate".to_owned())
        .spawn(move || {
            handle.terminate_destroy();
            let _ = done_tx.send(());
        });
    match spawned {
        Ok(thread) => match done_rx.recv_timeout(STOP_WAIT) {
            Ok(()) => {
                let _ = thread.join();
            }
            Err(_) => {
                // Detached on purpose: joining it would block past the budget.
                eprintln!("nativeplayer: mpv core did not stop within 5 s");
            }
        },
        Err(error) => eprintln!("nativeplayer: cannot spawn the mpv terminate thread: {error}"),
    }
}

/// The single `mpv_wait_event` caller for this handle (SPEC §7.3.3).
fn event_worker(handle: Arc<MpvHandle>, state: Arc<Shared>) {
    // Only the properties a session uses: position, duration, transport,
    // volume, tracks, decoded size and end of file. Cache/network properties
    // have no meaning for local files (issue #7's scope note).
    const TIME_POS: u64 = 1;
    const DURATION: u64 = 2;
    const PAUSE: u64 = 3;
    const VOLUME: u64 = 4;
    const MUTE: u64 = 5;
    const SPEED: u64 = 6;
    const EOF_REACHED: u64 = 7;
    const WIDTH: u64 = 8;
    const HEIGHT: u64 = 9;
    const AID: u64 = 10;
    const SID: u64 = 11;
    const HWDEC_CURRENT: u64 = 12;
    for (id, name, format) in [
        (TIME_POS, "time-pos", abi::format::DOUBLE),
        (DURATION, "duration", abi::format::DOUBLE),
        (PAUSE, "pause", abi::format::FLAG),
        (VOLUME, "volume", abi::format::DOUBLE),
        (MUTE, "mute", abi::format::FLAG),
        (SPEED, "speed", abi::format::DOUBLE),
        (EOF_REACHED, "eof-reached", abi::format::FLAG),
        (WIDTH, "width", abi::format::INT64),
        (HEIGHT, "height", abi::format::INT64),
        (AID, "aid", abi::format::STRING),
        (SID, "sid", abi::format::STRING),
        (HWDEC_CURRENT, "hwdec-current", abi::format::STRING),
    ] {
        // Failures are not fatal: a property this libmpv does not have simply
        // stays unreported, and playback goes on.
        let _ = handle.observe_property(id, name, format);
    }

    while !state.closing.load(Ordering::SeqCst) {
        let event = handle.wait_event(EVENT_WAIT_SECONDS);
        match event.id() {
            abi::event::PROPERTY_CHANGE => {
                if let Some(hwdec) = string_property_event(&event, "hwdec-current") {
                    *state
                        .hwdec_current
                        .lock()
                        .unwrap_or_else(|error| error.into_inner()) = Some(hwdec);
                }
                if let Some(kind) = property_event(&event) {
                    if let Some(pipeline) = state
                        .pipeline
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .clone()
                    {
                        match kind {
                            BackendEventKind::VideoWidth(w) => pipeline.set_video_size(Some(w), None),
                            BackendEventKind::VideoHeight(h) => pipeline.set_video_size(None, Some(h)),
                            _ => {}
                        }
                    }
                    state.emit(kind);
                }
            }
            abi::event::FILE_LOADED => state.emit(BackendEventKind::FileLoaded),
            abi::event::PLAYBACK_RESTART => {
                state.emit(BackendEventKind::PlaybackRestart);
                state.emit(BackendEventKind::SeekCompleted);
            }
            abi::event::END_FILE => {
                if let Some(end) = event.end_file() {
                    state.emit(BackendEventKind::EndFile(end_file_event(end)));
                }
            }
            abi::event::SHUTDOWN => {
                state.emit(BackendEventKind::Shutdown);
                break;
            }
            _ => {}
        }
    }
}

/// Map `mpv_end_file_reason` plus its error code to the session's event.
fn end_file_event(end: &abi::MpvEventEndFile) -> super::backend::EndFileEvent {
    let reason = match end.reason {
        abi::end_file_reason::EOF => EndFileReason::Eof,
        abi::end_file_reason::STOP => EndFileReason::Stop,
        abi::end_file_reason::QUIT => EndFileReason::Quit,
        abi::end_file_reason::ERROR => EndFileReason::Error,
        abi::end_file_reason::REDIRECT => EndFileReason::Redirect,
        _ => EndFileReason::Unknown,
    };
    let error = (reason == EndFileReason::Error).then(|| {
        // `mpv_error_string` is not reachable from here without the library
        // table; the code alone is meaningless to a user, so the session layer
        // shows this text plus the code the backend recorded.
        format!("playback failed (mpv error {})", end.error)
    });
    super::backend::EndFileEvent { reason, error }
}

/// Copy an observed property's value while libmpv still owns it: the pointer
/// is only valid until the next `mpv_wait_event` (see `MpvEventSnapshot`).
///
/// # Safety
///
/// Reading the payload is `unsafe` in `MpvEventSnapshot`'s terms; this
/// function does it immediately, inside the event step.
fn property_event(event: &MpvEventSnapshot) -> Option<BackendEventKind> {
    let property = event.property()?;
    if property.data.is_null() {
        // `PROPERTY_UNAVAILABLE`: before a file loads, for instance.
        return None;
    }
    // SAFETY: the format field says what the pointer refers to, and each value
    // is read immediately, before the next `wait_event`.
    unsafe {
        match property.format {
            abi::format::DOUBLE => {
                let value = *(property.data.cast::<f64>());
                if !value.is_finite() {
                    return None;
                }
                match property.name {
                    "time-pos" => Some(BackendEventKind::PositionMs(
                        (value * 1000.0).round() as i64,
                    )),
                    "duration" => Some(BackendEventKind::DurationMs(
                        (value.max(0.0) * 1000.0).round() as i64,
                    )),
                    "volume" => Some(BackendEventKind::VolumePercent(value)),
                    "speed" => Some(BackendEventKind::Rate(value)),
                    _ => None,
                }
            }
            abi::format::FLAG => {
                let value = *(property.data.cast::<std::ffi::c_int>()) != 0;
                match property.name {
                    "pause" => Some(BackendEventKind::Paused(value)),
                    "mute" => Some(BackendEventKind::Muted(value)),
                    "eof-reached" => Some(BackendEventKind::EofReached(value)),
                    _ => None,
                }
            }
            abi::format::INT64 => {
                let value = *(property.data.cast::<i64>());
                match property.name {
                    "width" => Some(BackendEventKind::VideoWidth(
                        u32::try_from(value.max(0)).unwrap_or(0),
                    )),
                    "height" => Some(BackendEventKind::VideoHeight(
                        u32::try_from(value.max(0)).unwrap_or(0),
                    )),
                    _ => None,
                }
            }
            abi::format::STRING => {
                let ptr = *(property.data.cast::<*const std::ffi::c_char>());
                let text = if ptr.is_null() {
                    String::new()
                } else {
                    std::ffi::CStr::from_ptr(ptr).to_string_lossy().into_owned()
                };
                let parsed = if text.is_empty() || text == "no" {
                    None
                } else {
                    text.parse::<i64>().ok()
                };
                match property.name {
                    "aid" => Some(BackendEventKind::AudioTrack(parsed)),
                    "sid" => Some(BackendEventKind::SubtitleTrack(parsed)),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

fn string_property_event(event: &MpvEventSnapshot, name: &str) -> Option<String> {
    let property = event.property()?;
    if property.name != name || property.format != abi::format::STRING || property.data.is_null() {
        return None;
    }
    // SAFETY: libmpv owns the C string pointer for the duration of this event.
    unsafe {
        let ptr = *(property.data.cast::<*const std::ffi::c_char>());
        if ptr.is_null() {
            return None;
        }
        std::ffi::CStr::from_ptr(ptr)
            .to_str()
            .ok()
            .map(str::to_owned)
    }
}

/// Map libmpv's structured error to the engine's (both carry `mpv_error_string`
/// text, so the UI never shows a bare code).
fn to_backend_error(error: MpvError) -> BackendError {
    BackendError::new(error.code, error.message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::model::VOLUME_MAXIMUMS;

    #[test]
    fn the_pre_init_options_mirror_upstream_and_raise_the_volume_cap() {
        let options = pre_init_options(&[("ao", "null")]);
        let get = |name: &str| {
            options
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
                .unwrap_or_else(|| panic!("the `{name}` option is missing"))
        };
        // H-1: without this, mpv clamps 150/200 % to its own default of 130 and
        // the observed property would overwrite the user's request.
        assert_eq!(get("volume-max"), "200");
        assert_eq!(
            VOLUME_MAX_OPTION_PERCENT,
            *VOLUME_MAXIMUMS.iter().max().expect("a highest cap"),
            "mpv's ceiling must cover every cap the UI offers"
        );
        // L-2: the initial volume is the requested default, not the cap.
        assert_eq!(get("volume"), "100");
        assert_eq!(DEFAULT_VOLUME_PERCENT, 100.0);
        // M-3: upstream parity (player.py:880,890).
        assert_eq!(get("keep-open"), "always");
        assert_eq!(get("osd-level"), "0");
        // The session starts paused and mpv never runs its own scripts.
        assert_eq!(get("pause"), "yes");
        assert_eq!(get("load-scripts"), "no");
        // The upstream `muted = true` default.
        assert_eq!(get("mute"), "yes");
        // Per-run extras land last, so a test can override a default.
        assert_eq!(get("ao"), "null");
    }

    #[test]
    fn per_run_options_are_appended_last_so_a_caller_can_override_one() {
        let options = pre_init_options(&[("ao", "null"), ("volume-max", "130")]);
        assert!(options.iter().any(|(k, v)| k == "vo" && v == "libmpv"));
        assert!(options.iter().any(|(k, v)| k == "config" && v == "no"));
        assert!(options.iter().any(|(k, v)| k == "keepaspect" && v == "no"));
        assert!(options.iter().any(|(k, v)| k == "hwdec" && v == "no"));
        assert!(options.iter().any(|(k, v)| k == "hwdec-extra-frames" && v == "0"));
        assert!(options.iter().any(|(k, v)| k == "vd-lavc-threads" && v == "4"));
        assert!(options.iter().any(|(k, v)| k == "vd-lavc-dr" && v == "no"));
        assert!(options.iter().any(|(k, v)| k == "input-default-bindings" && v == "no"));
        assert_eq!(
            &options[options.len() - 2..],
            &[
                ("ao".to_owned(), "null".to_owned()),
                ("volume-max".to_owned(), "130".to_owned()),
            ]
        );
    }

    #[test]
    fn every_end_file_reason_maps_to_the_model() {
        let base = abi::MpvEventEndFile {
            reason: abi::end_file_reason::EOF,
            error: 0,
            playlist_entry_id: 0,
            playlist_insert_id: 0,
            playlist_insert_num_entries: 0,
        };
        assert_eq!(end_file_event(&base).reason, EndFileReason::Eof);
        for (mpv, expected) in [
            (abi::end_file_reason::STOP, EndFileReason::Stop),
            (abi::end_file_reason::QUIT, EndFileReason::Quit),
            (abi::end_file_reason::ERROR, EndFileReason::Error),
            (abi::end_file_reason::REDIRECT, EndFileReason::Redirect),
            (99, EndFileReason::Unknown),
        ] {
            let event = end_file_event(&abi::MpvEventEndFile { reason: mpv, ..base });
            assert_eq!(event.reason, expected);
        }
    }

    #[test]
    fn an_error_end_file_carries_a_readable_message() {
        let event = end_file_event(&abi::MpvEventEndFile {
            reason: abi::end_file_reason::ERROR,
            error: -13,
            playlist_entry_id: 0,
            playlist_insert_id: 0,
            playlist_insert_num_entries: 0,
        });
        let message = event.error.expect("an error message");
        assert!(message.contains("mpv error -13"), "{message}");
        // A non-error reason carries no message.
        let ok = end_file_event(&abi::MpvEventEndFile {
            reason: abi::end_file_reason::EOF,
            error: 0,
            playlist_entry_id: 0,
            playlist_insert_id: 0,
            playlist_insert_num_entries: 0,
        });
        assert!(ok.error.is_none());
    }
}
