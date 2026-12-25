//! Pixel layout and geometry for the software render bridge (P0.3).
//!
//! Everything here is a pure function or a plain buffer, so the default
//! `cargo test` run — on a CI runner with no libmpv and no GPU — exercises
//! the rules that are easy to get wrong: `wgpu`'s 256-byte row alignment,
//! libmpv's 64-byte target alignment, the `bgra`/`bgr0` format choice, and
//! the quad math that turns a cell's box into clip-space coordinates
//! (SPEC §7.4, §8.2, §8.3, §8.6).

/// The multiple `wgpu::Queue::write_texture` requires `bytes_per_row` to be
/// (`wgpu::COPY_BYTES_PER_ROW_ALIGNMENT`).
pub const TEXTURE_ROW_ALIGNMENT: usize = 256;

/// Bytes per pixel of an `"bgra"`/`"bgr0"` software frame.
pub const BYTES_PER_PIXEL: usize = 4;

/// What `render.h` wants the software target pointer and stride aligned to
/// for the fast SIMD path (`MPV_RENDER_PARAM_SW_STRIDE`).
pub const SOFTWARE_ALIGNMENT: usize = 64;

/// `value` rounded up to the next multiple of `alignment` (`alignment != 0`).
pub fn align_up(value: usize, alignment: usize) -> usize {
    assert!(alignment > 0, "alignment must not be zero");
    value.div_ceil(alignment) * alignment
}

/// The software frame stride for `width` logical pixels: `width * 4` rounded
/// up to a multiple of 256 so `wgpu::Queue::write_texture` accepts it
/// directly, with no per-row copy (SPEC §7.4).
pub fn stride_for_width(width: u32) -> usize {
    align_up(width as usize * BYTES_PER_PIXEL, TEXTURE_ROW_ALIGNMENT)
}

/// The bytes one frame of `width` × `height` occupies: `stride * height`,
/// itself a multiple of [`SOFTWARE_ALIGNMENT`] because the stride is.
pub fn frame_len(width: u32, height: u32) -> usize {
    stride_for_width(width) * height as usize
}

/// The software render format for a libmpv build: `"bgra"` when it has zimg,
/// `"bgr0"` when it does not.
///
/// Upstream `renderer.py` rule (verified): a build without zimg (MPVKit on
/// macOS) fails to draw OSD/subtitles into `"bgra"` (`osd: Failed rendering
/// OSD`), while zimg leaves the fourth byte of `"bgra"` at 0 — which is why
/// the fragment shader forces alpha to 1.0 regardless (SPEC §8.3).
pub fn software_format(has_zimg: bool) -> &'static str {
    if has_zimg { "bgra" } else { "bgr0" }
}

/// A rectangle in float units (points, pixels, or normalized 0..1), `y`
/// measured downwards from the top of the view.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
    // (`..Default::default()` from the cell props: a zero rect draws nothing.)
}

impl Rect {
    /// A rectangle at `(x, y)` of the given size.
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// The whole of a view of `width` × `height`.
    pub fn full(width: f32, height: f32) -> Self {
        Self::new(0.0, 0.0, width, height)
    }

    /// Whether it has an area worth drawing.
    pub fn is_drawable(&self) -> bool {
        self.width > 0.0 && self.height > 0.0
    }

    /// The same rectangle in a view of `view` pixels: a normalized cell rect
    /// (0..1) scaled by the view's pixel size.
    pub fn scaled(&self, view_width: u32, view_height: u32) -> Self {
        Self::new(
            self.x * view_width as f32,
            self.y * view_height as f32,
            self.width * view_width as f32,
            self.height * view_height as f32,
        )
    }
}

/// The largest rectangle of `source` aspect (`source_width` ×
/// `source_height`) that fits inside `destination`, centered in it — the
/// "contain" fit of the baseline SW path (`letterbox` bars are the cleared
/// target showing through, SPEC §8.2).
///
/// Degenerate input (`0` or a non-finite size) returns a zero rectangle so a
/// renderer never draws NaN geometry: NSH catches panics, but a black cell is
/// the better failure.
pub fn contain(
    (source_width, source_height): (f32, f32),
    destination: Rect,
) -> Rect {
    if !(source_width.is_finite()
        && source_height.is_finite()
        && destination.width.is_finite()
        && destination.height.is_finite())
        || source_width <= 0.0
        || source_height <= 0.0
        || !destination.is_drawable()
    {
        return Rect::default();
    }
    let scale = (destination.width / source_width).min(destination.height / source_height);
    let width = source_width * scale;
    let height = source_height * scale;
    Rect::new(
        destination.x + (destination.width - width) / 2.0,
        destination.y + (destination.height - height) / 2.0,
        width,
        height,
    )
}

