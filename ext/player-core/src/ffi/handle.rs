//! The owned libmpv handle and its typed call surface.
//!
//! One [`MpvHandle`] wraps one `mpv_handle *` — one cell's playback slot
//! (SPEC §7.2). libmpv's client API is thread safe for everything except
//! `mpv_wait_event` (one waiting thread per handle, documented in
//! `client.h`), which is why the handle is `Send + Sync` while the session
//! layer keeps its own command mutex and single event thread (SPEC §7.3).
//!
//! Drop semantics are explicit: dropping a handle that was never terminated
//! calls `mpv_destroy`, and [`MpvHandle::terminate_destroy`] consumes the
//! handle and calls `mpv_terminate_destroy` exactly once. After it returns,
//! no function of ours can reach that pointer again — the type system
//! enforces it, and render contexts borrow the handle so they must be freed
//! first (SPEC §7.3 tear-down order).

use std::ffi::{CString, c_char, c_int, c_void};
use std::ptr::NonNull;
use std::sync::Arc;

use super::abi::{
    self, MpvEvent, MpvEventClientMessage, MpvEventEndFile, MpvEventId, MpvEventLogMessage,
    MpvEventProperty, MpvEventStartFile, MpvFormat, MpvHandleOpaque, MpvNode,
};
use super::error::MpvError;
use super::library::{LibmpvInner, LoadedLibmpv};
use super::node::{MpvNodeGuard, MpvOwnedCString};

/// One owned libmpv client handle.
pub struct MpvHandle {
    api: Arc<LibmpvInner>,
    raw: NonNull<MpvHandleOpaque>,
    initialized: bool,
    /// Set by [`MpvHandle::terminate_destroy`] so `Drop` does not call
    /// `mpv_destroy` on a pointer libmpv already freed.
    destroyed: bool,
    /// Serializes `mpv_wait_event` so concurrent callers cannot trigger UB.
    event_wait_lock: std::sync::Mutex<()>,
}

// SAFETY: libmpv documents the client API as thread safe apart from
// `mpv_wait_event`, which only one thread may call per handle. That discipline
// is an explicit obligation of the session layer (P1.1, SPEC §7.3, and
// `docs/decisions/0000-libmpv-dynamic-loading.md` §10): exactly one event-wait
// thread calls `wait_event`, one render thread drives each
// `MpvRenderContext`, and every other call goes through the session's command
// mutex with the `is_closing` check made after acquiring it. Sharing
// `&MpvHandle` between threads is sound under those rules for the calls this
// wrapper exposes.
unsafe impl Send for MpvHandle {}
unsafe impl Sync for MpvHandle {}

impl std::fmt::Debug for MpvHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MpvHandle")
            .field("raw", &self.raw)
            .field("initialized", &self.initialized)
            .field("library", &self.api.path)
            .finish()
    }
}

impl MpvHandle {
    /// Create an uninitialized handle from a loaded library.
    pub fn create(api: &LoadedLibmpv) -> Result<Self, MpvError> {
        let inner = api.arc();
        // SAFETY: the symbol came from a loaded libmpv and takes no arguments.
        let raw = unsafe { (inner.symbols.create)() };
        match NonNull::new(raw) {
            Some(raw) => Ok(MpvHandle {
                api: inner,
                raw,
                initialized: false,
                destroyed: false,
                event_wait_lock: std::sync::Mutex::new(()),
            }),
            None => Err(MpvError::new(
                abi::error::NOMEM,
                "mpv_create returned NULL (out of memory)",
            )),
        }
    }

    /// Initialize the core. Every option must be set before this call
    /// (SPEC §7.2).
    pub fn initialize(&mut self) -> Result<(), MpvError> {
        if self.initialized {
            return Ok(());
        }
        // SAFETY: the handle is alive and owned here.
        let code = unsafe { (self.api.symbols.initialize)(self.raw_ptr()) };
        self.check(code)?;
        self.initialized = true;
        Ok(())
    }

    /// Whether `mpv_initialize` succeeded.
    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    /// The path of the dylib backing this handle (for logs and Checkup).
    pub fn library_path(&self) -> &str {
        &self.api.path
    }

