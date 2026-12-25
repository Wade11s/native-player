//! The render API: parameter chains and an RAII render context.
//!
//! Only what the software path needs is exposed (`MPV_RENDER_API_TYPE_SW`,
//! SPEC §7.4); the OpenGL/D3D11 backends are not part of v1. The update
//! callback contract lives with the renderer that registers it: the callback
//! itself may only signal a wakeup, never call mpv (SPEC §7.4).
//!
//! Note for future readers: `mpv_render_context_set_flip` is mentioned in
//! some older documentation, but no such symbol exists in `render.h` as of
//! libmpv 0.42 — vertical flipping is the `MPV_RENDER_PARAM_FLIP_Y` render
//! parameter. The symbol table therefore does not require it.

use std::ffi::{CString, c_int, c_void};
use std::marker::PhantomData;
use std::ptr::NonNull;
use std::sync::Arc;

use super::abi::{self, MpvRenderContextOpaque, MpvRenderParam, MpvRenderParamType};
use super::error::MpvError;
use super::handle::MpvHandle;
use super::library::LibmpvInner;

/// Storage for one render parameter's value.
///
/// Every variant owns a heap allocation so the pointer stored in
/// [`MpvRenderParam::data`] stays valid while the chain grows. The boxes are
/// never read from Rust — libmpv reads the pointee through the parameter's
/// data pointer — so the fields are deliberately unread.
#[allow(dead_code)]
enum ParamData {
    Int(Box<c_int>),
    Size(Box<usize>),
    Pair(Box<[c_int; 2]>),
    Text(Box<CString>),
}

/// A NUL-terminated `mpv_render_param` array under construction.
///
/// The chain owns every value it points at, so `mpv_render_context_render`
/// may be called with [`RenderParams::as_ptr`] as often as needed while the
/// chain lives.
#[derive(Default)]
pub struct RenderParams {
    entries: Vec<MpvRenderParam>,
    owned: Vec<ParamData>,
}

impl std::fmt::Debug for RenderParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list()
            .entries(self.entries.iter().map(|param| param.type_))
            .finish()
    }
}

impl RenderParams {
    /// An empty chain (only the terminator until something is pushed).
    pub fn new() -> Self {
        Self::default()
    }

    /// Select the render backend, e.g. [`abi::RENDER_API_TYPE_SW`].
    pub fn push_api_type(&mut self, api_type: &str) -> &mut Self {
        let text = self.own_text(api_type);
        self.push_entry(abi::render_param::API_TYPE, text)
    }

    /// The software target size `[width, height]` in pixels
    /// (`MPV_RENDER_PARAM_SW_SIZE`, `int[2]`).
    pub fn push_sw_size(&mut self, width: c_int, height: c_int) -> &mut Self {
        let pair = Box::new([width, height]);
        let data = pair.as_ptr().cast_mut().cast::<c_void>();
        self.owned.push(ParamData::Pair(pair));
        self.push_entry(abi::render_param::SW_SIZE, data)
    }

    /// The software target pixel format string (`"bgra"`/`"bgr0"`, see
    /// SPEC §7.4).
    pub fn push_sw_format(&mut self, format: &str) -> &mut Self {
        let text = self.own_text(format);
        self.push_entry(abi::render_param::SW_FORMAT, text)
    }

    /// The software target stride in bytes (`MPV_RENDER_PARAM_SW_STRIDE`,
    /// `size_t`). Must be a multiple of the pixel size and of 4 at least;
    /// the 256-byte `wgpu` row alignment is handled by the renderer.
    pub fn push_sw_stride(&mut self, stride: usize) -> &mut Self {
        let stride = Box::new(stride);
        let data = (&*stride as *const usize).cast_mut().cast::<c_void>();
        self.owned.push(ParamData::Size(stride));
        self.push_entry(abi::render_param::SW_STRIDE, data)
    }

