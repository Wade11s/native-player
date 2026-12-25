//! The libmpv function table, resolved from a loaded dylib with `dlsym`.
//!
//! Nothing here is linked at build time: Cargo never passes `-lmpv` to the
//! linker, so the crate builds and its tests run on machines (and CI runners)
//! without libmpv installed (SPEC §7.1).
//!
//! The table is a plain `Copy` struct of `unsafe extern "C" fn` pointers, so
//! once copied out of the `libloading::Symbol` wrappers it carries no borrow
//! of the library — the owning [`super::LoadedLibmpv`] keeps the
//! `libloading::Library` alive behind an `Arc` for as long as anything can
//! call these pointers.

use std::ffi::{c_char, c_int, c_ulong, c_void};

use super::abi::{
    MpvEvent, MpvEventId, MpvFormat, MpvHandleOpaque, MpvNode, MpvRenderContextOpaque,
    MpvRenderParam,
};
use super::error::LibLoadError;

/// Every function pointer the layer needs, with one type alias each so the
/// declarations read like the header.
pub mod types {
    use super::*;

    /// `mpv_handle *mpv_create(void)`
    pub type MpvCreate = unsafe extern "C" fn() -> *mut MpvHandleOpaque;
    /// `int mpv_initialize(mpv_handle *)`
    pub type MpvInitialize = unsafe extern "C" fn(*mut MpvHandleOpaque) -> c_int;
    /// `void mpv_destroy(mpv_handle *)`
    pub type MpvDestroy = unsafe extern "C" fn(*mut MpvHandleOpaque);
    /// `void mpv_terminate_destroy(mpv_handle *)`
    pub type MpvTerminateDestroy = unsafe extern "C" fn(*mut MpvHandleOpaque);
    /// `unsigned long mpv_client_api_version(void)`
    pub type MpvClientApiVersion = unsafe extern "C" fn() -> c_ulong;
    /// `int mpv_set_option_string(mpv_handle *, const char *, const char *)`
    pub type MpvSetOptionString =
        unsafe extern "C" fn(*mut MpvHandleOpaque, *const c_char, *const c_char) -> c_int;
    /// `int mpv_set_option(mpv_handle *, const char *, mpv_format, void *)`
    pub type MpvSetOption =
        unsafe extern "C" fn(*mut MpvHandleOpaque, *const c_char, MpvFormat, *mut c_void) -> c_int;
    /// `int mpv_command(mpv_handle *, const char **)`
    pub type MpvCommand = unsafe extern "C" fn(*mut MpvHandleOpaque, *const *const c_char) -> c_int;
    /// `int mpv_command_async(mpv_handle *, uint64_t, const char **)`
    pub type MpvCommandAsync =
        unsafe extern "C" fn(*mut MpvHandleOpaque, u64, *const *const c_char) -> c_int;
    /// `int mpv_command_ret(mpv_handle *, const char **, mpv_node *)`
    pub type MpvCommandRet =
        unsafe extern "C" fn(*mut MpvHandleOpaque, *const *const c_char, *mut MpvNode) -> c_int;
    /// `int mpv_set_property(mpv_handle *, const char *, mpv_format, void *)`
    pub type MpvSetProperty =
        unsafe extern "C" fn(*mut MpvHandleOpaque, *const c_char, MpvFormat, *mut c_void) -> c_int;
    /// `int mpv_set_property_string(mpv_handle *, const char *, const char *)`
    pub type MpvSetPropertyString =
        unsafe extern "C" fn(*mut MpvHandleOpaque, *const c_char, *const c_char) -> c_int;
    /// `int mpv_set_property_async(mpv_handle *, uint64_t, const char *, mpv_format, void *)`
    pub type MpvSetPropertyAsync = unsafe extern "C" fn(
        *mut MpvHandleOpaque,
        u64,
        *const c_char,
        MpvFormat,
        *mut c_void,
    ) -> c_int;
    /// `int mpv_get_property(mpv_handle *, const char *, mpv_format, void *)`
    pub type MpvGetProperty =
        unsafe extern "C" fn(*mut MpvHandleOpaque, *const c_char, MpvFormat, *mut c_void) -> c_int;
    /// `char *mpv_get_property_string(mpv_handle *, const char *)`
    pub type MpvGetPropertyString =
        unsafe extern "C" fn(*mut MpvHandleOpaque, *const c_char) -> *mut c_char;
    /// `char *mpv_get_property_osd_string(mpv_handle *, const char *)`
    pub type MpvGetPropertyOsdString =
        unsafe extern "C" fn(*mut MpvHandleOpaque, *const c_char) -> *mut c_char;
    /// `int mpv_observe_property(mpv_handle *, uint64_t, const char *, mpv_format)`
    pub type MpvObserveProperty =
        unsafe extern "C" fn(*mut MpvHandleOpaque, u64, *const c_char, MpvFormat) -> c_int;
    /// `int mpv_unobserve_property(mpv_handle *, uint64_t)`
    pub type MpvUnobserveProperty = unsafe extern "C" fn(*mut MpvHandleOpaque, u64) -> c_int;
    /// `void mpv_set_wakeup_callback(mpv_handle *, void (*)(void *), void *)`
    pub type MpvSetWakeupCallback = unsafe extern "C" fn(
        *mut MpvHandleOpaque,
        Option<unsafe extern "C" fn(*mut c_void)>,
        *mut c_void,
    );
    /// `mpv_event *mpv_wait_event(mpv_handle *, double)`
    pub type MpvWaitEvent = unsafe extern "C" fn(*mut MpvHandleOpaque, f64) -> *mut MpvEvent;
    /// `void mpv_wakeup(mpv_handle *)`
    pub type MpvWakeup = unsafe extern "C" fn(*mut MpvHandleOpaque);
    /// `void mpv_free(void *)`
    pub type MpvFree = unsafe extern "C" fn(*mut c_void);
    /// `void mpv_free_node_contents(mpv_node *)`
    pub type MpvFreeNodeContents = unsafe extern "C" fn(*mut MpvNode);
    /// `const char *mpv_error_string(int)`
    pub type MpvErrorString = unsafe extern "C" fn(c_int) -> *const c_char;
    /// `const char *mpv_event_name(mpv_event_id)`
    pub type MpvEventName = unsafe extern "C" fn(MpvEventId) -> *const c_char;
    /// `int mpv_render_context_create(mpv_render_context **, mpv_handle *, mpv_render_param *)`
    pub type MpvRenderContextCreate = unsafe extern "C" fn(
        *mut *mut MpvRenderContextOpaque,
        *mut MpvHandleOpaque,
        *mut MpvRenderParam,
    ) -> c_int;
    /// `void mpv_render_context_set_update_callback(mpv_render_context *, mpv_render_update_fn, void *)`
    pub type MpvRenderContextSetUpdateCallback = unsafe extern "C" fn(
        *mut MpvRenderContextOpaque,
        Option<unsafe extern "C" fn(*mut c_void)>,
        *mut c_void,
    );
    /// `uint64_t mpv_render_context_update(mpv_render_context *)`
    pub type MpvRenderContextUpdate = unsafe extern "C" fn(*mut MpvRenderContextOpaque) -> u64;
    /// `int mpv_render_context_render(mpv_render_context *, mpv_render_param *)`
    pub type MpvRenderContextRender =
        unsafe extern "C" fn(*mut MpvRenderContextOpaque, *mut MpvRenderParam) -> c_int;
    /// `void mpv_render_context_report_swap(mpv_render_context *)`
    pub type MpvRenderContextReportSwap = unsafe extern "C" fn(*mut MpvRenderContextOpaque);
    /// `void mpv_render_context_free(mpv_render_context *)`
    pub type MpvRenderContextFree = unsafe extern "C" fn(*mut MpvRenderContextOpaque);
}

