//! Shared `RenderSurface` trait and standalone `RenderPipeline` (issue #99).
//!
//! `VideoGpuRenderer` (`render/renderer.rs`) draws frames from anything that
//! implements [`RenderSurface`] and is registered in [`super::registry::SourceRegistry`].
//! Both the legacy P0.3 [`super::source::VideoSource`] and the unified
//! [`crate::engine::RealMpvBackend`] (through [`RenderPipeline`]) implement it,
//! so live canvas playback runs on a single `PlayerEngine` session registry.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use nsh_gpu::GpuWaker;

use crate::ffi::{MpvHandle, MpvRenderContext, RenderParams, abi};

use super::pixels::{render_target_bytes, sanitize_render_size, stride_for_width};
use super::ring::{Frame, FrameRing};
use super::source::{RESIZE_QUIET, VideoSource};

const DEFAULT_TARGET: (u32, u32) = (640, 360);
const STOP_WAIT: Duration = Duration::from_secs(5);

/// Anything `VideoGpuRenderer` can sample and attach a frame waker to.
pub trait RenderSurface: Send + Sync {
    /// Register the waker of a view showing this surface.
    fn attach(&self, view_id: u64, waker: GpuWaker);
    /// Register the waker and visibility of a view showing this surface.
    fn attach_visible(&self, view_id: u64, waker: GpuWaker, visible: bool);
    /// Unregister the waker of a view leaving this surface.
    fn detach(&self, view_id: u64);
    /// Whether the surface is currently visible on screen.
    fn set_visible(&self, visible: bool);
    /// Request a software render target size in pixels (debounced by `RESIZE_QUIET`).
    fn request_size(&self, width: f32, height: f32);
    /// Request a redraw even when mpv reports no new frame.
    fn request_redraw(&self);
    /// The newest finished frame, if any.
    fn latest(&self) -> Option<Arc<Frame>>;
    /// The video's own pixel size (`(0, 0)` before the file loads).
    fn video_size(&self) -> (u32, u32);
    /// Total frames rendered and published by this surface.
    fn frames_rendered(&self) -> u64;
}

impl RenderSurface for VideoSource {
    fn attach(&self, view_id: u64, waker: GpuWaker) {
        VideoSource::attach(self, view_id, waker);
    }

    fn attach_visible(&self, view_id: u64, waker: GpuWaker, visible: bool) {
        VideoSource::attach_visible(self, view_id, waker, visible);
    }

    fn detach(&self, view_id: u64) {
        VideoSource::detach(self, view_id);
    }

    fn set_visible(&self, visible: bool) {
        VideoSource::set_visible(self, visible);
    }

    fn request_size(&self, width: f32, height: f32) {
        VideoSource::request_size(self, width, height);
    }

    fn request_redraw(&self) {
        VideoSource::request_redraw(self);
    }

    fn latest(&self) -> Option<Arc<Frame>> {
        VideoSource::latest(self)
    }

    fn video_size(&self) -> (u32, u32) {
        VideoSource::video_size(self)
    }

    fn frames_rendered(&self) -> u64 {
        VideoSource::metrics(self).frames_rendered
    }
}

#[derive(Default)]
struct Requested {
    size: Option<(u32, u32)>,
    changed_at: Option<Instant>,
}

impl Requested {
    fn set(&mut self, width: f32, height: f32) {
        let size = sanitize_render_size(width, height);
        if self.size != Some(size) {
            self.size = Some(size);
            self.changed_at = Some(Instant::now());
        }
    }
}

#[derive(Default)]
struct Signal {
    dirty: Mutex<bool>,
    wake: Condvar,
}

impl Signal {
    fn notify(&self) {
        let mut dirty = self.dirty.lock().unwrap_or_else(|e| e.into_inner());
        *dirty = true;
        self.wake.notify_one();
    }

    fn wait(&self, timeout: Duration) -> bool {
        let mut dirty = self.dirty.lock().unwrap_or_else(|e| e.into_inner());
        if !*dirty {
            let (guard, _) = self
                .wake
                .wait_timeout(dirty, timeout)
                .unwrap_or_else(|e| e.into_inner());
            dirty = guard;
        }
        let arrived = *dirty;
        *dirty = false;
        arrived
    }
}

unsafe extern "C" fn on_update(data: *mut std::ffi::c_void) {
    if data.is_null() {
        return;
    }
    // SAFETY: `data` points to an `Arc<Signal>` kept alive until after the
    // render context is freed and its update callback cleared.
    let signal = unsafe { &*(data.cast::<Signal>()) };
    signal.notify();
}