/// The eight floats one textured quad draw takes: `[left, top, right,
/// bottom]` in clip space (NDC, `y` up) then `[u0, v0, u1, v1]` in texture
/// space (`v` measured from the top row, as libmpv writes it).
///
/// `destination` is in view pixels with `y` down; `uv` maps the sampled part
/// of the frame (the whole frame for the baseline path; P1.5 fills in crop
/// and zoom here rather than in mpv, SPEC §8.4).
pub fn quad_uniforms(
    destination: Rect,
    view: (u32, u32),
    uv: Rect,
) -> [f32; 8] {
    let (view_width, view_height) = (view.0.max(1) as f32, view.1.max(1) as f32);
    let left = 2.0 * destination.x / view_width - 1.0;
    let right = 2.0 * (destination.x + destination.width) / view_width - 1.0;
    // Clip space has y up, the view's pixel coordinates have y down: the
    // rect's top edge is the clip-space top (+1).
    let top = 1.0 - 2.0 * destination.y / view_height;
    let bottom = 1.0 - 2.0 * (destination.y + destination.height) / view_height;
    [left, top, right, bottom, uv.x, uv.y, uv.x + uv.width, uv.y + uv.height]
}

/// A heap buffer aligned to [`SOFTWARE_ALIGNMENT`], zeroed, for libmpv to
/// render one software frame into.
///
/// `Vec<u8>` only guarantees alignment 1; `render.h` asks for 64 on both the
/// pointer and the stride for the SIMD path ("Lower alignment might trigger
/// slower code paths, and in the worst case, will copy the entire target
/// frame").
pub struct AlignedBuffer {
    pointer: std::ptr::NonNull<u8>,
    len: usize,
}

// SAFETY: the buffer is plain memory with no thread affinity; libmpv writes
// it on the render worker and wgpu's `write_texture` reads a snapshot of it
// on the render thread, never concurrently (the ring hands ownership over).
unsafe impl Send for AlignedBuffer {}
// SAFETY: only shared reads (the pixel bytes) are possible through `&self`.
unsafe impl Sync for AlignedBuffer {}

impl std::fmt::Debug for AlignedBuffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AlignedBuffer")
            .field("len", &self.len)
            .finish_non_exhaustive()
    }
}

impl AlignedBuffer {
    /// A zeroed buffer of `len` bytes (rounded up to the alignment).
    ///
    /// # Panics
    ///
    /// On allocation failure, which for one video frame is a system-wide
    /// out-of-memory condition, not a recoverable per-cell error.
    pub fn new(len: usize) -> Self {
        let len = align_up(len.max(1), SOFTWARE_ALIGNMENT);
        let layout = std::alloc::Layout::from_size_align(len, SOFTWARE_ALIGNMENT)
            .expect("a valid aligned layout");
        // SAFETY: the layout has a non-zero size and a power-of-two align.
        let pointer = unsafe { std::alloc::alloc_zeroed(layout) };
        let pointer = std::ptr::NonNull::new(pointer)
            .unwrap_or_else(|| std::alloc::handle_alloc_error(layout));
        Self { pointer, len }
    }

    /// The number of bytes.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether it holds no bytes (never: the constructor rounds up to 64).
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The first byte's address, for `MPV_RENDER_PARAM_SW_POINTER`.
    pub fn as_mut_ptr(&mut self) -> *mut u8 {
        self.pointer.as_ptr()
    }

    /// The bytes, for `wgpu::Queue::write_texture`.
    pub fn as_slice(&self) -> &[u8] {
        // SAFETY: the allocation is `len` bytes and owned by this value.
        unsafe { std::slice::from_raw_parts(self.pointer.as_ptr(), self.len) }
    }
}