    /// The raw pointer, for the render bridge and future session code.
    ///
    /// # Safety
    ///
    /// The pointer is only valid while this handle is alive and not
    /// terminated. Calling into libmpv with it bypasses this wrapper's
    /// error handling.
    pub unsafe fn raw(&self) -> *mut MpvHandleOpaque {
        self.raw.as_ptr()
    }

    fn raw_ptr(&self) -> *mut MpvHandleOpaque {
        self.raw.as_ptr()
    }

    /// The dylib this handle came from (keeps it mapped).
    pub(crate) fn arc(&self) -> Arc<LibmpvInner> {
        Arc::clone(&self.api)
    }

    fn check(&self, code: c_int) -> Result<(), MpvError> {
        if code >= 0 {
            Ok(())
        } else {
            Err(self.api.error(code))
        }
    }

    // -- options ---------------------------------------------------------

    /// `mpv_set_option_string` (only meaningful before `initialize`).
    pub fn set_option_string(&self, name: &str, value: &str) -> Result<(), MpvError> {
        let name = c_name(name)?;
        let value = c_name(value)?;
        // SAFETY: both strings outlive the call; the handle is alive.
        let code = unsafe {
            (self.api.symbols.set_option_string)(self.raw_ptr(), name.as_ptr(), value.as_ptr())
        };
        self.check(code)
    }

    /// `mpv_set_option` with a raw data pointer.
    ///
    /// # Safety
    ///
    /// `data` must point to a value of the type `format` selects, valid for
    /// the duration of the call.
    pub unsafe fn set_option_raw(
        &self,
        name: &str,
        format: MpvFormat,
        data: *mut c_void,
    ) -> Result<(), MpvError> {
        let name = c_name(name)?;
        let code =
            unsafe { (self.api.symbols.set_option)(self.raw_ptr(), name.as_ptr(), format, data) };
        self.check(code)
    }

    // -- commands --------------------------------------------------------

    /// `mpv_command`: a blocking call. Never call this on the UI/TSX thread
    /// (SPEC §7.3); use [`MpvHandle::command_async`] there.
    pub fn command(&self, args: &[&str]) -> Result<(), MpvError> {
        let argv = c_args(args)?;
        // SAFETY: the argument array is NUL terminated and lives across the
        // call.
        let code = unsafe { (self.api.symbols.command)(self.raw_ptr(), argv.as_ptr()) };
        self.check(code)
    }

    /// `mpv_command_async`: queue a command and get a `COMMAND_REPLY` event
    /// carrying `reply_userdata`.
    pub fn command_async(&self, reply_userdata: u64, args: &[&str]) -> Result<(), MpvError> {
        let argv = c_args(args)?;
        // SAFETY: libmpv copies the argument strings before returning.
        let code = unsafe {
            (self.api.symbols.command_async)(self.raw_ptr(), reply_userdata, argv.as_ptr())
        };
        self.check(code)
    }

    /// `mpv_command_ret`: a blocking command that returns structured data
    /// (e.g. `screenshot-raw`). Never call on the UI thread.
    pub fn command_ret(&self, args: &[&str]) -> Result<MpvNodeGuard, MpvError> {
        let argv = c_args(args)?;
        let mut node = MpvNode::none();
        // SAFETY: `node` is a valid out-parameter; on success libmpv fills it
        // and the guard frees its contents.
        let code =
            unsafe { (self.api.symbols.command_ret)(self.raw_ptr(), argv.as_ptr(), &mut node) };
        self.check(code)?;
        Ok(MpvNodeGuard::new(Arc::clone(&self.api), node))
    }

    // -- properties ------------------------------------------------------

    /// `mpv_get_property` as `MPV_FORMAT_STRING`, copied into a Rust
    /// `String`.
    ///
    /// Goes through the typed call (not `mpv_get_property_string`) so the
    /// caller gets the real error code: `PROPERTY_NOT_FOUND` for a property
    /// that does not exist at all versus `PROPERTY_UNAVAILABLE` for one that
    /// is temporarily missing (`video-params` before a file is loaded). The
    /// session layer needs that difference to avoid logging noise as errors
    /// (SPEC §7.3).
    pub fn get_property_string(&self, name: &str) -> Result<String, MpvError> {
        self.get_property_text(name, abi::format::STRING)
    }

