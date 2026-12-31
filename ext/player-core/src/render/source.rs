//! One video source: an mpv core decoding a local file with the software
//! renderer writing frames into a [`FrameRing`].
//!
//! Two threads per source, and the contract between them and everything else
//! is SPEC §7.3–§7.4:
//!
//! - **Event thread** — the only caller of `mpv_wait_event`. It observes
//!   `time-pos`, `pause`, `width` and `height`, which is how the bridge knows
//!   a file really loaded and its clock really advances.
//! - **Render worker** — owns the `mpv_render_context` and is the only caller
//!   of `mpv_render_*`. `render.h` forbids anything else on that thread
//!   ("the thread does not call libmpv API functions other than the
//!   mpv_render_* functions"), which is why properties are read on the event
//!   thread and not here. It never waits on the audio clock
//!   (`MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME = 0`).
//!
//! The update callback only sets a flag and notifies a condvar — never calls
//! mpv, never takes the ring's lock. A finished frame is published under the
//! ring's lock and then `GpuWaker::wake()` schedules the view's next frame,
//! so `GpuRenderer::animating()` can stay `false` (SPEC §8.2).

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use nsh_core::prelude::*;
use nsh_gpu::GpuWaker;

use crate::ffi::abi;
use crate::ffi::{LoadedLibmpv, MpvEventSnapshot, MpvHandle, MpvRenderContext, RenderParams};

use super::pixels::{
    render_target_bytes, sanitize_render_size, software_format, stride_for_width,
};
use super::ring::{Frame, FrameRing};
use super::source_control::{
    LOOP_JUMP_COOLDOWN_MS, LOOP_MAX_WAIT_MS, LoopDecision, MAX_VOLUME_PERCENT,
    PlaybackOpenOptions, decide_loop, parse_sub_add,
};

/// How long a divider drag may keep changing the render size before the
/// software buffer is reallocated (upstream's 150 ms quiet period, SPEC §8.5).
/// The view keeps drawing the last frame stretched meanwhile.
pub const RESIZE_QUIET: Duration = Duration::from_millis(150);

/// The render target size used until the view reports a size and the video
/// reports its own.
const DEFAULT_TARGET: (u32, u32) = (640, 360);

/// How long a teardown waits for a thread that must finish before the core can
/// be terminated (upstream `STOP_WAIT_MS`): past it, the thread is taken to be
/// stuck in a driver call and is left behind rather than freezing the app
/// (SPEC §7.3.5).
const STOP_WAIT: Duration = Duration::from_secs(5);

/// mpv options set **before** `mpv_initialize` for a software-render
/// playback handle (SPEC §7.2, cross-checked against upstream
/// `player.py`'s `_options`).
///
/// `vo=libmpv` is what makes libmpv route video into the render API instead
/// of picking an output that wants a window. Never `vo=null` here: that is
/// only for throwaway probes (`create_silent_probe_handle`).
///
/// `silent` uses `ao=null`: every automated run (benchmark, off-screen test)
/// must be inaudible with up to 16 sources playing (AGENTS.md §4.2). P1.1
/// owns real audio routing.
pub fn playback_options(silent: bool, has_zimg: bool) -> Vec<(&'static str, &'static str)> {
    let mut options: Vec<(&'static str, &'static str)> = vec![
        ("vo", "libmpv"),
        // The baseline SW render path decodes with the CPU (`hwdec` comes in
        // P2.8); `no` is explicit so a user mpv.conf can never turn it on.
        ("hwdec", "no"),
        // Never read the user's mpv.conf or scripts: the app owns its
        // options (SPEC §7.2), and a stray `wid`/`vo=gpu` would break the
        // render API.
        ("config", "no"),
        ("load-scripts", "no"),
        ("idle", "yes"),
        ("keep-open", "always"),
        ("loop-file", "inf"),
        // The picture fills the render target; the view quad places it
        // (aspect/letterbox is ours, SPEC §8.4).
        ("keepaspect", "no"),
        ("osd-level", "0"),
        ("video-timing-offset", "0"),
        // Upstream's frame-memory rule: 4 decode threads, not one per core
        // (110 MB less RAM per 1080p video with no measured frame loss).
        ("vd-lavc-threads", "4"),
        ("vd-lavc-dr", "no"),
        ("audio-fallback-to-null", "yes"),
        ("input-default-bindings", "no"),
        ("terminal", "no"),
    ];
    if silent {
        options.push(("ao", "null"));
        options.push(("mute", "yes"));
    }
    if has_zimg {
        // zimg's default lanczos-with-dither costs ~190% of a core per 1080p
        // video in the software renderer; swscale's fast bilinear looks like
        // the OpenGL renderer's bilinear and costs a third of that
        // (upstream `player.py` `_is_software` comment).
        options.push(("sws-allow-zimg", "no"));
        options.push(("sws-scaler", "fast-bilinear"));
    }
    options
}

/// What the shell and the benchmark read about one source.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct SourceMetrics {
    /// The id the view binds with (`gpuView`'s `sourceId`).
    pub id: String,
    /// The file being played.
    pub path: String,
    /// The render target width in pixels (the software buffer's).
    pub width: u32,
    /// The render target height in pixels.
    pub height: u32,
    /// The video's own width in pixels, `0` before the file loaded.
    pub source_width: u32,
    /// The video's own height in pixels.
    pub source_height: u32,
    /// Frames the render worker rendered and published.
    pub frames_rendered: u64,
    /// Frames drained without drawing because the cell was hidden.
    pub frames_skipped: u64,
    /// The newest published frame's sequence number.
    pub publish_seq: u64,
    /// mpv's `time-pos` in milliseconds (the event thread's latest report).
    pub time_pos_ms: i64,
    /// Whether mpv reported `file-loaded`.
    pub loaded: bool,
    /// Whether mpv reported `pause`.
    pub paused: bool,
    /// Whether mpv reached the end of the file (with `loop-file=inf`, only a
    /// stop or an error gets here).
    pub eof: bool,
    /// Whether the view showing it is visible (`skip_rendering` otherwise).
    pub visible: bool,
    /// The first structured error of the source, empty when healthy.
    pub error: String,
}

/// What the shell reads about one source: playback state, every field of it a
/// cached atomic or an immutable string, so reading a status **never** touches
/// libmpv from the JS thread.
///
/// Deliberately separate from [`SourceMetrics`]: the benchmark's struct is a
/// stable public shape external `SourceMetrics { … }` literals depend on, and
/// adding fields to it would break them.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct SourceStatus {
    /// The id the view binds with (`gpuView`'s `sourceId`).
    pub id: String,
    /// The file being played.
    pub path: String,
    /// The video's own width in pixels, `0` before the file loaded.
    pub source_width: u32,
    /// The video's own height in pixels.
    pub source_height: u32,
    /// mpv's `time-pos` in milliseconds (the event thread's latest report).
    pub time_pos_ms: i64,
    /// The file's duration in milliseconds, `0` until mpv reports one.
    pub duration_ms: i64,
    /// Whether mpv reported `pause`.
    pub paused: bool,
    /// Whether mpv reported `mute`.
    pub muted: bool,
    /// mpv's `volume` in percent (rounded).
    pub volume_percent: i64,
    /// mpv's `speed`.
    pub rate: f64,
    /// Whether mpv reported `file-loaded`.
    pub loaded: bool,
    /// Whether mpv reached the end of the file.
    pub eof: bool,
    /// Frames the render worker rendered and published.
    pub frames_rendered: u64,
    /// Selected audio track id (`None` when disabled or unknown).
    pub audio_track: Option<i64>,
    /// Selected subtitle track id (`None` when disabled or unknown).
    pub subtitle_track: Option<i64>,
    /// Active hardware decoder reported by libmpv (`hwdec-current`), empty if unknown.
    pub hwdec_current: String,
    /// The first structured error of the source, empty when healthy.
    pub error: String,
}

