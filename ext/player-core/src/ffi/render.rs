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
/// A single owned render parameter entry. Raw pointers passed to libmpv are
/// materialized inside [`RenderParams::as_ptr`] so moving or growing `items`
/// never invalidates a previously derived pointer (no Stacked Borrows UB).
enum ParamEntry {
    Int(MpvRenderParamType, c_int),
    Size(MpvRenderParamType, usize),
    Pair(MpvRenderParamType, [c_int; 2]),
    Text(MpvRenderParamType, CString),
    Raw(MpvRenderParamType, *mut c_void),
}

impl ParamEntry {
    fn param_type(&self) -> MpvRenderParamType {
        match self {
            ParamEntry::Int(t, _)
            | ParamEntry::Size(t, _)
            | ParamEntry::Pair(t, _)
            | ParamEntry::Text(t, _)
            | ParamEntry::Raw(t, _) => *t,
        }
    }
}

/// A NUL-terminated `mpv_render_param` array under construction.
///
/// The chain owns every value it points at, so `mpv_render_context_render`
/// may be called with [`RenderParams::as_ptr`] as often as needed while the
/// chain lives.
#[derive(Default)]
pub struct RenderParams {
    items: Vec<ParamEntry>,
    built: Vec<MpvRenderParam>,
}

impl std::fmt::Debug for RenderParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list()
            .entries(self.items.iter().map(ParamEntry::param_type))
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
        self.items
            .push(ParamEntry::Text(abi::render_param::API_TYPE, sanitize_c_string(api_type)));
        self
    }

    /// The software target size `[width, height]` in pixels
    /// (`MPV_RENDER_PARAM_SW_SIZE`, `int[2]`).
    pub fn push_sw_size(&mut self, width: c_int, height: c_int) -> &mut Self {
        self.items
            .push(ParamEntry::Pair(abi::render_param::SW_SIZE, [width, height]));
        self
    }

    /// The software target pixel format string (`"bgra"`/`"bgr0"`, see
    /// SPEC §7.4).
    pub fn push_sw_format(&mut self, format: &str) -> &mut Self {
        self.items
            .push(ParamEntry::Text(abi::render_param::SW_FORMAT, sanitize_c_string(format)));
        self
    }

    /// The software target stride in bytes (`MPV_RENDER_PARAM_SW_STRIDE`,
    /// `size_t`). Must be a multiple of the pixel size and of 4 at least;
    /// the 256-byte `wgpu` row alignment is handled by the renderer.
    pub fn push_sw_stride(&mut self, stride: usize) -> &mut Self {
        self.items
            .push(ParamEntry::Size(abi::render_param::SW_STRIDE, stride));
        self
    }

    /// The software target pixel pointer (`MPV_RENDER_PARAM_SW_POINTER`).
    ///
    /// # Safety
    ///
    /// The buffer must stay alive and writable for `stride * height` bytes
    /// until libmpv finished rendering into it, and 64-byte aligned for the
    /// fast path (SPEC §7.4).
    pub unsafe fn push_sw_pointer(&mut self, pixels: *mut u8) -> &mut Self {
        self.items
            .push(ParamEntry::Raw(abi::render_param::SW_POINTER, pixels.cast::<c_void>()));
        self
    }

    /// `MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME` (`int`): keep it `false` so
    /// the render worker never sleeps on the audio clock (SPEC §7.4).
    pub fn push_block_for_target_time(&mut self, block: bool) -> &mut Self {
        self.items.push(ParamEntry::Int(
            abi::render_param::BLOCK_FOR_TARGET_TIME,
            c_int::from(block),
        ));
        self
    }

    /// `MPV_RENDER_PARAM_SKIP_RENDERING` (`int`): advance mpv's queue
    /// without drawing — the hidden-cell drain path (SPEC §7.4).
    pub fn push_skip_rendering(&mut self, skip: bool) -> &mut Self {
        self.items.push(ParamEntry::Int(
            abi::render_param::SKIP_RENDERING,
            c_int::from(skip),
        ));
        self
    }

    /// A `FLIP_Y` flag (`int`). Unsupported by the software renderer; kept
    /// for parity with `render.h`.
    pub fn push_flip_y(&mut self, flip: bool) -> &mut Self {
        self.items
            .push(ParamEntry::Int(abi::render_param::FLIP_Y, c_int::from(flip)));
        self
    }

    /// Any other parameter with a caller-owned data pointer.
    ///
    /// # Safety
    ///
    /// `data` must point at a value of the type `type_` documents, and stay
    /// valid while the chain is used.
    pub unsafe fn push_raw(&mut self, type_: MpvRenderParamType, data: *mut c_void) -> &mut Self {
        self.items.push(ParamEntry::Raw(type_, data));
        self
    }

    /// The number of entries, excluding the terminator.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether no parameter has been pushed yet.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The NUL-terminated array to pass to libmpv.
    ///
    /// The returned pointer is valid until the next `push_*` or `as_ptr` call
    /// on this chain.
    pub fn as_ptr(&mut self) -> *mut MpvRenderParam {
        self.built.clear();
        self.built.reserve(self.items.len() + 1);
        for item in &mut self.items {
            let (type_, data) = match item {
                ParamEntry::Int(t, v) => (*t, (v as *mut c_int).cast::<c_void>()),
                ParamEntry::Size(t, v) => (*t, (v as *mut usize).cast::<c_void>()),
                ParamEntry::Pair(t, v) => (*t, v.as_mut_ptr().cast::<c_void>()),
                ParamEntry::Text(t, v) => (*t, v.as_ptr().cast_mut().cast::<c_void>()),
                ParamEntry::Raw(t, p) => (*t, *p),
            };
            self.built.push(MpvRenderParam { type_, data });
        }
        self.built.push(MpvRenderParam::terminator());
        self.built.as_mut_ptr()
    }
}

fn sanitize_c_string(text: &str) -> CString {
    let sanitized: String = text
        .chars()
        .filter(|character| *character != '\0')
        .collect();
    CString::new(sanitized).unwrap_or_default()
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

// SAFETY: the render context may be moved to the single render worker thread
// that owns it. It is deliberately `!Sync` because libmpv requires all
// `mpv_render_context_*` calls to be serialized on one render thread, and all
// mutating methods take `&mut self`.
unsafe impl Send for MpvRenderContext<'_> {}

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
        &mut self,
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
    pub fn update(&mut self) -> u64 {
        // SAFETY: the context is alive and we hold exclusive `&mut self`.
        unsafe { (self.api.symbols.render_context_update)(self.raw_ptr()) }
    }

    /// `mpv_render_context_render` with the given parameters.
    pub fn render(&mut self, params: &mut RenderParams) -> Result<(), MpvError> {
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
    pub fn report_swap(&mut self) {
        // SAFETY: the context is alive and we hold exclusive `&mut self`.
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
