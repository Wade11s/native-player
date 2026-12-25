//! The frame ring between a source's render worker and its `gpuView`
//! renderer (P0.3).
//!
//! One producer (libmpv's software render worker for a source) and one
//! consumer (the NSH render thread running `GpuRenderer::render` for the
//! view(s) showing that source). The lock is only ever held to trade
//! buffer handles — never across `mpv_render_context_render`, never across
//! `queue.write_texture` — which is the "triple buffer per video (a lock, no
//! GL, no waiting)" of upstream `renderer.py`'s `RenderedVideo`.
//!
//! The published frame keeps its pixel buffer alive as an `Arc`, so a
//! renderer that is drawing while the next frame arrives recycles nothing
//! underneath itself: the worker publishes the new frame and the previous
//! one drops when the last renderer holding it lets go.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use super::pixels::AlignedBuffer;

/// One finished software frame: `width` × `height` logical pixels in
/// `stride`-byte rows (BGRA in memory, row 0 the top row as libmpv writes it).
#[derive(Debug)]
pub struct Frame {
    /// Monotonically increasing frame number within its source, starting at 1.
    pub seq: u64,
    /// Logical width in pixels (`MPV_RENDER_PARAM_SW_SIZE`'s first value).
    pub width: u32,
    /// Logical height in pixels.
    pub height: u32,
    /// Bytes per row (a multiple of 256, `wgpu::Queue::write_texture`'s rule).
    pub stride: usize,
    /// The pixels.
    pub pixels: AlignedBuffer,
}

impl Frame {
    /// The bytes a `write_texture` of this frame covers: `stride * height`,
    /// saturating rather than wrapping (a shorter buffer is then caught by the
    /// caller's length check).
    pub fn byte_len(&self) -> usize {
        self.stride.saturating_mul(self.height as usize)
    }
}

/// The buffer pool and the newest published frame.
#[derive(Default)]
struct RingState {
    /// The newest finished frame, if any (also what a re-render redraws).
    ready: Option<Arc<Frame>>,
    /// Buffers a finished frame no longer needs, reused by the next render.
    free: Vec<AlignedBuffer>,
}

/// The producer/consumer hand-off for one source.
#[derive(Default)]
pub struct FrameRing {
    state: Mutex<RingState>,
    published: AtomicU64,
}