    /// `mpv_get_property` as `MPV_FORMAT_OSD_STRING` (human readable, for
    /// overlays — never parse these strings).
    pub fn get_property_osd_string(&self, name: &str) -> Result<String, MpvError> {
        self.get_property_text(name, abi::format::OSD_STRING)
    }

    fn get_property_text(&self, name: &str, format: MpvFormat) -> Result<String, MpvError> {
        let name = c_name(name)?;
        let mut value: *mut c_char = std::ptr::null_mut();
        // SAFETY: MPV_FORMAT_STRING / OSD_STRING take a `char **` out
        // parameter; both strings outlive the call.
        let code = unsafe {
            (self.api.symbols.get_property)(
                self.raw_ptr(),
                name.as_ptr(),
                format,
                (&mut value as *mut *mut c_char).cast::<c_void>(),
            )
        };
        self.check(code)?;
        match unsafe { MpvOwnedCString::from_raw(Arc::clone(&self.api), value) } {
            Some(value) => Ok(value.to_string_lossy()),
            None => Ok(String::new()),
        }
    }

    /// `mpv_set_property_string`.
    pub fn set_property_string(&self, name: &str, value: &str) -> Result<(), MpvError> {
        let name = c_name(name)?;
        let value = c_name(value)?;
        // SAFETY: both strings outlive the call.
        let code = unsafe {
            (self.api.symbols.set_property_string)(self.raw_ptr(), name.as_ptr(), value.as_ptr())
        };
        self.check(code)
    }

    /// `mpv_set_property_async` for strings.
    pub fn set_property_string_async(
        &self,
        reply_userdata: u64,
        name: &str,
        value: &str,
    ) -> Result<(), MpvError> {
        let name = c_name(name)?;
        let value = c_name(value)?;
        // MPV_FORMAT_STRING takes a `char **` (address of the pointer), not
        // the pointer itself — see the format docs in `client.h`.
        let value_ptr: *const c_char = value.as_ptr();
        // SAFETY: libmpv copies the value before returning, and both the
        // name and the pointer storage outlive the call.
        let code = unsafe {
            (self.api.symbols.set_property_async)(
                self.raw_ptr(),
                reply_userdata,
                name.as_ptr(),
                abi::format::STRING,
                (&value_ptr as *const *const c_char)
                    .cast_mut()
                    .cast::<c_void>(),
            )
        };
        self.check(code)
    }

    /// `mpv_get_property` as `MPV_FORMAT_INT64`.
    pub fn get_property_i64(&self, name: &str) -> Result<i64, MpvError> {
        let name = c_name(name)?;
        let mut value: i64 = 0;
        // SAFETY: the out-parameter matches MPV_FORMAT_INT64.
        let code = unsafe {
            (self.api.symbols.get_property)(
                self.raw_ptr(),
                name.as_ptr(),
                abi::format::INT64,
                (&mut value as *mut i64).cast::<c_void>(),
            )
        };
        self.check(code)?;
        Ok(value)
    }

    /// `mpv_set_property` as `MPV_FORMAT_INT64`.
    pub fn set_property_i64(&self, name: &str, value: i64) -> Result<(), MpvError> {
        let name = c_name(name)?;
        let mut value = value;
        // SAFETY: the value matches MPV_FORMAT_INT64 and outlives the call.
        let code = unsafe {
            (self.api.symbols.set_property)(
                self.raw_ptr(),
                name.as_ptr(),
                abi::format::INT64,
                (&mut value as *mut i64).cast::<c_void>(),
            )
        };
        self.check(code)
    }

    /// `mpv_get_property` as `MPV_FORMAT_DOUBLE`.
    pub fn get_property_f64(&self, name: &str) -> Result<f64, MpvError> {
        let name = c_name(name)?;
        let mut value: f64 = 0.0;
        // SAFETY: the out-parameter matches MPV_FORMAT_DOUBLE.
        let code = unsafe {
            (self.api.symbols.get_property)(
                self.raw_ptr(),
                name.as_ptr(),
                abi::format::DOUBLE,
                (&mut value as *mut f64).cast::<c_void>(),
            )
        };
        self.check(code)?;
        Ok(value)
    }