/// What the render worker and the view share besides the ring.
struct Shared {
    closing: AtomicBool,
    /// A render is owed even if mpv reports no new frame (a resize or the
    /// cell becoming visible again, SPEC §8.5).
    redraw: AtomicBool,
    visible: AtomicBool,
    frames_rendered: AtomicU64,
    frames_skipped: AtomicU64,
    seq: AtomicU64,
    time_pos_ms: AtomicI64,
    /// The file's duration, from the event thread's `duration` observer.
    duration_ms: AtomicI64,
    /// mpv's `mute`, from the event thread's `mute` observer.
    muted: AtomicBool,
    /// mpv's `volume` in percent, from the event thread's `volume` observer.
    volume_percent: AtomicI64,
    /// mpv's `speed` times 10 000, from the event thread's `speed` observer
    /// (an `AtomicI64` keeps the cache lock free and the rounding explicit).
    speed_x10000: AtomicI64,
    source_width: AtomicU32,
    source_height: AtomicU32,
    paused: AtomicBool,
    loaded: AtomicBool,
    eof: AtomicBool,
    failed: Mutex<Option<String>>,
    requested: Mutex<Requested>,
    /// `(view id, waker, visible)` for every `gpuView` currently showing this source.
    wakers: Mutex<Vec<(u64, GpuWaker, bool)>>,
    signal: Arc<Signal>,
}

impl Shared {
    fn new() -> Self {
        Self {
            closing: AtomicBool::new(false),
            redraw: AtomicBool::new(true),
            visible: AtomicBool::new(false),
            frames_rendered: AtomicU64::new(0),
            frames_skipped: AtomicU64::new(0),
            seq: AtomicU64::new(0),
            time_pos_ms: AtomicI64::new(0),
            duration_ms: AtomicI64::new(0),
            muted: AtomicBool::new(false),
            volume_percent: AtomicI64::new(100),
            speed_x10000: AtomicI64::new(10_000),
            source_width: AtomicU32::new(0),
            source_height: AtomicU32::new(0),
            paused: AtomicBool::new(false),
            loaded: AtomicBool::new(false),
            eof: AtomicBool::new(false),
            failed: Mutex::new(None),
            requested: Mutex::new(Requested::default()),
            wakers: Mutex::new(Vec::new()),
            signal: Arc::new(Signal::default()),
        }
    }
}

/// The render size a view asked for, and when it last changed (the quiet
/// period is measured from it).
#[derive(Default)]
struct Requested {
    size: Option<(u32, u32)>,
    changed_at: Option<Instant>,
}

impl Requested {
    /// Record a requested render size, clamped to what the software renderer
    /// may be asked for (see [`sanitize_render_size`]): the value comes from a
    /// cell's box in float pixels, so it can be anything at all.
    fn set(&mut self, width: f32, height: f32) {
        let size = sanitize_render_size(width, height);
        if self.size != Some(size) {
            self.size = Some(size);
            self.changed_at = Some(Instant::now());
        }
    }
}

/// The render worker's wakeup: an update callback's flag plus a condvar.
#[derive(Default)]
struct Signal {
    dirty: Mutex<bool>,
    wake: Condvar,
}

impl Signal {
    fn notify(&self) {
        let mut dirty = self.lock();
        *dirty = true;
        self.wake.notify_one();
    }

    /// Wait up to `timeout` for an update; `true` when one arrived.
    fn wait(&self, timeout: Duration) -> bool {
        let mut dirty = self.lock();
        if !*dirty {
            let (result, _) = self
                .wake
                .wait_timeout(dirty, timeout)
                .unwrap_or_else(|error| error.into_inner());
            dirty = result;
        }
        let arrived = *dirty;
        *dirty = false;
        arrived
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, bool> {
        self.dirty.lock().unwrap_or_else(|error| error.into_inner())
    }
}

/// `mpv_render_context_set_update_callback`: sets the flag and notifies the
/// render worker. Never calls mpv, never touches the ring (SPEC §7.4).
unsafe extern "C" fn on_update(data: *mut std::ffi::c_void) {
    if data.is_null() {
        return;
    }
    // SAFETY: `data` is the `Arc<Signal>` kept alive for exactly as long as
    // the render context has this callback installed.
    let signal = unsafe { &*(data.cast::<Signal>()) };
    signal.notify();
}

/// One playing source, owned by [`super::registry::SourceRegistry`] — not by
/// a view, so mounting a `gpuView` never creates or destroys playback
/// (SPEC §5.3).
pub struct VideoSource {
    id: String,
    path: String,
    handle: Mutex<Option<Arc<MpvHandle>>>,
    shared: Arc<Shared>,
    ring: Arc<FrameRing>,
    worker: Mutex<Option<JoinHandle<()>>>,
    events: Mutex<Option<JoinHandle<()>>>,
    /// Signalled by the render worker once its render context is freed: what
    /// bounds `shutdown`'s wait (SPEC §7.3: never freeze the app on a stuck
    /// GPU driver call).
    worker_done: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    /// The A-B loop's input and its lazily spawned jump worker (ADR `0002`).
    loops: Arc<LoopShared>,
    loop_worker: Mutex<Option<JoinHandle<()>>>,
}

/// The A-B loop's commands and its worker's wakeup.
///
/// libmpv's native `ab-loop-a`/`ab-loop-b` is never set (ADR `0002`): the
/// worker is the loop. It reads the cached `time-pos` atomic, decides with
/// [`super::source_control::decide_loop`] and sends **one** non-blocking exact
/// seek, never a JS timer and never a blocking mpv call.
struct LoopShared {
    /// Whether a loop range is set.
    enabled: AtomicBool,
    /// The range's start and end, in milliseconds.
    start_ms: AtomicI64,
    end_ms: AtomicI64,
    /// The earliest time (the worker's own monotonic clock) the next jump may
    /// fire: the cooldown that stops a burst of seeks at one end position.
    next_allowed_jump_ms: AtomicI64,
    wake: Mutex<bool>,
    wake_cv: Condvar,
}

impl LoopShared {
    fn new() -> Self {
        Self {
            enabled: AtomicBool::new(false),
            start_ms: AtomicI64::new(0),
            end_ms: AtomicI64::new(0),
            next_allowed_jump_ms: AtomicI64::new(0),
            wake: Mutex::new(false),
            wake_cv: Condvar::new(),
        }
    }

    /// Tell the worker its input changed (or the source is closing).
    fn notify(&self) {
        let mut dirty = self
            .wake
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *dirty = true;
        self.wake_cv.notify_all();
    }