enum RecoveryCmd {
    FreeContext(std::sync::mpsc::Sender<Result<(), String>>),
    CreateSoftwareContext(std::sync::mpsc::Sender<Result<(), String>>),
}

struct Shared {
    closing: AtomicBool,
    redraw: AtomicBool,
    visible: AtomicBool,
    frames_rendered: AtomicU64,
    frames_skipped: AtomicU64,
    seq: AtomicU64,
    source_width: AtomicU32,
    source_height: AtomicU32,
    requested: Mutex<Requested>,
    wakers: Mutex<Vec<(u64, GpuWaker, bool)>>,
    signal: Arc<Signal>,
    recovery_tx: Mutex<Option<std::sync::mpsc::Sender<RecoveryCmd>>>,
}

impl Shared {
    fn new(recovery_tx: std::sync::mpsc::Sender<RecoveryCmd>) -> Self {
        Self {
            closing: AtomicBool::new(false),
            redraw: AtomicBool::new(true),
            visible: AtomicBool::new(false),
            frames_rendered: AtomicU64::new(0),
            frames_skipped: AtomicU64::new(0),
            seq: AtomicU64::new(0),
            source_width: AtomicU32::new(0),
            source_height: AtomicU32::new(0),
            requested: Mutex::new(Requested::default()),
            wakers: Mutex::new(Vec::new()),
            signal: Arc::new(Signal::default()),
            recovery_tx: Mutex::new(Some(recovery_tx)),
        }
    }
}

/// Standalone software render context + `FrameRing` owned by a `RealMpvBackend`.
///
/// The render worker is the ONLY caller of `mpv_render_*` (including creation,
/// recovery teardown/rebuild, and shutdown teardown before `mpv_terminate_destroy`).
pub struct RenderPipeline {
    shared: Arc<Shared>,
    ring: Arc<FrameRing>,
    worker: Mutex<Option<JoinHandle<()>>>,
    worker_done: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl std::fmt::Debug for RenderPipeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenderPipeline")
            .field("frames_rendered", &self.frames_rendered())
            .field("closing", &self.shared.closing.load(Ordering::SeqCst))
            .finish()
    }
}

impl RenderPipeline {
    /// Spawn the render worker and create its initial software `MpvRenderContext`.
    pub fn start(
        handle: Arc<MpvHandle>,
        id: String,
        format: &'static str,
    ) -> Result<Arc<Self>, String> {
        let (recovery_tx, recovery_rx) = std::sync::mpsc::channel::<RecoveryCmd>();
        let shared = Arc::new(Shared::new(recovery_tx));
        let ring = Arc::new(FrameRing::new());
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();

        let worker = std::thread::Builder::new()
            .name(format!("mpv-render-{id}"))
            .spawn({
                let shared = Arc::clone(&shared);
                let ring = Arc::clone(&ring);
                move || pipeline_worker(handle, shared, ring, format, recovery_rx, ready_tx, done_tx)
            })
            .map_err(|error| format!("spawn render worker: {error}"))?;

        let pipeline = Arc::new(Self {
            shared,
            ring,
            worker: Mutex::new(Some(worker)),
            worker_done: Mutex::new(Some(done_rx)),
        });

        match ready_rx.recv_timeout(STOP_WAIT) {
            Ok(Ok(())) => Ok(pipeline),
            Ok(Err(error)) => {
                pipeline.shutdown();
                Err(error)
            }
            Err(error) => {
                pipeline.shutdown();
                Err(format!("render context was not ready: {error}"))
            }
        }
    }

    /// Update the video's native pixel dimensions from the event thread.
    pub fn set_video_size(&self, width: Option<u32>, height: Option<u32>) {
        let prev_w = self.shared.source_width.load(Ordering::Relaxed);
        let prev_h = self.shared.source_height.load(Ordering::Relaxed);
        let new_w = width.unwrap_or(prev_w);
        let new_h = height.unwrap_or(prev_h);
        if let Some(w) = width {
            self.shared.source_width.store(w, Ordering::SeqCst);
        }
        if let Some(h) = height {
            self.shared.source_height.store(h, Ordering::SeqCst);
        }
        if (prev_w == 0 || prev_h == 0) && new_w > 0 && new_h > 0 {
            self.request_redraw();
        }
    }