    /// `mpv_set_property` as `MPV_FORMAT_DOUBLE`.
    pub fn set_property_f64(&self, name: &str, value: f64) -> Result<(), MpvError> {
        let name = c_name(name)?;
        let mut value = value;
        // SAFETY: the value matches MPV_FORMAT_DOUBLE and outlives the call.
        let code = unsafe {
            (self.api.symbols.set_property)(
                self.raw_ptr(),
                name.as_ptr(),
                abi::format::DOUBLE,
                (&mut value as *mut f64).cast::<c_void>(),
            )
        };
        self.check(code)
    }

    /// `mpv_get_property` as `MPV_FORMAT_FLAG`.
    pub fn get_property_flag(&self, name: &str) -> Result<bool, MpvError> {
        let name = c_name(name)?;
        let mut value: c_int = 0;
        // SAFETY: the out-parameter matches MPV_FORMAT_FLAG.
        let code = unsafe {
            (self.api.symbols.get_property)(
                self.raw_ptr(),
                name.as_ptr(),
                abi::format::FLAG,
                (&mut value as *mut c_int).cast::<c_void>(),
            )
        };
        self.check(code)?;
        Ok(value != 0)
    }

    /// `mpv_set_property` as `MPV_FORMAT_FLAG`.
    pub fn set_property_flag(&self, name: &str, value: bool) -> Result<(), MpvError> {
        let name = c_name(name)?;
        let mut value: c_int = i32::from(value);
        // SAFETY: the value matches MPV_FORMAT_FLAG and outlives the call.
        let code = unsafe {
            (self.api.symbols.set_property)(
                self.raw_ptr(),
                name.as_ptr(),
                abi::format::FLAG,
                (&mut value as *mut c_int).cast::<c_void>(),
            )
        };
        self.check(code)
    }

    /// `mpv_get_property` as `MPV_FORMAT_NODE` (e.g. `track-list`,
    /// `video-params`, `chapter-list`).
    pub fn get_property_node(&self, name: &str) -> Result<MpvNodeGuard, MpvError> {
        let name = c_name(name)?;
        let mut node = MpvNode::none();
        // SAFETY: `node` is a valid out-parameter for MPV_FORMAT_NODE.
        let code = unsafe {
            (self.api.symbols.get_property)(
                self.raw_ptr(),
                name.as_ptr(),
                abi::format::NODE,
                (&mut node as *mut MpvNode).cast::<c_void>(),
            )
        };
        self.check(code)?;
        Ok(MpvNodeGuard::new(Arc::clone(&self.api), node))
    }

    // -- observation and events ------------------------------------------

    /// `mpv_observe_property`: changes arrive as `PROPERTY_CHANGE` events
    /// with `reply_userdata` as the id.
    pub fn observe_property(
        &self,
        reply_userdata: u64,
        name: &str,
        format: MpvFormat,
    ) -> Result<(), MpvError> {
        let name = c_name(name)?;
        // SAFETY: the name outlives the call; libmpv copies it.
        let code = unsafe {
            (self.api.symbols.observe_property)(
                self.raw_ptr(),
                reply_userdata,
                name.as_ptr(),
                format,
            )
        };
        self.check(code)
    }

    /// `mpv_unobserve_property` by the id given to `observe_property`.
    pub fn unobserve_property(&self, reply_userdata: u64) -> Result<(), MpvError> {
        // SAFETY: the handle is alive.
        let code = unsafe { (self.api.symbols.unobserve_property)(self.raw_ptr(), reply_userdata) };
        self.check(code)
    }

    /// `mpv_set_wakeup_callback`.
    ///
    /// # Safety
    ///
    /// The callback runs on an mpv thread and must only signal a condvar or
    /// atomic — never call mpv, take the session lock or touch JS (SPEC
    /// §7.3). `data` must stay valid until the callback is replaced or the
    /// handle is destroyed.
    pub unsafe fn set_wakeup_callback(
        &self,
        callback: Option<unsafe extern "C" fn(*mut c_void)>,
        data: *mut c_void,
    ) {
        unsafe { (self.api.symbols.set_wakeup_callback)(self.raw_ptr(), callback, data) };
    }