macro_rules! mpv_symbol_table {
    ($( $field:ident : $ty:ident = $name:literal ),* $(,)?) => {
        /// Every required libmpv symbol, resolved and copied into plain
        /// function pointers.
        ///
        /// The render API lives in the same dylib as the client API, so one
        /// table covers `client.h` and `render.h`.
        #[derive(Clone, Copy)]
        pub struct MpvSymbolTable {
            $(
                #[doc = $name]
                pub $field: types::$ty,
            )*
        }

        impl MpvSymbolTable {
            /// Every required symbol name, in resolve order.
            pub const REQUIRED: &'static [&'static str] = &[ $( $name ),* ];

            /// Resolve every symbol from `library`, failing on the first
            /// missing one.
            pub(crate) fn load(
                library: &libloading::Library,
            ) -> Result<Self, LibLoadError> {
                Ok(MpvSymbolTable {
                    $(
                        $field: resolve::<types::$ty>(library, $name)?,
                    )*
                })
            }
        }
    };
}

fn resolve<T: Copy>(library: &libloading::Library, name: &'static str) -> Result<T, LibLoadError> {
    // SAFETY: the caller (a load of a libmpv dylib) guarantees that a symbol
    // with this name has the documented C signature; `dlsym` merely returns
    // the address, which we copy into a `Copy` function pointer.
    let symbol: libloading::Symbol<'_, T> =
        unsafe { library.get(name.as_bytes()) }.map_err(|_| LibLoadError::SymbolMissing {
            name: name.to_owned(),
        })?;
    Ok(*symbol)
}