    /// The software target pixel pointer (`MPV_RENDER_PARAM_SW_POINTER`).
    ///
    /// # Safety
    ///
    /// The buffer must stay alive and writable for `stride * height` bytes
    /// until libmpv finished rendering into it, and 64-byte aligned for the
    /// fast path (SPEC §7.4).
    pub unsafe fn push_sw_pointer(&mut self, pixels: *mut u8) -> &mut Self {
        self.push_entry(abi::render_param::SW_POINTER, pixels.cast::<c_void>())
    }

    /// `MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME` (`int`): keep it `false` so
    /// the render worker never sleeps on the audio clock (SPEC §7.4).
    pub fn push_block_for_target_time(&mut self, block: bool) -> &mut Self {
        let value = Box::new(c_int::from(block));
        let data = (&*value as *const c_int).cast_mut().cast::<c_void>();
        self.owned.push(ParamData::Int(value));
        self.push_entry(abi::render_param::BLOCK_FOR_TARGET_TIME, data)
    }

    /// `MPV_RENDER_PARAM_SKIP_RENDERING` (`int`): advance mpv's queue
    /// without drawing — the hidden-cell drain path (SPEC §7.4).
    pub fn push_skip_rendering(&mut self, skip: bool) -> &mut Self {
        let value = Box::new(c_int::from(skip));
        let data = (&*value as *const c_int).cast_mut().cast::<c_void>();
        self.owned.push(ParamData::Int(value));
        self.push_entry(abi::render_param::SKIP_RENDERING, data)
    }

    /// A `FLIP_Y` flag (`int`). Unsupported by the software renderer; kept
    /// for parity with `render.h`.
    pub fn push_flip_y(&mut self, flip: bool) -> &mut Self {
        let value = Box::new(c_int::from(flip));
        let data = (&*value as *const c_int).cast_mut().cast::<c_void>();
        self.owned.push(ParamData::Int(value));
        self.push_entry(abi::render_param::FLIP_Y, data)
    }

    /// Any other parameter with a caller-owned data pointer.
    ///
    /// # Safety
    ///
    /// `data` must point at a value of the type `type_` documents, and stay
    /// valid while the chain is used.
    pub unsafe fn push_raw(&mut self, type_: MpvRenderParamType, data: *mut c_void) -> &mut Self {
        self.push_entry(type_, data)
    }

    /// The number of entries, excluding the terminator.
    pub fn len(&self) -> usize {
        self.entries
            .iter()
            .filter(|param| param.type_ != abi::render_param::INVALID)
            .count()
    }

    /// Whether no parameter has been pushed yet.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The NUL-terminated array to pass to libmpv.
    ///
    /// The returned pointer is valid until the next `push_*` call on this
    /// chain.
    pub fn as_ptr(&mut self) -> *mut MpvRenderParam {
        if self
            .entries
            .last()
            .is_none_or(|param| param.type_ != abi::render_param::INVALID)
        {
            self.entries.push(MpvRenderParam::terminator());
        }
        self.entries.as_mut_ptr()
    }

    fn own_text(&mut self, text: &str) -> *mut c_void {
        // Interior NUL bytes cannot come from valid render parameters; strip
        // them rather than risk a panic deep in the render path.
        let sanitized: String = text
            .chars()
            .filter(|character| *character != '\0')
            .collect();
        let text = Box::new(CString::new(sanitized).unwrap_or_default());
        let data = text.as_ptr().cast_mut().cast::<c_void>();
        self.owned.push(ParamData::Text(text));
        data
    }

    fn push_entry(&mut self, type_: MpvRenderParamType, data: *mut c_void) -> &mut Self {
        if self
            .entries
            .last()
            .is_some_and(|param| param.type_ == abi::render_param::INVALID)
        {
            self.entries.pop();
        }
        self.entries.push(MpvRenderParam { type_, data });
        self
    }
}