    /// `mpv_wait_event`: wait up to `timeout_seconds` for the next event
    /// (`0.0` polls, negative waits forever).
    ///
    /// The returned snapshot is a copy: libmpv invalidates the event (and the
    /// memory its payload points to) on the next `mpv_wait_event` call, so
    /// only the scalar fields of the snapshot stay usable. Call this from one
    /// dedicated event thread only (SPEC §7.3), never on the UI thread with a
    /// blocking timeout.
    pub fn wait_event(&self, timeout_seconds: f64) -> MpvEventSnapshot {
        // SAFETY: the handle is alive and `event_wait_lock` enforces libmpv's
        // single-caller-at-a-time requirement on `mpv_wait_event`.
        let _guard = self
            .event_wait_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let event = unsafe { (self.api.symbols.wait_event)(self.raw_ptr(), timeout_seconds) };
        MpvEventSnapshot::from_event(Arc::clone(&self.api), event)
    }

    /// `mpv_wakeup`: interrupt a waiting `mpv_wait_event` immediately.
    pub fn wakeup(&self) {
        // SAFETY: the handle is alive and `mpv_wakeup` is thread safe.
        unsafe { (self.api.symbols.wakeup)(self.raw_ptr()) };
    }

    // -- teardown --------------------------------------------------------

    /// `mpv_terminate_destroy`: stop the core, disconnect every client and
    /// free the handle.
    ///
    /// Consumes the handle, so no code can touch the pointer afterwards
    /// (SPEC §7.3 close order). Blocks until the core is down — call it on a
    /// background thread, never on the UI thread.
    ///
    /// The `mpv_handle` is freed by libmpv here; the owning
    /// `Arc<LibmpvInner>` (and so the last reference to the dylib) is released
    /// by the normal `Drop` that follows, which is why `terminate_destroy`
    /// does **not** suppress the drop: wrapping `self` in `ManuallyDrop` would
    /// leak one strong reference — and keep the library mapped — per closed
    /// cell.
    pub fn terminate_destroy(mut self) {
        // SAFETY: `self` still owns the handle and this is the only terminate
        // call; `destroyed` makes the following `Drop` skip `mpv_destroy`.
        unsafe { (self.api.symbols.terminate_destroy)(self.raw_ptr()) };
        self.destroyed = true;
    }

    /// The number of strong references to the shared library state, including
    /// this handle's own. Test-only: it proves `terminate_destroy` releases
    /// the reference instead of leaking it.
    #[cfg(test)]
    pub(crate) fn api_strong_count(&self) -> usize {
        Arc::strong_count(&self.api)
    }

    /// A test-only clone of the shared library state, so a test can observe
    /// the reference count after the handle is gone.
    #[cfg(test)]
    pub(crate) fn api_arc(&self) -> Arc<LibmpvInner> {
        Arc::clone(&self.api)
    }
}

impl Drop for MpvHandle {
    fn drop(&mut self) {
        // SAFETY: `terminate_destroy` set `destroyed`, so this only runs for a
        // handle libmpv has not freed yet, and it runs exactly once. The
        // compiler-generated field drop then releases `api` (the `Arc` that
        // keeps the dylib mapped) and every other field.
        if !self.destroyed {
            unsafe { (self.api.symbols.destroy)(self.raw_ptr()) };
        }
    }
}

/// A copied libmpv event, safe to read after the next `mpv_wait_event`.
///
/// The `PROPERTY_CHANGE` payload pointer is copied but not dereferenced: the
/// pointed-to value belongs to libmpv and is only valid until the next wait,
/// so reading it is an explicit `unsafe` step for the session layer (which
/// copies the value while it is fresh).
#[derive(Debug)]
pub struct MpvEventSnapshot {
    id: MpvEventId,
    name: String,
    error: c_int,
    reply_userdata: u64,
    property: Option<MpvPropertySnapshot>,
    end_file: Option<MpvEventEndFile>,
    start_file: Option<MpvEventStartFile>,
    log_message: Option<MpvLogMessageSnapshot>,
    client_message: Option<Vec<String>>,
}

/// A copied `mpv_event_property`.
#[derive(Clone, Copy)]
pub struct MpvPropertySnapshot {
    /// Property name.
    pub name: &'static str,
    /// Format of the value behind [`MpvPropertySnapshot::data`].
    pub format: MpvFormat,
    /// Pointer to the value (owned by libmpv, valid until the next
    /// `mpv_wait_event`).
    pub data: *mut c_void,
}