    /// Sleep up to `timeout_ms`, waking early on a change. A `notify` that
    /// arrived before the call makes this return at once (the flag is the
    /// predicate `wait_timeout` itself never checks).
    fn wait(&self, timeout_ms: u64) {
        let mut dirty = self
            .wake
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !*dirty {
            let (guard, _) = self
                .wake_cv
                .wait_timeout(dirty, Duration::from_millis(timeout_ms))
                .unwrap_or_else(|error| error.into_inner());
            dirty = guard;
        }
        *dirty = false;
    }
}

impl std::fmt::Debug for VideoSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoSource")
            .field("id", &self.id)
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl VideoSource {
    /// Create the mpv handle, its software render context and both threads,
    /// then load `path`.
    ///
    /// `silent` uses `ao=null` (required for automated runs); the option set is
    /// exactly the one `playback_options` has always produced.
    pub fn open(
        library: &LoadedLibmpv,
        has_zimg: bool,
        id: String,
        path: String,
        silent: bool,
    ) -> Result<Self, String> {
        let options = PlaybackOpenOptions {
            silent: Some(silent),
            ..PlaybackOpenOptions::default()
        };
        Self::open_with(library, has_zimg, id, path, &options)
    }

    /// Create the source with the shell's option set (decode policy, initial
    /// volume and mute, `loop-file`, `volume-max`).
    pub fn open_with(
        library: &LoadedLibmpv,
        has_zimg: bool,
        id: String,
        path: String,
        options: &PlaybackOpenOptions,
    ) -> Result<Self, String> {
        // Local playback only: a streaming URL must never reach libmpv
        // (SPEC §10.5, ADR 0002's scope). `file://` is resolved by the shell
        // before it gets here, so any other scheme is refused loudly.
        if path.contains("://") {
            return Err("streaming URLs are not supported (local files only)".to_owned());
        }
        if !std::path::Path::new(&path).is_file() {
            return Err(format!("no such file: {path}"));
        }
        let options = options.options(has_zimg);
        let handle = library
            .create_initialized_handle(
                options
                    .iter()
                    .map(|(name, value)| (name.as_str(), value.as_str())),
            )
            .map_err(|error| format!("mpv_initialize: {error}"))?;
        let handle = Arc::new(handle);
        let shared = Arc::new(Shared::new());
        let ring = Arc::new(FrameRing::new());

        // The render context must exist before playback starts, or libmpv
        // picks a video output that wants a window (render.h "Context and
        // handle lifecycle"). The worker creates it and reports readiness
        // before `open` queues `loadfile`.
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let format = software_format(has_zimg);
        let worker = match std::thread::Builder::new()
            .name(format!("mpv-render-{id}"))
            .spawn({
                let handle = Arc::clone(&handle);
                let shared = Arc::clone(&shared);
                let ring = Arc::clone(&ring);
                move || render_worker(handle, shared, ring, format, ready_tx, done_tx)
            }) {
            Ok(worker) => worker,
            Err(error) => {
                // No thread was started; the core exists but was never played,
                // so terminating it is all that is left to do.
                if let Ok(handle) = Arc::try_unwrap(handle) {
                    terminate_in_background(handle);
                }
                return Err(format!("spawn render worker: {error}"));
            }
        };

        // Every failure from here on runs the same teardown: stop the threads
        // with bounds, free the render context on its own thread, and
        // terminate the core on a background thread. No path leaks a worker or
        // an mpv core (a half-open source is a full one until it is undone).
        let mut opening = Opening {
            handle: Arc::clone(&handle),
            shared: Arc::clone(&shared),
            ring: Arc::clone(&ring),
            worker: Some(worker),
            worker_done: Some(done_rx),
            events: None,
        };
        match ready_rx.recv_timeout(STOP_WAIT) {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                opening.abort();
                return Err(error);
            }
            Err(error) => {
                opening.abort();
                return Err(format!("render context was not ready: {error}"));
            }
        }

        match std::thread::Builder::new()
            .name(format!("mpv-events-{id}"))
            .spawn({
                let handle = Arc::clone(&handle);
                let shared = Arc::clone(&shared);
                move || event_worker(handle, shared)
            }) {
            Ok(events) => opening.events = Some(events),
            Err(error) => {
                opening.abort();
                return Err(format!("spawn event thread: {error}"));
            }
        }

        // The path is one argument of an argument array, never a shell
        // string: a name starting with `-` cannot become an option
        // (SPEC §7.2).
        if let Err(error) = handle.command_async(0, &["loadfile", &path, "replace"]) {
            opening.abort();
            return Err(format!("loadfile: {error}"));
        }

        Ok(Self {
            id,
            path,
            handle: Mutex::new(Some(handle)),
            shared,
            ring,
            worker: Mutex::new(opening.worker.take()),
            events: Mutex::new(opening.events.take()),
            worker_done: Mutex::new(opening.worker_done.take()),
            loops: Arc::new(LoopShared::new()),
            loop_worker: Mutex::new(None),
        })
    }

    /// The source's id (`gpuView` `sourceId`).
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The file it plays.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The newest finished frame, if one has been rendered.
    pub fn latest(&self) -> Option<Arc<Frame>> {
        self.ring.ready()
    }

    /// The video's own size in pixels (`width`/`height` from mpv), `(0, 0)`
    /// before the file loaded. Lock free: the view reads it on the render
    /// thread to fit the picture's aspect inside its cell (SPEC §8.4 does the
    /// fit on the GPU quad, so mpv fills the buffer with `keepaspect=no`).
    pub fn video_size(&self) -> (u32, u32) {
        (
            self.shared.source_width.load(Ordering::Relaxed),
            self.shared.source_height.load(Ordering::Relaxed),
        )
    }

    /// Register the waker of a view showing this source, so a finished frame
    /// schedules exactly one frame of that view (`GpuRenderer::animating()`
    /// stays `false`).
    pub fn attach(&self, view_id: u64, waker: GpuWaker) {
        self.attach_visible(view_id, waker, true);
    }

    /// Register (or update) a view's waker and visibility. Aggregate source
    /// visibility is true if ANY attached view is visible, so dropping an old
    /// view during a remount never freezes the live view.
    pub fn attach_visible(&self, view_id: u64, waker: GpuWaker, visible: bool) {
        let mut wakers = self.wakers();
        if let Some(slot) = wakers.iter_mut().find(|(id, _, _)| *id == view_id) {
            slot.1 = waker;
            slot.2 = visible;
        } else {
            wakers.push((view_id, waker, visible));
        }
        let any_visible = wakers.iter().any(|(_, _, v)| *v);
        drop(wakers);
        self.set_visible(any_visible);
    }

    /// Unregister the waker of a view that is going away and recompute
    /// visibility from any remaining attached views.
    pub fn detach(&self, view_id: u64) {
        let mut wakers = self.wakers();
        wakers.retain(|(id, _, _)| *id != view_id);
        let any_visible = wakers.iter().any(|(_, _, v)| *v);
        drop(wakers);
        self.set_visible(any_visible);
    }

    /// Whether the cell is on screen: `skip_rendering` when it is not, so a
    /// hidden cell never uploads or wakes anything (SPEC §8.5).
    pub fn set_visible(&self, visible: bool) {
        if self.shared.visible.swap(visible, Ordering::SeqCst) != visible {
            // Coming back on screen owes a frame even while paused.
            self.request_redraw();
        }
    }

    /// Ask the software renderer for a render target of this pixel size
    /// (applied after [`RESIZE_QUIET`] of quiet). `NaN`, infinities and absurd
    /// values are clamped by [`sanitize_render_size`].
    pub fn request_size(&self, width: f32, height: f32) {
        let mut requested = self.requested();
        requested.set(width, height);
    }

    /// Render the next frame even if mpv reports no new one (a resize or a
    /// visibility transition).
    pub fn request_redraw(&self) {
        self.shared.redraw.store(true, Ordering::SeqCst);
        self.shared.signal.notify();
    }

