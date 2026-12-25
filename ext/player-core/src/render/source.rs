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

use super::pixels::{frame_len, software_format, stride_for_width};
use super::ring::{Frame, FrameRing};

/// How long a divider drag may keep changing the render size before the
/// software buffer is reallocated (upstream's 150 ms quiet period, SPEC §8.5).
/// The view keeps drawing the last frame stretched meanwhile.
pub const RESIZE_QUIET: Duration = Duration::from_millis(150);

/// The render target size used until the view reports a size and the video
/// reports its own.
const DEFAULT_TARGET: (u32, u32) = (640, 360);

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
    source_width: AtomicU32,
    source_height: AtomicU32,
    paused: AtomicBool,
    loaded: AtomicBool,
    eof: AtomicBool,
    failed: Mutex<Option<String>>,
    requested: Mutex<Requested>,
    /// `(view id, waker)` for every `gpuView` currently showing this source.
    wakers: Mutex<Vec<(u64, GpuWaker)>>,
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
    fn set(&mut self, width: u32, height: u32) {
        let size = (width.max(2), height.max(2));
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
    pub fn open(
        library: &LoadedLibmpv,
        has_zimg: bool,
        id: String,
        path: String,
        silent: bool,
    ) -> Result<Self, String> {
        if !std::path::Path::new(&path).is_file() {
            return Err(format!("no such file: {path}"));
        }
        let options = playback_options(silent, has_zimg);
        let handle = library
            .create_initialized_handle(options)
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
        let worker = {
            let handle = Arc::clone(&handle);
            let shared = Arc::clone(&shared);
            let ring = Arc::clone(&ring);
            std::thread::Builder::new()
                .name(format!("mpv-render-{id}"))
                .spawn(move || render_worker(handle, shared, ring, format, ready_tx, done_tx))
                .map_err(|error| format!("spawn render worker: {error}"))?
        };
        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                shared.closing.store(true, Ordering::SeqCst);
                shared.signal.notify();
                let _ = worker.join();
                return Err(error);
            }
            Err(error) => {
                shared.closing.store(true, Ordering::SeqCst);
                shared.signal.notify();
                let _ = worker.join();
                return Err(format!("render context was not ready: {error}"));
            }
        }

        let events = {
            let handle = Arc::clone(&handle);
            let shared = Arc::clone(&shared);
            std::thread::Builder::new()
                .name(format!("mpv-events-{id}"))
                .spawn(move || event_worker(handle, shared))
                .map_err(|error| format!("spawn event thread: {error}"))?
        };

        // The path is one argument of an argument array, never a shell
        // string: a name starting with `-` cannot become an option
        // (SPEC §7.2).
        if let Err(error) = handle.command_async(0, &["loadfile", &path, "replace"]) {
            shared.closing.store(true, Ordering::SeqCst);
            shared.signal.notify();
            handle.wakeup();
            let _ = worker.join();
            let _ = events.join();
            return Err(format!("loadfile: {error}"));
        }

        Ok(Self {
            id,
            path,
            handle: Mutex::new(Some(handle)),
            shared,
            ring,
            worker: Mutex::new(Some(worker)),
            events: Mutex::new(Some(events)),
            worker_done: Mutex::new(Some(done_rx)),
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
        let mut wakers = self.wakers();
        if let Some(slot) = wakers.iter_mut().find(|(id, _)| *id == view_id) {
            slot.1 = waker;
        } else {
            wakers.push((view_id, waker));
        }
    }

    /// Unregister the waker of a view that is going away.
    pub fn detach(&self, view_id: u64) {
        self.wakers().retain(|(id, _)| *id != view_id);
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
    /// (applied after [`RESIZE_QUIET`] of quiet).
    pub fn request_size(&self, width: u32, height: u32) {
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

    /// Stop both threads, free the render context (on the render worker, as
    /// libmpv requires) and terminate the core on a background thread with a
    /// bounded wait (SPEC §7.3 close order).
    pub fn shutdown(&self) {
        self.shared.closing.store(true, Ordering::SeqCst);
        self.shared.signal.notify();
        let handle = self.handle();
        if let Some(handle) = &handle {
            handle.wakeup();
        }
        // The render worker frees the context, which can block in a GPU driver
        // call: wait for its word with a bound, and leave it rather than hold
        // the app up for good (upstream `STOP_WAIT_MS`, SPEC §7.3.5).
        let done = self
            .worker_done
            .lock()
            .ok()
            .and_then(|mut done| done.take());
        let finished = done.is_some_and(|done| done.recv_timeout(Duration::from_secs(5)).is_ok());
        let worker = self.worker.lock().ok().and_then(|mut worker| worker.take());
        if finished {
            if let Some(worker) = worker {
                let _ = worker.join();
            }
        } else {
            eprintln!("nativeplayer: the render worker did not stop within 5 s; leaving it");
            // Its `Arc<MpvHandle>` keeps the core alive, so the `try_unwrap`
            // below fails and nothing is destroyed under it.
            drop(worker);
        }
        let events = self.events.lock().ok().and_then(|mut events| events.take());
        if let Some(events) = events {
            let _ = events.join();
        }
        self.ring.clear();
        self.wakers().clear();
        // Every thread is joined and the render context freed, so this is the
        // last `Arc<MpvHandle>`: `try_unwrap` gives back the handle whose
        // `terminate_destroy` consumes it. If a stray clone outlived its
        // thread (a bug), dropping the `Arc` still calls `mpv_destroy`, so the
        // core never leaks either way.
        drop(handle);
        let handle = self
            .handle
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        if let Some(handle) = handle {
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

    fn wakers(&self) -> std::sync::MutexGuard<'_, Vec<(u64, GpuWaker)>> {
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
        if let Some(handle) = self.handle.lock().ok().and_then(|handle| handle.clone()) {
            handle.wakeup();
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
        Ok(thread) => match done_rx.recv_timeout(Duration::from_secs(5)) {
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
    let context = match MpvRenderContext::create(&handle, &mut params) {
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
        if flags & abi::RENDER_UPDATE_FRAME == 0 && !redraw {
            continue;
        }

        let size = choose_target(&shared, applied);
        if applied != Some(size) {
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

        let stride = stride_for_width(width);
        let mut buffer = ring.take_buffer(frame_len(width, height));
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
                for (_, waker) in wakers {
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
    let width = shared.source_width.load(Ordering::SeqCst);
    let height = shared.source_height.load(Ordering::SeqCst);
    if width > 0 && height > 0 {
        (width, height)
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

/// The single `mpv_wait_event` caller for this source (SPEC §7.3.3): it turns
/// the observed properties into the metrics the UI and the benchmark read.
fn event_worker(handle: Arc<MpvHandle>, shared: Arc<Shared>) {
    const TIME_POS: u64 = 1;
    const PAUSE: u64 = 2;
    const WIDTH: u64 = 3;
    const HEIGHT: u64 = 4;
    // Failures here are not fatal: the metrics stay at 0 rather than the
    // source refusing to open, and libmpv reported the reason.
    let _ = handle.observe_property(TIME_POS, "time-pos", abi::format::DOUBLE);
    let _ = handle.observe_property(PAUSE, "pause", abi::format::FLAG);
    let _ = handle.observe_property(WIDTH, "width", abi::format::INT64);
    let _ = handle.observe_property(HEIGHT, "height", abi::format::INT64);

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
            abi::format::FLAG if property.name == "pause" => {
                let paused = *(property.data.cast::<std::ffi::c_int>()) != 0;
                shared.paused.store(paused, Ordering::SeqCst);
            }
            abi::format::INT64 if property.name == "width" => {
                let width = *(property.data.cast::<i64>());
                if width > 0 {
                    shared
                        .source_width
                        .store(u32::try_from(width).unwrap_or(0), Ordering::SeqCst);
                }
            }
            abi::format::INT64 if property.name == "height" => {
                let height = *(property.data.cast::<i64>());
                if height > 0 {
                    shared
                        .source_height
                        .store(u32::try_from(height).unwrap_or(0), Ordering::SeqCst);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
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
    fn a_null_update_callback_data_is_ignored() {
        // SAFETY: the callback must tolerate a missing payload rather than
        // dereference NULL from an mpv thread.
        unsafe { on_update(std::ptr::null_mut()) };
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
            .set(800, 450);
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