/// A copied `mpv_event_log_message`.
#[derive(Clone, PartialEq, Eq)]
pub struct MpvLogMessageSnapshot {
    /// Module prefix.
    pub prefix: String,
    /// Level name (`"error"`, `"info"`, …).
    pub level: String,
    /// One line of text, newline terminated.
    pub text: String,
    /// Numeric log level.
    pub log_level: c_int,
}

impl MpvEventSnapshot {
    fn from_event(api: Arc<LibmpvInner>, event: *mut MpvEvent) -> Self {
        let mut snapshot = MpvEventSnapshot {
            id: abi::event::NONE,
            name: String::new(),
            error: 0,
            reply_userdata: 0,
            property: None,
            end_file: None,
            start_file: None,
            log_message: None,
            client_message: None,
        };
        if event.is_null() {
            snapshot.name = "event-null".to_owned();
            return snapshot;
        }
        // SAFETY: `mpv_wait_event` never returns NULL and the event is valid
        // until the next call, which cannot happen while we copy here.
        let event = unsafe { &*event };
        snapshot.id = event.event_id;
        snapshot.name = api.event_name(event.event_id);
        snapshot.error = event.error;
        snapshot.reply_userdata = event.reply_userdata;

        if !event.data.is_null() {
            match event.event_id {
                abi::event::PROPERTY_CHANGE | abi::event::GET_PROPERTY_REPLY => {
                    // SAFETY: the payload type is fixed by the event id.
                    let property = unsafe { &*(event.data.cast::<MpvEventProperty>()) };
                    let name = unsafe { super::library::c_string_to_string(property.name) }
                        .map(|name| intern_property_name(&name))
                        .unwrap_or("");
                    snapshot.property = Some(MpvPropertySnapshot {
                        name,
                        format: property.format,
                        data: property.data,
                    });
                }
                abi::event::END_FILE => {
                    // SAFETY: the payload type is fixed by the event id.
                    snapshot.end_file = Some(unsafe { *event.data.cast::<MpvEventEndFile>() });
                }
                abi::event::START_FILE => {
                    // SAFETY: the payload type is fixed by the event id.
                    snapshot.start_file = Some(unsafe { *event.data.cast::<MpvEventStartFile>() });
                }
                abi::event::LOG_MESSAGE => {
                    // SAFETY: the payload type is fixed by the event id.
                    let message = unsafe { &*(event.data.cast::<MpvEventLogMessage>()) };
                    snapshot.log_message = Some(MpvLogMessageSnapshot {
                        prefix: unsafe { super::library::c_string_to_string(message.prefix) }
                            .unwrap_or_default(),
                        level: unsafe { super::library::c_string_to_string(message.level) }
                            .unwrap_or_default(),
                        text: unsafe { super::library::c_string_to_string(message.text) }
                            .unwrap_or_default(),
                        log_level: message.log_level,
                    });
                }
                abi::event::CLIENT_MESSAGE => {
                    // SAFETY: the payload type is fixed by the event id.
                    let message = unsafe { &*(event.data.cast::<MpvEventClientMessage>()) };
                    snapshot.client_message = Some(client_message_args(message));
                }
                _ => {}
            }
        }
        snapshot
    }

    /// The event id (one of [`abi::event`]).
    pub fn id(&self) -> MpvEventId {
        self.id
    }

    /// The event name from `mpv_event_name` (`"file-loaded"`, `"end-file"`, …).
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Status code for reply events (0 or a negative mpv error code).
    pub fn error(&self) -> c_int {
        self.error
    }

    /// The `reply_userdata` the request was made with.
    pub fn reply_userdata(&self) -> u64 {
        self.reply_userdata
    }

    /// The property payload of `PROPERTY_CHANGE` / `GET_PROPERTY_REPLY`.
    pub fn property(&self) -> Option<&MpvPropertySnapshot> {
        self.property.as_ref()
    }

    /// The payload of `END_FILE`.
    pub fn end_file(&self) -> Option<&MpvEventEndFile> {
        self.end_file.as_ref()
    }

    /// The payload of `START_FILE`.
    pub fn start_file(&self) -> Option<&MpvEventStartFile> {
        self.start_file.as_ref()
    }