    /// This source's metrics.
    pub fn metrics(&self) -> SourceMetrics {
        // One guard for both fields: `std::sync::Mutex` is not reentrant, so
        // two `self.requested()` reads in one expression deadlock (and take
        // the render worker down with them).
        let requested = {
            let requested = self.requested();
            requested.size.unwrap_or((0, 0))
        };
        SourceMetrics {
            id: self.id.clone(),
            path: self.path.clone(),
            width: requested.0,
            height: requested.1,
            source_width: self.shared.source_width.load(Ordering::SeqCst),
            source_height: self.shared.source_height.load(Ordering::SeqCst),
            frames_rendered: self.shared.frames_rendered.load(Ordering::SeqCst),
            frames_skipped: self.shared.frames_skipped.load(Ordering::SeqCst),
            publish_seq: self.shared.seq.load(Ordering::SeqCst),
            time_pos_ms: self.shared.time_pos_ms.load(Ordering::SeqCst),
            loaded: self.shared.loaded.load(Ordering::SeqCst),
            paused: self.shared.paused.load(Ordering::SeqCst),
            eof: self.shared.eof.load(Ordering::SeqCst),
            visible: self.shared.visible.load(Ordering::SeqCst),
            error: self
                .shared
                .failed
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone()
                .unwrap_or_default(),
        }
    }

    /// This source's playback status (id, position, duration, pause/mute,
    /// volume, rate, load state, frames and error).
    ///
    /// Every field is a cached atomic or an owned string: the JS thread can
    /// read this at 2 Hz per cell without ever calling libmpv.
    pub fn status(&self) -> SourceStatus {
        SourceStatus {
            id: self.id.clone(),
            path: self.path.clone(),
            source_width: self.shared.source_width.load(Ordering::SeqCst),
            source_height: self.shared.source_height.load(Ordering::SeqCst),
            time_pos_ms: self.shared.time_pos_ms.load(Ordering::SeqCst),
            duration_ms: self.shared.duration_ms.load(Ordering::SeqCst),
            paused: self.shared.paused.load(Ordering::SeqCst),
            muted: self.shared.muted.load(Ordering::SeqCst),
            volume_percent: self.shared.volume_percent.load(Ordering::SeqCst),
            rate: self.shared.speed_x10000.load(Ordering::SeqCst) as f64 / 10_000.0,
            loaded: self.shared.loaded.load(Ordering::SeqCst),
            eof: self.shared.eof.load(Ordering::SeqCst),
            frames_rendered: self.shared.frames_rendered.load(Ordering::SeqCst),
            audio_track: None,
            subtitle_track: None,
            hwdec_current: String::new(),
            error: self
                .shared
                .failed
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone()
                .unwrap_or_default(),
        }
    }

    /// Whether this source is shutting down: checked inside the command lock
    /// before any handle is touched (SPEC §7.3).
    fn is_closing(&self) -> bool {
        self.shared.closing.load(Ordering::SeqCst)
    }

    /// Send one `command_async` argument array, or answer `false` when the
    /// source is closing or gone. Holds the handle lock across the closing
    /// check and non-blocking `command_async` so `shutdown` cannot drop the
    /// last `Arc<MpvHandle>` on the JS thread.
    fn run_async(&self, args: &[&str]) -> bool {
        let guard = self
            .handle
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if self.is_closing() {
            return false;
        }
        let Some(handle) = guard.as_ref() else {
            return false;
        };
        handle.command_async(0, args).is_ok()
    }

    /// `["set", name, value]` through the same non-blocking path every other
    /// property write uses (`engine/real.rs`): one uniform async route, no
    /// blocking `mpv_set_property` on the JS thread.
    fn set_async(&self, name: &str, value: &str) -> bool {
        self.run_async(&["set", name, value])
    }

    /// Start or resume playback.
    ///
    /// The cached `paused` flag is set **before** the command is queued: the
    /// overlay and the status line must react at once, and the `pause`
    /// observer confirms the authoritative value within one event tick. A
    /// poll in between therefore sees the new value, never a stale one.
    pub fn play(&self) -> bool {
        if self.is_closing() {
            return false;
        }
        self.shared.paused.store(false, Ordering::SeqCst);
        self.set_async("pause", "no")
    }

    /// Pause playback.
    pub fn pause(&self) -> bool {
        if self.is_closing() {
            return false;
        }
        self.shared.paused.store(true, Ordering::SeqCst);
        self.set_async("pause", "yes")
    }

    /// Flip pause, optimistically storing the value the command sets.
    pub fn toggle_pause(&self) -> bool {
        if self.is_closing() {
            return false;
        }
        let was_paused = self.shared.paused.fetch_xor(true, Ordering::SeqCst);
        self.set_async("pause", if was_paused { "no" } else { "yes" })
    }

    /// Stop playback, keeping the file loaded (`keep-open=always`).
    pub fn stop(&self) -> bool {
        if self.is_closing() {
            return false;
        }
        self.shared.paused.store(false, Ordering::SeqCst);
        self.run_async(&["stop"])
    }

    /// `seek absolute` (or `absolute+exact`) to `position_ms`.
    pub fn seek_absolute(&self, position_ms: i64, exact: bool) -> bool {
        let seconds = format!("{:.3}", position_ms.max(0) as f64 / 1000.0);
        let flags = if exact { "absolute+exact" } else { "absolute" };
        self.run_async(&["seek", seconds.as_str(), flags])
    }

    /// `seek relative` (or `relative+exact`) by `delta_ms`.
    pub fn seek_relative(&self, delta_ms: i64, exact: bool) -> bool {
        let seconds = format!("{:.3}", delta_ms as f64 / 1000.0);
        let flags = if exact { "relative+exact" } else { "relative" };
        self.run_async(&["seek", seconds.as_str(), flags])
    }

    /// Set the volume in percent, clamped to what the app allows.
    pub fn set_volume_percent(&self, percent: i64) -> bool {
        if self.is_closing() {
            return false;
        }
        let percent = percent.clamp(0, MAX_VOLUME_PERCENT);
        self.shared.volume_percent.store(percent, Ordering::SeqCst);
        self.set_async("volume", &percent.to_string())
    }

    /// Mute or unmute.
    pub fn set_muted(&self, muted: bool) -> bool {
        if self.is_closing() {
            return false;
        }
        self.shared.muted.store(muted, Ordering::SeqCst);
        self.set_async("mute", if muted { "yes" } else { "no" })
    }

    /// Flip mute, optimistically storing the value the command sets.
    pub fn toggle_mute(&self) -> bool {
        if self.is_closing() {
            return false;
        }
        let was_muted = self.shared.muted.fetch_xor(true, Ordering::SeqCst);
        self.set_async("mute", if was_muted { "no" } else { "yes" })
    }

    /// Set the playback speed (`0.2`–`12.0`, as the engine clamps it).
    pub fn set_rate(&self, rate: f64) -> bool {
        if self.is_closing() || !rate.is_finite() {
            return false;
        }
        let rate = rate.clamp(0.2, 12.0);
        self.shared
            .speed_x10000
            .store((rate * 10_000.0).round() as i64, Ordering::SeqCst);
        self.set_async("speed", &format!("{rate:.4}"))
    }

    /// Select an audio or subtitle track (`track_id` `None` turns it off).
    pub fn select_track(&self, kind: &str, track_id: Option<i64>) -> bool {
        let property = match kind {
            "audio" => "aid",
            "subtitle" => "sid",
            _ => return false,
        };
        match track_id {
            Some(track_id) if track_id >= 0 => self.set_async(property, &track_id.to_string()),
            _ => self.set_async(property, "no"),
        }
    }

    /// Write one picture property from the shell's allowlist.
    pub fn set_source_property(&self, name: &str, value: &str) -> bool {
        if !super::source_control::is_allowed_property(name) {
            return false;
        }
        self.set_async(name, value)
    }