// Each field is named after its symbol without the `mpv_` prefix, so the
// table reads like the header; the type name says what the pointer's C
// signature is.
mpv_symbol_table! {
    create: MpvCreate = "mpv_create",
    initialize: MpvInitialize = "mpv_initialize",
    destroy: MpvDestroy = "mpv_destroy",
    terminate_destroy: MpvTerminateDestroy = "mpv_terminate_destroy",
    client_api_version: MpvClientApiVersion = "mpv_client_api_version",
    set_option_string: MpvSetOptionString = "mpv_set_option_string",
    set_option: MpvSetOption = "mpv_set_option",
    command: MpvCommand = "mpv_command",
    command_async: MpvCommandAsync = "mpv_command_async",
    command_ret: MpvCommandRet = "mpv_command_ret",
    set_property: MpvSetProperty = "mpv_set_property",
    set_property_string: MpvSetPropertyString = "mpv_set_property_string",
    set_property_async: MpvSetPropertyAsync = "mpv_set_property_async",
    get_property: MpvGetProperty = "mpv_get_property",
    get_property_string: MpvGetPropertyString = "mpv_get_property_string",
    get_property_osd_string: MpvGetPropertyOsdString = "mpv_get_property_osd_string",
    observe_property: MpvObserveProperty = "mpv_observe_property",
    unobserve_property: MpvUnobserveProperty = "mpv_unobserve_property",
    set_wakeup_callback: MpvSetWakeupCallback = "mpv_set_wakeup_callback",
    wait_event: MpvWaitEvent = "mpv_wait_event",
    wakeup: MpvWakeup = "mpv_wakeup",
    free: MpvFree = "mpv_free",
    free_node_contents: MpvFreeNodeContents = "mpv_free_node_contents",
    error_string: MpvErrorString = "mpv_error_string",
    event_name: MpvEventName = "mpv_event_name",
    render_context_create: MpvRenderContextCreate = "mpv_render_context_create",
    render_context_set_update_callback: MpvRenderContextSetUpdateCallback =
        "mpv_render_context_set_update_callback",
    render_context_update: MpvRenderContextUpdate = "mpv_render_context_update",
    render_context_render: MpvRenderContextRender = "mpv_render_context_render",
    render_context_report_swap: MpvRenderContextReportSwap = "mpv_render_context_report_swap",
    render_context_free: MpvRenderContextFree = "mpv_render_context_free",
}

impl std::fmt::Debug for MpvSymbolTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "MpvSymbolTable({} symbols)", Self::REQUIRED.len())
    }
}