    /// The payload of `LOG_MESSAGE` (only when log messages were requested).
    pub fn log_message(&self) -> Option<&MpvLogMessageSnapshot> {
        self.log_message.as_ref()
    }

    /// The arguments of a `CLIENT_MESSAGE` (script messages).
    pub fn client_message(&self) -> Option<&[String]> {
        self.client_message.as_deref()
    }

    /// Whether this is a reply to the request made with `reply_userdata`.
    pub fn is_reply_to(&self, reply_userdata: u64) -> bool {
        self.reply_userdata == reply_userdata
    }
}

impl MpvEventSnapshot {
    /// Read a string property payload copied by this snapshot.
    ///
    /// # Safety
    ///
    /// The pointed-to value belongs to libmpv and is only valid until the
    /// event thread calls `mpv_wait_event` again — the session layer must
    /// copy the value immediately, inside the event handling step.
    pub unsafe fn property_string(&self) -> Option<String> {
        let property = self.property?;
        if property.format != abi::format::STRING || property.data.is_null() {
            return None;
        }
        // SAFETY: for STRING properties libmpv stores a `char *` at `data`.
        let value = unsafe { *property.data.cast::<*const c_char>() };
        unsafe { super::library::c_string_to_string(value) }
    }
}

impl std::fmt::Debug for MpvPropertySnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MpvPropertySnapshot")
            .field("name", &self.name)
            .field("format", &self.format)
            .field("data", &self.data)
            .finish()
    }
}

impl std::fmt::Debug for MpvLogMessageSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MpvLogMessageSnapshot")
            .field("prefix", &self.prefix)
            .field("level", &self.level)
            .field("text", &self.text)
            .field("log_level", &self.log_level)
            .finish()
    }
}

/// Property names are short and repeat on every change; the snapshot keeps
/// them as `&'static str` by leaking one copy per distinct name. The set is
/// closed (the session layer observes a fixed list of properties), so this
/// is bounded — see SPEC §7.3's observed-property list.
fn intern_property_name(name: &str) -> &'static str {
    use std::sync::OnceLock;
    static NAMES: OnceLock<std::sync::Mutex<Vec<&'static str>>> = OnceLock::new();
    let names = NAMES.get_or_init(|| std::sync::Mutex::new(Vec::new()));
    let mut names = names.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(existing) = names.iter().find(|existing| **existing == name) {
        return existing;
    }
    // Bounded leak: one allocation per distinct observed property name.
    let leaked: &'static str = Box::leak(name.to_owned().into_boxed_str());
    names.push(leaked);
    leaked
}

fn client_message_args(message: &MpvEventClientMessage) -> Vec<String> {
    let count = usize::try_from(message.num_args).unwrap_or(0);
    if count == 0 || message.args.is_null() {
        return Vec::new();
    }
    // SAFETY: mpv keeps `num_args` valid pointers for a client message.
    let args = unsafe { std::slice::from_raw_parts(message.args, count) };
    args.iter()
        .map(|arg| unsafe { super::library::c_string_to_string(*arg) }.unwrap_or_default())
        .collect()
}

/// A `name` as a `CString`, mapping an interior NUL to an mpv-style
/// `INVALID_PARAMETER` error instead of panicking.
fn c_name(name: &str) -> Result<CString, MpvError> {
    CString::new(name).map_err(|_| {
        MpvError::new(
            abi::error::INVALID_PARAMETER,
            format!("name contains a NUL byte: {name:?}"),
        )
    })
}

/// A NUL-terminated `char *[]` for `mpv_command` and friends.
///
/// Arguments are passed as an array, never as a shell string: an argument
/// that starts with `-` can never be reinterpreted as an option, and no
/// quoting rules apply (see the `loadfile` note in SPEC §7.2).
struct CArgs {
    _strings: Vec<CString>,
    pointers: Vec<*const c_char>,
}

impl CArgs {
    fn as_ptr(&self) -> *const *const c_char {
        self.pointers.as_ptr()
    }
}