    /// Run the shell's one allowed command (`["sub-add", path]`).
    pub fn run_source_command(&self, args_json: &str) -> bool {
        let Ok(args) = parse_sub_add(args_json) else {
            return false;
        };
        let borrowed: Vec<&str> = args.iter().map(String::as_str).collect();
        self.run_async(&borrowed)
    }

    /// Set the A-B loop range, in milliseconds; `null` on either side clears
    /// it (ADR `0002`).
    ///
    /// The range is enforced by the background worker's exact seeks: libmpv's
    /// `ab-loop-a`/`ab-loop-b` is never touched, and no JS timer drives it.
    pub fn set_loop_range(&self, start_ms: Option<i64>, end_ms: Option<i64>) -> bool {
        let (Some(start), Some(end)) = (start_ms, end_ms) else {
            return self.clear_loop();
        };
        if start < 0 || end <= start || self.is_closing() {
            return false;
        }
        self.loops.start_ms.store(start, Ordering::SeqCst);
        self.loops.end_ms.store(end, Ordering::SeqCst);
        self.loops.next_allowed_jump_ms.store(0, Ordering::SeqCst);
        self.loops.enabled.store(true, Ordering::SeqCst);
        self.loops.notify();
        self.ensure_loop_worker();
        true
    }

    /// Stop enforcing the A-B loop (normal playback continues).
    pub fn clear_loop(&self) -> bool {
        self.loops.enabled.store(false, Ordering::SeqCst);
        self.loops.next_allowed_jump_ms.store(0, Ordering::SeqCst);
        self.loops.notify();
        true
    }

    /// Spawn the loop worker on first use, never at open: a cell that never
    /// loops runs no extra thread.
    fn ensure_loop_worker(&self) {
        let mut worker = self
            .loop_worker
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if worker.is_some() || self.is_closing() {
            return;
        }
        let Some(handle) = self.handle() else {
            return;
        };
        let shared = Arc::clone(&self.shared);
        let loops = Arc::clone(&self.loops);
        let name = format!("mpv-loop-{}", self.id);
        match std::thread::Builder::new()
            .name(name)
            .spawn(move || loop_worker(handle, shared, loops))
        {
            Ok(spawned) => *worker = Some(spawned),
            Err(error) => eprintln!("nativeplayer: cannot spawn the A-B loop worker: {error}"),
        }
    }

    /// Stop both threads, free the render context (on the render worker, as
    /// libmpv requires) and terminate the core on a background thread with a
    /// bounded wait (SPEC §7.3 close order).
    pub fn shutdown(&self) {
        let Some(handle) = self.handle() else {
            // Already shut down.
            return;
        };
        let worker = self.worker.lock().ok().and_then(|mut worker| worker.take());
        let worker_done = self
            .worker_done
            .lock()
            .ok()
            .and_then(|mut done| done.take());
        let events = self.events.lock().ok().and_then(|mut events| events.take());
        // The A-B loop worker wakes on this flag too; it holds no render
        // context, so it can be stopped before or after the others.
        self.loops.enabled.store(false, Ordering::SeqCst);
        self.loops.notify();
        let stopped = stop_threads(&handle, &self.shared, worker, worker_done, events);
        if let Some(loop_worker) = self
            .loop_worker
            .lock()
            .ok()
            .and_then(|mut worker| worker.take())
        {
            // It waits at most `LOOP_MAX_WAIT_MS`, so this join cannot hang.
            let _ = loop_worker.join();
        }
        self.ring.clear();
        self.wakers().clear();
        // The threads are joined and the render context freed, so this is the
        // last `Arc<MpvHandle>`: `try_unwrap` gives back the handle whose
        // `terminate_destroy` consumes it. If a thread could not be stopped (a
        // stuck driver call), its own clone is still alive: dropping ours
        // leaves the core to that thread rather than destroying it underneath.
        drop(handle);
        let handle = self
            .handle
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        if let Some(handle) = handle {
            if !stopped {
                eprintln!("nativeplayer: leaving the mpv core to its stuck render worker");
                return;
            }
            match Arc::try_unwrap(handle) {
                Ok(handle) => terminate_in_background(handle),
                Err(handle) => {
                    eprintln!("nativeplayer: a handle reference outlived its threads");
                    drop(handle);
                }
            }
        }
    }

    fn handle(&self) -> Option<Arc<MpvHandle>> {
        self.handle
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    fn wakers(&self) -> std::sync::MutexGuard<'_, Vec<(u64, GpuWaker, bool)>> {
        self.shared
            .wakers
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    fn requested(&self) -> std::sync::MutexGuard<'_, Requested> {
        self.shared
            .requested
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }
}

impl Drop for VideoSource {
    fn drop(&mut self) {
        // The safety net for a source that left the registry without
        // `shutdown` (a bug): both loops stop on the flag, so nothing spins
        // forever. Cleanup proper — join, free the render context, terminate —
        // is `shutdown`'s.
        self.shared.closing.store(true, Ordering::SeqCst);
        self.shared.signal.notify();
        self.loops.enabled.store(false, Ordering::SeqCst);
        self.loops.notify();
        if let Some(handle) = self.handle.lock().ok().and_then(|handle| handle.clone()) {
            handle.wakeup();
        }
    }
}

/// Stop a source's threads, waiting for the render worker with a bound: only
/// once it has freed its render context (its word on `worker_done`) may the
/// core be terminated (SPEC §7.3 close order). Returns whether they stopped in
/// time; when they did not, the caller must leave the core alone — the worker's
/// own `Arc<MpvHandle>` keeps it alive.
fn stop_threads(
    handle: &MpvHandle,
    shared: &Shared,
    worker: Option<JoinHandle<()>>,
    worker_done: Option<std::sync::mpsc::Receiver<()>>,
    events: Option<JoinHandle<()>>,
) -> bool {
    shared.closing.store(true, Ordering::SeqCst);
    shared.signal.notify();
    handle.wakeup();
    // The render worker frees the context, which can block in a driver call:
    // wait for its word rather than join it blindly.
    // `Disconnected` means the worker already exited (e.g. render-context
    // creation failed and it returned early, or it panicked) and dropped
    // `done_tx`: its context is gone and the thread can be joined at once,
    // so normal background termination must still proceed.
    let finished = worker_done.is_some_and(|done| {
        matches!(
            done.recv_timeout(STOP_WAIT),
            Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        )
    });
    if finished {
        if let Some(worker) = worker {
            let _ = worker.join();
        }
    } else {
        eprintln!("nativeplayer: the render worker did not stop within 5 s; leaving it");
        // Dropped detached: its `Arc<MpvHandle>` outlives this source.
    }
    // The event thread only ever waits 100 ms on `mpv_wait_event` and checks
    // `closing` each round, so joining it cannot hang on mpv.
    if let Some(events) = events {
        let _ = events.join();
    }
    finished
}

/// A source that is opening but not yet returned: every early error runs
/// [`Opening::abort`], so a half-open source never leaks a render worker thread
/// or an mpv core.
struct Opening {
    handle: Arc<MpvHandle>,
    shared: Arc<Shared>,
    ring: Arc<FrameRing>,
    worker: Option<JoinHandle<()>>,
    worker_done: Option<std::sync::mpsc::Receiver<()>>,
    events: Option<JoinHandle<()>>,
}

impl Opening {
    /// Undo a half-open source: stop both threads (bounded), free the render
    /// context on the render worker, then terminate the core in the background.
    fn abort(self) {
        let stopped = stop_threads(
            &self.handle,
            &self.shared,
            self.worker,
            self.worker_done,
            self.events,
        );
        self.ring.clear();
        if !stopped {
            // The worker still owns the core's lifetime; nothing may be
            // destroyed under it.
            return;
        }
        match Arc::try_unwrap(self.handle) {
            Ok(handle) => terminate_in_background(handle),
            Err(handle) => {
                eprintln!("nativeplayer: a failed open left a handle reference behind");
                drop(handle);
            }
        }
    }
}