impl std::fmt::Debug for FrameRing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FrameRing")
            .field("published", &self.published.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl FrameRing {
    /// An empty ring.
    pub fn new() -> Self {
        Self::default()
    }

    /// A buffer of exactly `len` bytes for the worker to render into: a
    /// recycled one when a previous frame of that size exists, a fresh
    /// zeroed one otherwise.
    pub fn take_buffer(&self, len: usize) -> AlignedBuffer {
        let mut state = self.lock();
        while let Some(buffer) = state.free.pop() {
            // Sizes change with a resize (SPEC §8.5's 150 ms debounce); a
            // buffer of another size is of no use and is dropped here.
            if buffer.len() == len {
                return buffer;
            }
        }
        AlignedBuffer::new(len)
    }

    /// Publish `frame` as the newest frame, recycling the one it replaces.
    ///
    /// Returns the new sequence number, which the renderer compares against
    /// what it last uploaded.
    pub fn publish(&self, frame: Frame) -> u64 {
        let mut state = self.lock();
        if let Some(previous) = state.ready.take() {
            if let Ok(previous) = Arc::try_unwrap(previous) {
                state.free.push(previous.pixels);
            }
        }
        let seq = frame.seq;
        state.ready = Some(Arc::new(frame));
        self.published.store(seq, Ordering::Release);
        seq
    }

    /// The newest frame, shared with the caller (`None` before the first one).
    pub fn ready(&self) -> Option<Arc<Frame>> {
        self.lock().ready.clone()
    }

    /// The newest frame's sequence number, `0` before the first one.
    pub fn published_seq(&self) -> u64 {
        self.published.load(Ordering::Acquire)
    }

    /// Drop the published frame and the pool (a source closing, or a reset
    /// between benchmark runs).
    pub fn clear(&self) {
        let mut state = self.lock();
        state.ready = None;
        state.free.clear();
        self.published.store(0, Ordering::Release);
    }

    /// How many buffers the pool can reuse (test observability).
    pub fn pooled(&self) -> usize {
        self.lock().free.len()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, RingState> {
        // Poisoning must never wedge a closing cell: recover the state, which
        // is only ever a couple of buffer handles.
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::super::pixels::{frame_len, stride_for_width};
    use super::*;

    fn frame(seq: u64, width: u32, height: u32, pixel: u8) -> Frame {
        let stride = stride_for_width(width);
        let mut pixels = AlignedBuffer::new(frame_len(width, height));
        pixels.as_slice();
        // SAFETY: the buffer is `stride * height` bytes and owned here.
        unsafe { std::ptr::write_bytes(pixels.as_mut_ptr(), pixel, stride * height as usize) };
        Frame {
            seq,
            width,
            height,
            stride,
            pixels,
        }
    }

    #[test]
    fn nothing_is_ready_before_the_first_frame() {
        let ring = FrameRing::new();
        assert!(ring.ready().is_none());
        assert_eq!(ring.published_seq(), 0);
        assert_eq!(ring.pooled(), 0);
    }

    #[test]
    fn a_published_frame_is_what_the_renderer_reads() {
        let ring = FrameRing::new();
        let seq = ring.publish(frame(1, 64, 32, 0x7f));
        assert_eq!(seq, 1);
        assert_eq!(ring.published_seq(), 1);
        let ready = ring.ready().expect("a frame is ready");
        assert_eq!((ready.seq, ready.width, ready.height), (1, 64, 32));
        assert_eq!(ready.stride, 256);
        assert_eq!(ready.byte_len(), 256 * 32);
        assert_eq!(ready.pixels.as_slice()[0], 0x7f);
    }

    #[test]
    fn a_newer_frame_replaces_the_ready_one_and_recycles_its_buffer() {
        let ring = FrameRing::new();
        ring.publish(frame(1, 64, 32, 1));
        let first = ring.ready().expect("the first frame");
        // Still held by a renderer: the worker cannot recycle it yet.
        ring.publish(frame(2, 64, 32, 2));
        assert_eq!(ring.published_seq(), 2);
        assert_eq!(ring.pooled(), 0, "the first frame is still in use");
        drop(first);
        // The next publish recycles what the renderer released.
        ring.publish(frame(3, 64, 32, 3));
        assert_eq!(ring.pooled(), 1);
        assert_eq!(ring.ready().expect("the third frame").seq, 3);
        // A pooled buffer of the right size is reused, not reallocated.
        let reused = ring.take_buffer(frame_len(64, 32));
        assert_eq!(reused.len(), 8192, "a 64 px frame is 256-byte rows × 32");
        assert_eq!(ring.pooled(), 0);
    }

    #[test]
    fn a_resize_drops_buffers_of_the_old_size() {
        let ring = FrameRing::new();
        ring.publish(frame(1, 64, 32, 1));
        ring.publish(frame(2, 640, 360, 2));
        assert_eq!(ring.pooled(), 1);
        let resized = ring.take_buffer(frame_len(1280, 720));
        assert_eq!(resized.len(), stride_for_width(1280) * 720);
        assert_eq!(ring.pooled(), 0, "the stale buffer was dropped");
    }

    #[test]
    fn clearing_forgets_the_published_frame() {
        let ring = FrameRing::new();
        ring.publish(frame(1, 64, 32, 1));
        ring.clear();
        assert!(ring.ready().is_none());
        assert_eq!(ring.published_seq(), 0);
        assert_eq!(ring.pooled(), 0);
    }
}