fn c_args(args: &[&str]) -> Result<CArgs, MpvError> {
    let mut strings = Vec::with_capacity(args.len());
    for argument in args {
        strings.push(c_name(argument)?);
    }
    let mut pointers: Vec<*const c_char> =
        strings.iter().map(|argument| argument.as_ptr()).collect();
    pointers.push(std::ptr::null());
    Ok(CArgs {
        _strings: strings,
        pointers,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_arguments_are_an_array_not_a_shell_string() {
        let args = c_args(&["loadfile", "-weird-name.mp4", "replace"]).expect("no NUL bytes");
        assert_eq!(
            args.pointers.len(),
            4,
            "three arguments plus the terminator"
        );
        assert!(args.pointers[3].is_null(), "argv must be NUL terminated");
        let second = unsafe { std::ffi::CStr::from_ptr(args.pointers[1]) };
        assert_eq!(second.to_str().unwrap(), "-weird-name.mp4");
    }

    #[test]
    fn an_interior_nul_is_a_structured_error_not_a_panic() {
        let error = c_args(&["loadfile", "bad\0name"])
            .err()
            .expect("NUL must be rejected");
        assert_eq!(error.code, abi::error::INVALID_PARAMETER);
        assert!(error.message.contains("NUL"));
    }

    #[test]
    fn property_names_are_interned() {
        let first = intern_property_name("time-pos");
        let second = intern_property_name("time-pos");
        assert_eq!(first, "time-pos");
        assert!(std::ptr::eq(first, second), "the same name reuses one copy");
    }

    /// Load the real library, or skip on a machine that has none (CI).
    ///
    /// Unlike `tests/mpv_ffi.rs` this stays lenient about a broken install:
    /// that suite is the one that fails loudly when libmpv is present but
    /// unusable; this test only needs a handle to count references.
    fn loaded_libmpv_or_skip(test_name: &str) -> Option<LoadedLibmpv> {
        match LoadedLibmpv::load() {
            Ok(library) => Some(library),
            Err(error) => {
                assert!(
                    matches!(
                        error,
                        super::super::LibLoadError::LibraryNotFound { .. }
                            | super::super::LibLoadError::LibraryLoadFailed { .. }
                    ),
                    "{test_name}: unexpected load failure: {error:?}"
                );
                eprintln!(
                    "SKIP {test_name}: libmpv unavailable ({}): {error}",
                    error.problem_kind()
                );
                None
            }
        }
    }

    /// `terminate_destroy` must not leak the `Arc<LibmpvInner>` it owns.
    ///
    /// Regression guard for the `ManuallyDrop` version, which suppressed the
    /// whole struct's drop: one strong reference (and the mapped dylib) leaked
    /// for every terminated handle, so a closed cell never released anything.
    /// The `probe` clone lets the count be observed after the handle is gone;
    /// on the buggy code the count after `terminate_destroy` stays 3.
    #[test]
    fn terminate_destroy_releases_the_inner_library_reference() {
        let Some(library) =
            loaded_libmpv_or_skip("terminate_destroy_releases_the_inner_library_reference")
        else {
            return;
        };
        let handle = library
            .create_silent_probe_handle()
            .expect("create a silent probe handle");

        // Three strong references: the `LoadedLibmpv`, the handle, and this
        // probe clone.
        let probe = handle.api_arc();
        assert_eq!(handle.api_strong_count(), 3);
        assert_eq!(Arc::strong_count(&probe), 3);

        handle.terminate_destroy();

        // The handle's reference is gone; only the library and the probe hold
        // the shared state.
        assert_eq!(
            Arc::strong_count(&probe),
            2,
            "terminate_destroy leaked its Arc<LibmpvInner> reference"
        );

        // Dropping the library releases the dylib itself: nothing else holds
        // the shared state now, so the probe is the last owner.
        drop(library);
        assert_eq!(Arc::strong_count(&probe), 1);
    }

    /// The implicit `Drop` path must also release the reference (and still
    /// call `mpv_destroy`, never `mpv_terminate_destroy`).
    #[test]
    fn dropping_a_handle_also_releases_the_inner_library_reference() {
        let Some(library) =
            loaded_libmpv_or_skip("dropping_a_handle_also_releases_the_inner_library_reference")
        else {
            return;
        };
        let handle = library
            .create_silent_probe_handle()
            .expect("create a silent probe handle");
        let probe = handle.api_arc();
        assert_eq!(Arc::strong_count(&probe), 3);
        drop(handle);
        assert_eq!(Arc::strong_count(&probe), 2);
    }
}