/// `mpv_terminate_destroy` blocks until the core is down, so it never runs on
/// the thread that called `shutdown` (the JS thread). The wait here is
/// bounded: a core that will not stop is logged and left to finish on its own
/// rather than freezing the app (SPEC §7.3.5).
fn terminate_in_background(handle: MpvHandle) {
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    let spawned = std::thread::Builder::new()
        .name("mpv-teardown".to_owned())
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
                // Detached on purpose: `terminate_destroy` is still running
                // and joining it would block the caller past the budget.
                eprintln!("nativeplayer: mpv core did not stop within 5 s");
            }
        },
        Err(error) => eprintln!("nativeplayer: cannot spawn the mpv teardown thread: {error}"),
    }
}

/// Force a frame rate independent clock: the worker never spins, mpv's
/// update callback wakes it.
fn render_worker(
    handle: Arc<MpvHandle>,
    shared: Arc<Shared>,
    ring: Arc<FrameRing>,
    format: &'static str,
    ready: std::sync::mpsc::Sender<Result<(), String>>,
    done: std::sync::mpsc::Sender<()>,
) {
    let mut params = RenderParams::new();
    params.push_api_type(abi::RENDER_API_TYPE_SW);
    let mut context = match MpvRenderContext::create(&handle, &mut params) {
        Ok(context) => context,
        Err(error) => {
            let _ = ready.send(Err(format!("mpv_render_context_create(sw): {error}")));
            return;
        }
    };
    let callback = Arc::into_raw(Arc::clone(&shared.signal));
    // SAFETY: the callback only sets a flag and notifies a condvar, and the
    // `Arc<Signal>` behind `callback` lives until after the context is freed.
    unsafe {
        context.set_update_callback(
            Some(on_update),
            callback.cast_mut().cast::<std::ffi::c_void>(),
        );
    }
    let _ = ready.send(Ok(()));

    let mut applied: Option<(u32, u32)> = None;
    let mut last_error = String::new();
    while !shared.closing.load(Ordering::SeqCst) {
        shared.signal.wait(Duration::from_millis(200));
        if shared.closing.load(Ordering::SeqCst) {
            break;
        }
        let flags = context.update();
        let redraw = shared.redraw.swap(false, Ordering::SeqCst);
        let size = choose_target(&shared, applied);
        let size_changed = applied != Some(size);
        if flags & abi::RENDER_UPDATE_FRAME == 0 && !redraw && !size_changed {
            continue;
        }
        if size_changed {
            applied = Some(size);
        }
        let (width, height) = size;

        if !shared.visible.load(Ordering::SeqCst) || shared.source_width.load(Ordering::SeqCst) == 0
        {
            // Drain mpv's queue without converting or waking anything: the
            // hidden-cell rule (SPEC §7.4, §8.5).
            let mut skip = RenderParams::new();
            skip.push_skip_rendering(true);
            skip.push_block_for_target_time(false);
            if let Err(error) = context.render(&mut skip) {
                note_error(&shared, &mut last_error, &error.to_string());
            } else {
                shared.frames_skipped.fetch_add(1, Ordering::Relaxed);
            }
            continue;
        }

        // The size came through `sanitize_render_size`, and the length is
        // checked: libmpv writes `stride * height` bytes, so a wrapped length
        // would be a heap overflow inside mpv, not a Rust panic.
        let Some(needed) = render_target_bytes(width, height) else {
            note_error(&shared, &mut last_error, "render target size overflowed usize");
            continue;
        };
        let stride = stride_for_width(width);
        let mut buffer = ring.take_buffer(needed);
        if buffer.len() < needed {
            note_error(
                &shared,
                &mut last_error,
                "render buffer shorter than stride * height",
            );
            continue;
        }
        let mut draw = RenderParams::new();
        draw.push_sw_size(width as std::ffi::c_int, height as std::ffi::c_int);
        draw.push_sw_format(format);
        draw.push_sw_stride(stride);
        // SAFETY: the buffer is `stride * height` bytes, 64-byte aligned, and
        // owned by this thread until `publish` hands it to the ring; libmpv
        // finishes writing before `render` returns.
        unsafe { draw.push_sw_pointer(buffer.as_mut_ptr()) };
        // Never let the render thread sleep on the audio clock (SPEC §7.4).
        draw.push_block_for_target_time(false);
        match context.render(&mut draw) {
            Ok(()) => {
                let seq = ring.publish(Frame {
                    seq: shared.seq.load(Ordering::Relaxed) + 1,
                    width,
                    height,
                    stride,
                    pixels: buffer,
                });
                shared.seq.store(seq, Ordering::SeqCst);
                shared.frames_rendered.fetch_add(1, Ordering::Relaxed);
                let wakers = shared
                    .wakers
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .clone();
                for (_, waker, _) in wakers {
                    waker.wake();
                }
            }
            Err(error) => note_error(&shared, &mut last_error, &error.to_string()),
        }
    }

    // The order libmpv requires: drop the callback, free the context on the
    // thread that rendered with it, then let the caller terminate the core
    // (SPEC §7.3 close order).
    // SAFETY: replacing the callback with none is allowed and guarantees no
    // callback runs after this point.
    unsafe { context.set_update_callback(None, std::ptr::null_mut()) };
    drop(context);
    // SAFETY: the `Arc<Signal>` from `into_raw`, released exactly once here,
    // after the last possible callback.
    unsafe { drop(Arc::from_raw(callback)) };
    // The context is gone: `shutdown` may join this thread and terminate the
    // core now.
    let _ = done.send(());
}

/// The render target size this pass uses: the view's request once it has been
/// quiet for [`RESIZE_QUIET`], else whatever was applied before, else the
/// video's own size, else [`DEFAULT_TARGET`].
fn choose_target(shared: &Shared, applied: Option<(u32, u32)>) -> (u32, u32) {
    let requested = {
        let requested = shared
            .requested
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        match (requested.size, requested.changed_at) {
            // Already sanitized when it was set.
            (Some(size), Some(changed_at)) if changed_at.elapsed() >= RESIZE_QUIET => Some(size),
            _ => None,
        }
    };
    if let Some(size) = requested {
        return size;
    }
    if let Some(size) = applied {
        return size;
    }
    // The video's own `width`/`height` come from mpv as `i64`; they are
    // clamped here as well so no path reaches libmpv with a size it cannot
    // take (a broken stream can report anything).
    let width = shared.source_width.load(Ordering::SeqCst);
    let height = shared.source_height.load(Ordering::SeqCst);
    if width > 0 && height > 0 {
        sanitize_render_size(width as f32, height as f32)
    } else {
        DEFAULT_TARGET
    }
}

fn note_error(shared: &Shared, last: &mut String, message: &str) {
    if last == message {
        return;
    }
    *last = message.to_owned();
    let mut failed = shared
        .failed
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if failed.is_none() {
        *failed = Some(message.to_owned());
    }
}