    /// Ask the render worker to free its current `MpvRenderContext` on the render thread.
    pub fn free_render_context(&self) -> Result<(), String> {
        let tx = self
            .shared
            .recovery_tx
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| "render worker already shut down".to_owned())?;
        let (ack_tx, ack_rx) = std::sync::mpsc::channel();
        tx.send(RecoveryCmd::FreeContext(ack_tx))
            .map_err(|_| "render worker channel closed".to_owned())?;
        self.shared.signal.notify();
        ack_rx
            .recv_timeout(STOP_WAIT)
            .map_err(|error| format!("free render context timed out: {error}"))?
    }

    /// Ask the render worker to create a fresh software `MpvRenderContext` on the render thread.
    pub fn create_software_render_context(&self) -> Result<(), String> {
        let tx = self
            .shared
            .recovery_tx
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| "render worker already shut down".to_owned())?;
        let (ack_tx, ack_rx) = std::sync::mpsc::channel();
        tx.send(RecoveryCmd::CreateSoftwareContext(ack_tx))
            .map_err(|_| "render worker channel closed".to_owned())?;
        self.shared.signal.notify();
        ack_rx
            .recv_timeout(STOP_WAIT)
            .map_err(|error| format!("create software render context timed out: {error}"))?
    }

    /// Stop the render worker cleanly (bounded by `STOP_WAIT`) so its
    /// `MpvRenderContext` is freed before `mpv_terminate_destroy`.
    pub fn shutdown(&self) {
        self.shared.closing.store(true, Ordering::SeqCst);
        self.shared
            .recovery_tx
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        self.shared.signal.notify();

        let worker = self.worker.lock().ok().and_then(|mut w| w.take());
        let worker_done = self.worker_done.lock().ok().and_then(|mut d| d.take());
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
        } else if worker.is_some() {
            eprintln!("nativeplayer: the render pipeline worker did not stop within 5 s; leaving it");
        }
        self.ring.clear();
        self.shared
            .wakers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}

impl RenderSurface for RenderPipeline {
    fn attach(&self, view_id: u64, waker: GpuWaker) {
        self.attach_visible(view_id, waker, true);
    }