/// An owned `mpv_render_context *`.
///
/// The lifetime `'h` ties the context to its [`MpvHandle`]: the handle cannot
/// be terminated while the context exists, which enforces libmpv's
/// requirement that `mpv_render_context_free` happens **before** the core is
/// destroyed (SPEC §7.3). All calls must come from the one render thread that
/// created the context.
pub struct MpvRenderContext<'h> {
    api: Arc<LibmpvInner>,
    raw: NonNull<MpvRenderContextOpaque>,
    _handle: PhantomData<&'h MpvHandle>,
}

// SAFETY: the render context may be moved to the render worker thread that
// owns it; libmpv documents the render API as usable from that one thread
// (and, with a `0` timeout, from the event thread for `wait_event` only).
// Nothing here exposes shared mutable state.
unsafe impl Send for MpvRenderContext<'_> {}
unsafe impl Sync for MpvRenderContext<'_> {}

impl std::fmt::Debug for MpvRenderContext<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MpvRenderContext")
            .field("raw", &self.raw)
            .finish()
    }
}

impl<'h> MpvRenderContext<'h> {
    /// `mpv_render_context_create` with the given parameters.
    ///
    /// For the software path pass `MPV_RENDER_PARAM_API_TYPE = "sw"`; the
    /// size/format/stride/pointer parameters go to [`Self::render`].
    pub fn create(handle: &'h MpvHandle, params: &mut RenderParams) -> Result<Self, MpvError> {
        let api = handle.arc();
        let mut raw: *mut MpvRenderContextOpaque = std::ptr::null_mut();
        // SAFETY: the handle is alive (borrowed for `'h`), the parameter
        // chain is NUL terminated, and `raw` is a valid out-parameter.
        let code =
            unsafe { (api.symbols.render_context_create)(&mut raw, handle.raw(), params.as_ptr()) };
        if code < 0 {
            return Err(api.error(code));
        }
        match NonNull::new(raw) {
            Some(raw) => Ok(MpvRenderContext {
                api,
                raw,
                _handle: PhantomData,
            }),
            None => Err(api.error(abi::error::GENERIC)),
        }
    }

    /// `mpv_render_context_set_update_callback`.
    ///
    /// # Safety
    ///
    /// The callback runs on mpv's render thread; it may only set an atomic
    /// flag and wake the render worker (SPEC §7.4). `data` must stay valid
    /// until the callback is replaced or the context is freed.
    pub unsafe fn set_update_callback(
        &self,
        callback: Option<unsafe extern "C" fn(*mut c_void)>,
        data: *mut c_void,
    ) {
        unsafe {
            (self.api.symbols.render_context_set_update_callback)(self.raw_ptr(), callback, data)
        };
    }

    /// `mpv_render_context_update`: a bitset of [`abi::RENDER_UPDATE_FRAME`]
    /// and future flags. Call it after an update callback fired, on the
    /// render thread.
    pub fn update(&self) -> u64 {
        // SAFETY: the context is alive and we are on its render thread.
        unsafe { (self.api.symbols.render_context_update)(self.raw_ptr()) }
    }

    /// `mpv_render_context_render` with the given parameters.
    pub fn render(&self, params: &mut RenderParams) -> Result<(), MpvError> {
        // SAFETY: as `update`; the chain is NUL terminated.
        let code =
            unsafe { (self.api.symbols.render_context_render)(self.raw_ptr(), params.as_ptr()) };
        if code < 0 {
            return Err(self.api.error(code));
        }
        Ok(())
    }

    /// `mpv_render_context_report_swap`: tell mpv a frame reached the screen.
    /// Optional for the software path; harmless to call after a swap.
    pub fn report_swap(&self) {
        // SAFETY: the context is alive.
        unsafe { (self.api.symbols.render_context_report_swap)(self.raw_ptr()) };
    }

    /// The raw context pointer, for the render bridge.
    ///
    /// # Safety
    ///
    /// Valid only while this guard is alive and on its render thread.
    pub unsafe fn raw(&self) -> *mut MpvRenderContextOpaque {
        self.raw.as_ptr()
    }