/// The A-B loop's one worker (ADR `0002`): it never uses libmpv's
/// `ab-loop-a`/`ab-loop-b`, never runs a JS timer, and never calls a blocking
/// mpv function. It reads the cached `time-pos`/`duration` atomics, asks the
/// pure [`decide_loop`] what to do, and sends **one** non-blocking exact seek
/// per jump with a cooldown between jumps.
fn loop_worker(handle: Arc<MpvHandle>, shared: Arc<Shared>, loops: Arc<LoopShared>) {
    let started = Instant::now();
    while !shared.closing.load(Ordering::SeqCst) {
        if !loops.enabled.load(Ordering::SeqCst) {
            loops.wait(LOOP_MAX_WAIT_MS as u64);
            continue;
        }

        let now_ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
        let decision = decide_loop(
            shared.time_pos_ms.load(Ordering::SeqCst),
            loops.start_ms.load(Ordering::SeqCst),
            loops.end_ms.load(Ordering::SeqCst),
            now_ms,
            loops.next_allowed_jump_ms.load(Ordering::SeqCst),
        );

        match decision {
            LoopDecision::Wait { timeout_ms } => loops.wait(timeout_ms),
            LoopDecision::Jump { target_ms } => {
                loops.next_allowed_jump_ms.store(
                    now_ms.saturating_add(LOOP_JUMP_COOLDOWN_MS),
                    Ordering::SeqCst,
                );
                if shared.closing.load(Ordering::SeqCst) {
                    break;
                }
                let seconds = format!("{:.3}", target_ms.max(0) as f64 / 1000.0);
                if let Err(error) =
                    handle.command_async(0, &["seek", seconds.as_str(), "absolute+exact"])
                {
                    eprintln!("nativeplayer: A-B loop seek failed: {error}");
                }
                // The cooldown sleep is the burst guard: this position can
                // never fire a second seek inside it.
                loops.wait(LOOP_JUMP_COOLDOWN_MS as u64);
            }
        }
    }
}

/// The single `mpv_wait_event` caller for this source (SPEC §7.3.3): it turns
/// the observed properties into the metrics the UI and the benchmark read.
fn event_worker(handle: Arc<MpvHandle>, shared: Arc<Shared>) {
    const TIME_POS: u64 = 1;
    const PAUSE: u64 = 2;
    const WIDTH: u64 = 3;
    const HEIGHT: u64 = 4;
    // New observations always take the next id: renumbering 1..4 would make a
    // hot-reloaded shell read a duration as a position.
    const DURATION: u64 = 5;
    const MUTE: u64 = 6;
    const VOLUME: u64 = 7;
    const SPEED: u64 = 8;
    // Failures here are not fatal: the metrics stay at 0 rather than the
    // source refusing to open, and libmpv reported the reason.
    let _ = handle.observe_property(TIME_POS, "time-pos", abi::format::DOUBLE);
    let _ = handle.observe_property(PAUSE, "pause", abi::format::FLAG);
    let _ = handle.observe_property(WIDTH, "width", abi::format::INT64);
    let _ = handle.observe_property(HEIGHT, "height", abi::format::INT64);
    let _ = handle.observe_property(DURATION, "duration", abi::format::DOUBLE);
    let _ = handle.observe_property(MUTE, "mute", abi::format::FLAG);
    let _ = handle.observe_property(VOLUME, "volume", abi::format::DOUBLE);
    let _ = handle.observe_property(SPEED, "speed", abi::format::DOUBLE);

    while !shared.closing.load(Ordering::SeqCst) {
        let event = handle.wait_event(0.1);
        match event.id() {
            abi::event::PROPERTY_CHANGE => read_property(&event, &shared),
            abi::event::FILE_LOADED => {
                shared.loaded.store(true, Ordering::SeqCst);
                shared.eof.store(false, Ordering::SeqCst);
            }
            abi::event::END_FILE => {
                // `loop-file=inf` keeps a file playing, so this is a stop, a
                // seek error or the end of a non-looping entry.
                shared.eof.store(true, Ordering::SeqCst);
            }
            abi::event::SHUTDOWN => break,
            _ => {}
        }
    }
}