    fn attach_visible(&self, view_id: u64, waker: GpuWaker, visible: bool) {
        let mut wakers = self.shared.wakers.lock().unwrap_or_else(|e| e.into_inner());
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

    fn detach(&self, view_id: u64) {
        let mut wakers = self.shared.wakers.lock().unwrap_or_else(|e| e.into_inner());
        wakers.retain(|(id, _, _)| *id != view_id);
        let any_visible = wakers.iter().any(|(_, _, v)| *v);
        drop(wakers);
        self.set_visible(any_visible);
    }

    fn set_visible(&self, visible: bool) {
        if self.shared.visible.swap(visible, Ordering::SeqCst) != visible {
            self.request_redraw();
        }
    }

    fn request_size(&self, width: f32, height: f32) {
        let mut requested = self.shared.requested.lock().unwrap_or_else(|e| e.into_inner());
        requested.set(width, height);
    }

    fn request_redraw(&self) {
        self.shared.redraw.store(true, Ordering::SeqCst);
        self.shared.signal.notify();
    }

    fn latest(&self) -> Option<Arc<Frame>> {
        self.ring.ready()
    }

    fn video_size(&self) -> (u32, u32) {
        (
            self.shared.source_width.load(Ordering::Relaxed),
            self.shared.source_height.load(Ordering::Relaxed),
        )
    }

    fn frames_rendered(&self) -> u64 {
        self.shared.frames_rendered.load(Ordering::Relaxed)
    }
}

impl Drop for RenderPipeline {
    fn drop(&mut self) {
        self.shared.closing.store(true, Ordering::SeqCst);
        self.shared.signal.notify();
    }
}

struct OwnedContext {
    context: MpvRenderContext<'static>,
    callback: *const Signal,
}

impl OwnedContext {
    fn create_sw(handle: &MpvHandle, signal: &Arc<Signal>) -> Result<Self, String> {
        let mut params = RenderParams::new();
        params.push_api_type(abi::RENDER_API_TYPE_SW);
        let raw_ctx = MpvRenderContext::create(handle, &mut params)
            .map_err(|error| format!("mpv_render_context_create(sw): {error}"))?;
        // SAFETY: `OwnedContext` is always freed on this worker via
        // `free_owned_context` before `handle` is terminated (`RenderPipeline::shutdown`).
        let mut context: MpvRenderContext<'static> = unsafe { std::mem::transmute(raw_ctx) };
        let callback = Arc::into_raw(Arc::clone(signal));
        unsafe {
            context.set_update_callback(
                Some(on_update),
                callback.cast_mut().cast::<std::ffi::c_void>(),
            );
        }
        Ok(Self { context, callback })
    }
}

fn free_owned_context(mut owned: Option<OwnedContext>) {
    if let Some(OwnedContext { mut context, callback }) = owned.take() {
        // SAFETY: clear callback first, drop `context` on the render thread,
        // then release the leaked `Arc<Signal>` exactly once.
        unsafe {
            context.set_update_callback(None, std::ptr::null_mut());
        }
        drop(context);
        if !callback.is_null() {
            unsafe { drop(Arc::from_raw(callback)) };
        }
    }
}

fn pipeline_worker(
    handle: Arc<MpvHandle>,
    shared: Arc<Shared>,
    ring: Arc<FrameRing>,
    format: &'static str,
    recovery_rx: std::sync::mpsc::Receiver<RecoveryCmd>,
    ready: std::sync::mpsc::Sender<Result<(), String>>,
    done: std::sync::mpsc::Sender<()>,
) {
    let mut ctx: Option<OwnedContext> = match OwnedContext::create_sw(&handle, &shared.signal) {
        Ok(owned) => Some(owned),
        Err(error) => {
            let _ = ready.send(Err(error));
            let _ = done.send(());
            return;
        }
    };
    let _ = ready.send(Ok(()));

    let mut applied: Option<(u32, u32)> = None;
    while !shared.closing.load(Ordering::SeqCst) {
        shared.signal.wait(Duration::from_millis(200));
        if shared.closing.load(Ordering::SeqCst) {
            break;
        }

        while let Ok(cmd) = recovery_rx.try_recv() {
            match cmd {
                RecoveryCmd::FreeContext(ack) => {
                    free_owned_context(ctx.take());
                    let _ = ack.send(Ok(()));
                }
                RecoveryCmd::CreateSoftwareContext(ack) => {
                    free_owned_context(ctx.take());
                    let outcome = OwnedContext::create_sw(&handle, &shared.signal).map(|owned| {
                        ctx = Some(owned);
                        shared.redraw.store(true, Ordering::SeqCst);
                    });
                    let _ = ack.send(outcome);
                }
            }
        }

        let Some(owned) = ctx.as_mut() else {
            continue;
        };
        let flags = owned.context.update();
        let redraw = shared.redraw.swap(false, Ordering::SeqCst);
        let size = choose_target(&shared, applied);
        let size_changed = applied != Some(size);
        if flags & abi::RENDER_UPDATE_FRAME == 0 && !redraw && !size_changed {
            continue;
        }
        applied = Some(size);
        let (width, height) = size;

        if !shared.visible.load(Ordering::SeqCst) || shared.source_width.load(Ordering::SeqCst) == 0 {
            let mut skip = RenderParams::new();
            skip.push_skip_rendering(true);
            skip.push_block_for_target_time(false);
            if owned.context.render(&mut skip).is_ok() {
                shared.frames_skipped.fetch_add(1, Ordering::Relaxed);
            }
            continue;
        }

        let Some(needed) = render_target_bytes(width, height) else {
            continue;
        };
        let stride = stride_for_width(width);
        let mut buffer = ring.take_buffer(needed);
        if buffer.len() < needed {
            continue;
        }
        let mut draw = RenderParams::new();
        draw.push_sw_size(width as std::ffi::c_int, height as std::ffi::c_int);
        draw.push_sw_format(format);
        draw.push_sw_stride(stride);
        unsafe { draw.push_sw_pointer(buffer.as_mut_ptr()) };
        draw.push_block_for_target_time(false);
        if owned.context.render(&mut draw).is_ok() {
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
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            for (_, waker, _) in wakers {
                waker.wake();
            }
        }
    }

    free_owned_context(ctx.take());
    let _ = done.send(());
}

fn choose_target(shared: &Shared, applied: Option<(u32, u32)>) -> (u32, u32) {
    let requested = {
        let req = shared.requested.lock().unwrap_or_else(|e| e.into_inner());
        match (req.size, req.changed_at) {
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
        sanitize_render_size(width as f32, height as f32)
    } else {
        DEFAULT_TARGET
    }
}