impl Drop for AlignedBuffer {
    fn drop(&mut self) {
        let layout = std::alloc::Layout::from_size_align(self.len, SOFTWARE_ALIGNMENT)
            .expect("the layout it was allocated with");
        // SAFETY: allocated with this exact layout in `new`, freed once here.
        unsafe { std::alloc::dealloc(self.pointer.as_ptr(), layout) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn align_up_rounds_to_the_next_multiple() {
        assert_eq!(align_up(0, 256), 0);
        assert_eq!(align_up(1, 256), 256);
        assert_eq!(align_up(256, 256), 256);
        assert_eq!(align_up(257, 256), 512);
        assert_eq!(align_up(63, 64), 64);
    }

    #[test]
    fn an_odd_width_still_gets_a_256_byte_stride() {
        // SPEC §7.4 names this width: 1001 px needs 4004 bytes of pixels.
        let stride = stride_for_width(1001);
        assert_eq!(stride % TEXTURE_ROW_ALIGNMENT, 0);
        assert!(stride >= 1001 * BYTES_PER_PIXEL, "stride {stride}");
        assert_eq!(stride, 4096);
        for width in [1, 2, 63, 64, 65, 1919, 1920, 1921, 3840, 4096] {
            let stride = stride_for_width(width);
            assert_eq!(stride % TEXTURE_ROW_ALIGNMENT, 0, "width {width}");
            assert!(
                stride >= width as usize * BYTES_PER_PIXEL,
                "width {width} needs {} bytes per row, stride is {stride}",
                width as usize * BYTES_PER_PIXEL
            );
        }
    }

    #[test]
    fn a_frame_is_stride_times_height_and_64_byte_aligned() {
        let len = frame_len(1920, 1080);
        assert_eq!(len, 1920 * 4 * 1080, "1920 px is already 256-aligned");
        assert_eq!(len % SOFTWARE_ALIGNMENT, 0);
        let odd = frame_len(1001, 3);
        assert_eq!(odd, 4096 * 3);
        assert_eq!(odd % SOFTWARE_ALIGNMENT, 0);
    }

    #[test]
    fn the_software_format_follows_the_zimg_rule() {
        assert_eq!(software_format(true), "bgra");
        assert_eq!(software_format(false), "bgr0");
    }

    #[test]
    fn contain_letterboxes_and_centers() {
        let fitted = contain((1920.0, 1080.0), Rect::full(800.0, 800.0));
        assert_eq!(fitted.width, 800.0);
        assert_eq!(fitted.height, 450.0);
        assert_eq!(fitted.x, 0.0);
        assert_eq!(fitted.y, 175.0);

        // A portrait source in a landscape cell: bars on the sides.
        let fitted = contain((1080.0, 1920.0), Rect::full(800.0, 400.0));
        assert_eq!(fitted.height, 400.0);
        assert_eq!(fitted.width, 225.0);
        assert_eq!(fitted.x, 287.5);
        assert_eq!(fitted.y, 0.0);
    }

    #[test]
    fn contain_keeps_a_matching_aspect_and_the_cell_origin() {
        let cell = Rect::new(100.0, 50.0, 640.0, 360.0);
        let fitted = contain((1280.0, 720.0), cell);
        assert_eq!(fitted, cell);
        let half = contain((1280.0, 720.0), Rect::new(100.0, 50.0, 320.0, 360.0));
        assert_eq!(half.width, 320.0);
        assert_eq!(half.height, 180.0);
        assert_eq!(half.x, 100.0);
        assert_eq!(half.y, 140.0);
    }

    #[test]
    fn degenerate_geometry_draws_nothing_instead_of_nan() {
        assert_eq!(contain((0.0, 0.0), Rect::full(100.0, 100.0)), Rect::default());
        assert_eq!(
            contain((f32::NAN, 100.0), Rect::full(100.0, 100.0)),
            Rect::default()
        );
        assert_eq!(
            contain((100.0, 100.0), Rect::new(0.0, 0.0, 0.0, 10.0)),
            Rect::default()
        );
        assert!(!Rect::default().is_drawable());
    }

    #[test]
    fn a_full_view_quad_covers_clip_space_top_down() {
        let uniforms = quad_uniforms(
            Rect::full(1280.0, 800.0),
            (1280, 800),
            Rect::full(1.0, 1.0),
        );
        assert_eq!(uniforms, [-1.0, 1.0, 1.0, -1.0, 0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn a_cell_rect_maps_to_its_quarter_of_the_view() {
        // Top-left cell of a 2×2 grid: clip space top-left quarter.
        let uniforms = quad_uniforms(
            Rect::new(0.0, 0.0, 640.0, 400.0),
            (1280, 800),
            Rect::full(1.0, 1.0),
        );
        assert_eq!(uniforms, [-1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0]);
        // The bottom-right cell.
        let uniforms = quad_uniforms(
            Rect::new(640.0, 400.0, 640.0, 400.0),
            (1280, 800),
            Rect::full(1.0, 1.0),
        );
        assert_eq!(uniforms, [0.0, 0.0, 1.0, -1.0, 0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn normalized_cell_rects_scale_to_pixels() {
        let cell = Rect::new(0.5, 0.5, 0.5, 0.5).scaled(1280, 800);
        assert_eq!(cell, Rect::new(640.0, 400.0, 640.0, 400.0));
    }

    #[test]
    fn an_aligned_buffer_is_64_byte_aligned_and_zeroed() {
        let mut buffer = AlignedBuffer::new(300);
        assert_eq!(buffer.len(), 320, "rounded up to 64");
        assert_eq!(buffer.as_mut_ptr() as usize % SOFTWARE_ALIGNMENT, 0);
        assert!(buffer.as_slice().iter().all(|byte| *byte == 0));
        // The shared view is readable through `&self`.
        assert_eq!(buffer.as_slice().len(), 320);
        // A one-byte request still allocates a usable, aligned buffer.
        let empty = AlignedBuffer::new(0);
        assert_eq!(empty.len(), 64);
        assert!(!empty.is_empty());
    }
}