/// Copy an observed property's value while libmpv still owns it: the pointer
/// is only valid until the next `mpv_wait_event` (see `MpvEventSnapshot`).
fn read_property(event: &MpvEventSnapshot, shared: &Shared) {
    let Some(property) = event.property() else {
        return;
    };
    if property.data.is_null() {
        // `PROPERTY_UNAVAILABLE`: before a file loads, for instance.
        return;
    }
    // SAFETY: the format field says what the pointer refers to, and both are
    // read immediately, before the next `wait_event`.
    unsafe {
        match property.format {
            abi::format::DOUBLE if property.name == "time-pos" => {
                let seconds = *(property.data.cast::<f64>());
                if seconds.is_finite() {
                    shared
                        .time_pos_ms
                        .store((seconds * 1000.0).round() as i64, Ordering::SeqCst);
                }
            }
            abi::format::DOUBLE if property.name == "duration" => {
                let seconds = *(property.data.cast::<f64>());
                if seconds.is_finite() && seconds >= 0.0 {
                    shared
                        .duration_ms
                        .store((seconds * 1000.0).round() as i64, Ordering::SeqCst);
                }
            }
            abi::format::DOUBLE if property.name == "volume" => {
                let percent = *(property.data.cast::<f64>());
                if percent.is_finite() {
                    shared
                        .volume_percent
                        .store(percent.clamp(0.0, 200.0).round() as i64, Ordering::SeqCst);
                }
            }
            abi::format::DOUBLE if property.name == "speed" => {
                let rate = *(property.data.cast::<f64>());
                if rate.is_finite() {
                    shared
                        .speed_x10000
                        .store((rate * 10_000.0).round() as i64, Ordering::SeqCst);
                }
            }
            abi::format::FLAG if property.name == "pause" => {
                let paused = *(property.data.cast::<std::ffi::c_int>()) != 0;
                shared.paused.store(paused, Ordering::SeqCst);
            }
            abi::format::FLAG if property.name == "mute" => {
                let muted = *(property.data.cast::<std::ffi::c_int>()) != 0;
                shared.muted.store(muted, Ordering::SeqCst);
            }
            abi::format::INT64 if property.name == "width" => {
                let width = *(property.data.cast::<i64>());
                if width > 0 {
                    let prev = shared
                        .source_width
                        .swap(u32::try_from(width).unwrap_or(0), Ordering::SeqCst);
                    if prev == 0 {
                        shared.redraw.store(true, Ordering::SeqCst);
                        shared.signal.notify();
                    }
                }
            }
            abi::format::INT64 if property.name == "height" => {
                let height = *(property.data.cast::<i64>());
                if height > 0 {
                    let prev = shared
                        .source_height
                        .swap(u32::try_from(height).unwrap_or(0), Ordering::SeqCst);
                    if prev == 0 {
                        shared.redraw.store(true, Ordering::SeqCst);
                        shared.signal.notify();
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::pixels::{MAX_RENDER_PIXELS, MAX_RENDER_SIDE, MIN_RENDER_SIDE};
    use super::*;

    #[test]
    fn playback_options_never_pick_a_null_video_output() {
        for silent in [false, true] {
            for has_zimg in [false, true] {
                let options = playback_options(silent, has_zimg);
                let get = |name: &str| {
                    options
                        .iter()
                        .find(|(key, _)| *key == name)
                        .map(|(_, value)| *value)
                };
                assert_eq!(get("vo"), Some("libmpv"), "render API needs libmpv");
                assert_eq!(get("hwdec"), Some("no"), "the SW baseline decodes CPU-side");
                assert_eq!(get("config"), Some("no"));
                assert_eq!(get("load-scripts"), Some("no"));
                assert_eq!(get("keepaspect"), Some("no"));
                assert_eq!(get("loop-file"), Some("inf"));
                assert_eq!(get("ao"), silent.then_some("null"));
                assert_eq!(get("sws-allow-zimg"), has_zimg.then_some("no"));
                assert_eq!(get("sws-scaler"), has_zimg.then_some("fast-bilinear"));
                // The one option that must never appear: a null VO on a
                // playback handle means no render context ever gets frames.
                assert!(
                    options
                        .iter()
                        .all(|(key, value)| *key != "vo" || *value != "null")
                );
            }
        }
    }

    #[test]
    fn an_update_callback_only_sets_a_flag() {
        let signal = Arc::new(Signal::default());
        let raw = Arc::into_raw(Arc::clone(&signal));
        // SAFETY: the pointer is the `Arc<Signal>` we just made.
        unsafe { on_update(raw.cast_mut().cast::<std::ffi::c_void>()) };
        assert!(signal.wait(Duration::ZERO), "the flag is set");
        assert!(!signal.wait(Duration::ZERO), "and cleared when read");
        // SAFETY: the matching `into_raw`.
        unsafe { drop(Arc::from_raw(raw)) };
    }

    #[test]
    fn a_fresh_source_reports_the_documented_default_status_values() {
        // The status a cell reads before mpv has said anything: no duration,
        // no mute, 100 % volume, normal speed. Nothing here may be left at 0
        // by accident (a rate of 0 would show as a stuck cell).
        let shared = Shared::new();
        assert_eq!(shared.duration_ms.load(Ordering::SeqCst), 0);
        assert!(!shared.muted.load(Ordering::SeqCst));
        assert!(!shared.paused.load(Ordering::SeqCst));
        assert_eq!(shared.volume_percent.load(Ordering::SeqCst), 100);
        assert_eq!(shared.speed_x10000.load(Ordering::SeqCst), 10_000);
    }

    #[test]
    fn the_loop_state_starts_disabled_and_wakes_on_demand() {
        let loops = LoopShared::new();
        assert!(!loops.enabled.load(Ordering::SeqCst));
        assert_eq!(loops.start_ms.load(Ordering::SeqCst), 0);
        assert_eq!(loops.end_ms.load(Ordering::SeqCst), 0);
        // A notify makes the next wait return at once (not after its timeout):
        // `clear_loop` relies on this when a source is closing.
        loops.enabled.store(true, Ordering::SeqCst);
        loops.notify();
        let started = Instant::now();
        loops.wait(5_000);
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "a pending notify must not sleep for the whole timeout"
        );
    }

    /// Load the real library, or skip where there is none (CI).
    fn loaded_libmpv_or_skip(test: &str) -> Option<LoadedLibmpv> {
        match LoadedLibmpv::load() {
            Ok(library) => Some(library),
            Err(error) => {
                eprintln!("SKIP {test}: libmpv unavailable ({}): {error}", error.problem_kind());
                None
            }
        }
    }

    #[test]
    fn aborting_a_half_open_source_stops_its_threads_and_its_core() {
        // The teardown every failed `open` runs: both threads stopped (the
        // render worker's word waited for, bounded), then the core terminated
        // in the background. A thread that will not stop must not hang it.
        let Some(library) = loaded_libmpv_or_skip("aborting_a_half_open_source") else {
            return;
        };
        let handle = Arc::new(
            library
                .create_silent_probe_handle()
                .expect("a silent probe handle"),
        );
        let shared = Arc::new(Shared::new());
        let ring = Arc::new(FrameRing::new());
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let worker = {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || {
                while !shared.closing.load(Ordering::SeqCst) {
                    shared.signal.wait(Duration::from_millis(20));
                }
                // Stands in for "the render context is freed".
                let _ = done_tx.send(());
            })
        };
        let events = {
            let handle = Arc::clone(&handle);
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || {
                while !shared.closing.load(Ordering::SeqCst) {
                    let _ = handle.wait_event(0.05);
                }
            })
        };
        let opening = Opening {
            handle,
            shared,
            ring,
            worker: Some(worker),
            worker_done: Some(done_rx),
            events: Some(events),
        };
        let started = Instant::now();
        opening.abort();
        assert!(
            started.elapsed() < STOP_WAIT,
            "aborting a half-open source blocked for {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn a_null_update_callback_data_is_ignored() {
        // SAFETY: the callback must tolerate a missing payload rather than
        // dereference NULL from an mpv thread.
        unsafe { on_update(std::ptr::null_mut()) };
    }

    #[test]
    fn a_requested_size_is_clamped_before_it_can_reach_libmpv() {
        // A view's box in float pixels can be anything; a size must never be
        // `NaN`, zero, odd, or past what `stride * height` may allocate.
        let mut requested = Requested::default();
        requested.set(f32::NAN, f32::INFINITY);
        assert_eq!(requested.size, Some((MIN_RENDER_SIDE, MAX_RENDER_SIDE)));
        requested.set(-5.0, 0.0);
        assert_eq!(requested.size, Some((MIN_RENDER_SIDE, MIN_RENDER_SIDE)));
        requested.set(1e30, 1e30);
        let (width, height) = requested.size.expect("a size was set");
        assert!(width <= MAX_RENDER_SIDE && height <= MAX_RENDER_SIDE);
        assert!(u64::from(width) * u64::from(height) <= MAX_RENDER_PIXELS);
        // An unchanged request keeps its quiet-period timestamp.
        requested.set(1e30, 1e30);
        let changed = requested.changed_at;
        requested.set(1e30, 1e30);
        assert_eq!(requested.changed_at, changed);
    }

    #[test]
    fn an_absurd_video_size_from_mpv_is_clamped_too() {
        let shared = Shared::new();
        shared.source_width.store(u32::MAX, Ordering::SeqCst);
        shared.source_height.store(u32::MAX, Ordering::SeqCst);
        let (width, height) = choose_target(&shared, None);
        assert!(width <= MAX_RENDER_SIDE && height <= MAX_RENDER_SIDE);
        assert!(u64::from(width) * u64::from(height) <= MAX_RENDER_PIXELS);
        assert_eq!(width % 2, 0);
        assert_eq!(height % 2, 0);
    }

    #[test]
    fn the_quiet_period_keeps_the_applied_size_until_the_drag_ends() {
        let shared = Shared::new();
        shared.visible.store(true, Ordering::SeqCst);
        shared.source_width.store(1920, Ordering::SeqCst);
        shared.source_height.store(1080, Ordering::SeqCst);
        // No request: the video's own size.
        assert_eq!(choose_target(&shared, None), (1920, 1080));
        // A fresh request is not applied for 150 ms; the applied size holds.
        shared
            .requested
            .lock()
            .unwrap()
            .set(800.0, 450.0);
        assert_eq!(choose_target(&shared, Some((640, 360))), (640, 360));
        // The first target ever has nothing to hold on to: the request wins
        // only after the quiet period too, so a mount does not allocate twice.
        assert_eq!(choose_target(&shared, None), (1920, 1080));
        // Once quiet, the requested size is what the next render uses.
        {
            let mut requested = shared.requested.lock().unwrap();
            requested.changed_at = Some(Instant::now() - RESIZE_QUIET - Duration::from_millis(1));
        }
        assert_eq!(choose_target(&shared, Some((640, 360))), (800, 450));
        // A quiet request wins over everything, even with no applied size.
        assert_eq!(choose_target(&shared, None), (800, 450));
        // Without a request and without a video size, the default target
        // keeps the worker rendering instead of dividing by zero.
        *shared.requested.lock().unwrap() = Requested::default();
        shared.source_width.store(0, Ordering::SeqCst);
        assert_eq!(choose_target(&shared, None), DEFAULT_TARGET);
    }
}