    fn raw_ptr(&self) -> *mut MpvRenderContextOpaque {
        self.raw.as_ptr()
    }
}

impl Drop for MpvRenderContext<'_> {
    fn drop(&mut self) {
        // SAFETY: freed exactly once, before the borrowed handle can be
        // terminated (enforced by `'h`), while the dylib is still mapped.
        unsafe { (self.api.symbols.render_context_free)(self.raw_ptr()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_parameter_chain_is_nul_terminated() {
        let mut params = RenderParams::new();
        assert!(params.is_empty());
        params.push_api_type(abi::RENDER_API_TYPE_SW);
        params.push_sw_size(1001, 700);
        params.push_sw_format("bgr0");
        params.push_sw_stride(4096);
        params.push_block_for_target_time(false);
        params.push_skip_rendering(true);
        assert_eq!(params.len(), 6);
        assert!(!params.is_empty());

        let pointer = params.as_ptr();
        // SAFETY: the chain is alive and terminated; read the entries back.
        let entries = unsafe { std::slice::from_raw_parts(pointer, params.len() + 1) };
        assert_eq!(entries[0].type_, abi::render_param::API_TYPE);
        assert_eq!(entries[1].type_, abi::render_param::SW_SIZE);
        assert_eq!(entries[2].type_, abi::render_param::SW_FORMAT);
        assert_eq!(entries[3].type_, abi::render_param::SW_STRIDE);
        assert_eq!(entries[4].type_, abi::render_param::BLOCK_FOR_TARGET_TIME);
        assert_eq!(entries[5].type_, abi::render_param::SKIP_RENDERING);
        assert_eq!(entries[6].type_, abi::render_param::INVALID);
        assert!(entries[6].data.is_null(), "the terminator carries no data");

        // The values the pointers refer to are what we pushed.
        // SAFETY: each entry points at the documented pointee type.
        unsafe {
            let api_type = std::ffi::CStr::from_ptr(entries[0].data.cast());
            assert_eq!(api_type.to_str().unwrap(), "sw");
            let size = std::slice::from_raw_parts(entries[1].data.cast::<c_int>(), 2);
            assert_eq!(size, [1001, 700]);
            let format = std::ffi::CStr::from_ptr(entries[2].data.cast());
            assert_eq!(format.to_str().unwrap(), "bgr0");
            assert_eq!(*entries[3].data.cast::<usize>(), 4096);
            assert_eq!(*entries[4].data.cast::<c_int>(), 0);
            assert_eq!(*entries[5].data.cast::<c_int>(), 1);
        }
    }

    #[test]
    fn pushing_after_a_terminator_keeps_the_chain_valid() {
        let mut params = RenderParams::new();
        params.push_api_type(abi::RENDER_API_TYPE_SW);
        let first = params.as_ptr();
        // SAFETY: one entry plus the terminator.
        let length = unsafe { std::slice::from_raw_parts(first, 2) }.len();
        assert_eq!(length, 2);

        params.push_flip_y(true);
        assert_eq!(params.len(), 2, "the terminator was replaced, not appended");
        let pointer = params.as_ptr();
        // SAFETY: two entries plus the terminator.
        let entries = unsafe { std::slice::from_raw_parts(pointer, 3) };
        assert_eq!(entries[1].type_, abi::render_param::FLIP_Y);
        assert_eq!(entries[2].type_, abi::render_param::INVALID);
    }

    #[test]
    fn render_text_parameters_are_nul_free() {
        let mut params = RenderParams::new();
        params.push_sw_format("bgr0");
        let pointer = params.as_ptr();
        // SAFETY: one entry plus the terminator; the text is NUL terminated.
        let entries = unsafe { std::slice::from_raw_parts(pointer, 2) };
        let text = unsafe { std::ffi::CStr::from_ptr(entries[0].data.cast()) };
        assert_eq!(text.to_str().unwrap(), "bgr0");
    }
}
