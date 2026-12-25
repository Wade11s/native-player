//! The exact C ABI of libmpv's `client.h` and `render.h`.
//!
//! Everything here mirrors the header installed by the libmpv release we
//! support (Homebrew `mpv 0.42.0_1` → client API `2.6` for development,
//! pinned MPVKit for release). The layouts are not guessed: they are checked
//! mechanically against a C probe by `scripts/verify_mpv_ffi_layout.sh`, and
//! the probe's output is committed as
//! `tests/fixtures/mpv_abi_layout.json` so `cargo test` verifies every
//! `size_of`/`align_of`/`offset_of!` and every numeric constant on CI, where
//! neither Homebrew nor the headers are installed (SPEC §7.1, AGENTS.md §4).
//!
//! Enum types are modelled as `c_int` aliases with constant modules rather
//! than Rust `enum`s: libmpv may hand us values from a newer ABI (a later
//! event id, for instance), and an unknown value must not be instant UB.
//!
//! Constants ported from upstream `vzhd1701/gridplayer`'s vendored
//! `gridplayer/mpv_player/mpv.py` / `renderer.py` (GPL-3.0-or-later) for the
//! render parameter ids; the values themselves come from mpv's headers,
//! which are the authoritative source and are verified by the ABI probe.

use std::ffi::{c_char, c_int, c_void};

/// Opaque libmpv client handle (`mpv_handle *`).
#[repr(C)]
pub struct MpvHandleOpaque {
    _private: [u8; 0],
}

/// Opaque libmpv render context (`mpv_render_context *`).
#[repr(C)]
pub struct MpvRenderContextOpaque {
    _private: [u8; 0],
}

/// `mpv_format`.
pub type MpvFormat = c_int;

/// `mpv_format` values.
pub mod format {
    use super::MpvFormat;

    /// Invalid/empty.
    pub const NONE: MpvFormat = 0;
    /// Raw property string (`char **`).
    pub const STRING: MpvFormat = 1;
    /// Human readable property string (`char **`, read-only).
    pub const OSD_STRING: MpvFormat = 2;
    /// `int` holding 0 or 1.
    pub const FLAG: MpvFormat = 3;
    /// `int64_t`.
    pub const INT64: MpvFormat = 4;
    /// `double`.
    pub const DOUBLE: MpvFormat = 5;
    /// `mpv_node`.
    pub const NODE: MpvFormat = 6;
    /// `mpv_node` used as an array.
    pub const NODE_ARRAY: MpvFormat = 7;
    /// `mpv_node` used as a map.
    pub const NODE_MAP: MpvFormat = 8;
    /// `mpv_node` holding a byte array.
    pub const BYTE_ARRAY: MpvFormat = 9;
}

/// `mpv_event_id`.
pub type MpvEventId = c_int;

/// `mpv_event_id` values.
pub mod event {
    use super::MpvEventId;

    /// Nothing happened (timeout or spurious wakeup).
    pub const NONE: MpvEventId = 0;
    /// The player is shutting down; the handle must be destroyed.
    pub const SHUTDOWN: MpvEventId = 1;
    /// Log message (see [`super::MpvEventLogMessage`]).
    pub const LOG_MESSAGE: MpvEventId = 2;
    /// Reply to `mpv_get_property_async`.
    pub const GET_PROPERTY_REPLY: MpvEventId = 3;
    /// Reply to `mpv_set_property_async`.
    pub const SET_PROPERTY_REPLY: MpvEventId = 4;
    /// Reply to `mpv_command_async` / `mpv_command_node_async`.
    pub const COMMAND_REPLY: MpvEventId = 5;
    /// Playback of a file starts (before it is loaded).
    pub const START_FILE: MpvEventId = 6;
    /// Playback of a file ended (after it was unloaded).
    pub const END_FILE: MpvEventId = 7;
    /// The file was loaded, decoding starts.
    pub const FILE_LOADED: MpvEventId = 8;
    /// Client message from a script (`script-message`).
    pub const CLIENT_MESSAGE: MpvEventId = 16;
    /// Video reconfiguration (resolution, format, filters).
    pub const VIDEO_RECONFIG: MpvEventId = 17;
    /// Audio reconfiguration.
    pub const AUDIO_RECONFIG: MpvEventId = 18;
    /// A seek was initiated.
    pub const SEEK: MpvEventId = 20;
    /// Playback was restarted (start, or a seek finished).
    pub const PLAYBACK_RESTART: MpvEventId = 21;
    /// Property change for an observed property.
    pub const PROPERTY_CHANGE: MpvEventId = 22;
    /// The per-handle event ringbuffer overflowed.
    pub const QUEUE_OVERFLOW: MpvEventId = 24;
    /// A hook registered with `mpv_hook_add` fired.
    pub const HOOK: MpvEventId = 25;
}

/// `mpv_end_file_reason`.
pub type MpvEndFileReason = c_int;

/// `mpv_end_file_reason` values.
pub mod end_file_reason {
    use super::MpvEndFileReason;

    /// End of file (or of a restricted playback range).
    pub const EOF: MpvEndFileReason = 0;
    /// Stopped by an external action (playlist controls, `stop`).
    pub const STOP: MpvEndFileReason = 2;
    /// The `quit` command or shutdown.
    pub const QUIT: MpvEndFileReason = 3;
    /// Playback failed; see `error` for the mpv error code.
    pub const ERROR: MpvEndFileReason = 4;
    /// The entry was replaced by playlist entries (a redirect).
    pub const REDIRECT: MpvEndFileReason = 5;
}

/// `mpv_error` (the enum's C type is `int`). Not to be confused with the
/// crate's structured [`crate::ffi::MpvError`].
pub type MpvErrorCode = c_int;

/// `mpv_error` values. Success is `0`; every failure is negative.
pub mod error {
    use super::MpvErrorCode;

    /// No error.
    pub const SUCCESS: MpvErrorCode = 0;
    /// The event ringbuffer is full (the client is not draining events).
    pub const EVENT_QUEUE_FULL: MpvErrorCode = -1;
    /// Out of memory.
    pub const NOMEM: MpvErrorCode = -2;
    /// The core was not initialized yet.
    pub const UNINITIALIZED: MpvErrorCode = -3;
    /// Invalid or unsupported parameter.
    pub const INVALID_PARAMETER: MpvErrorCode = -4;
    /// Unknown option.
    pub const OPTION_NOT_FOUND: MpvErrorCode = -5;
    /// Option does not support the format.
    pub const OPTION_FORMAT: MpvErrorCode = -6;
    /// Setting the option failed (unparseable value).
    pub const OPTION_ERROR: MpvErrorCode = -7;
    /// Unknown property.
    pub const PROPERTY_NOT_FOUND: MpvErrorCode = -8;
    /// Property does not support the format.
    pub const PROPERTY_FORMAT: MpvErrorCode = -9;
    /// The property exists but is currently unavailable.
    pub const PROPERTY_UNAVAILABLE: MpvErrorCode = -10;
    /// Error reading/writing the property.
    pub const PROPERTY_ERROR: MpvErrorCode = -11;
    /// Generic command error.
    pub const COMMAND: MpvErrorCode = -12;
    /// Loading the file failed.
    pub const LOADING_FAILED: MpvErrorCode = -13;
    /// Initializing the audio output failed.
    pub const AO_INIT_FAILED: MpvErrorCode = -14;
    /// Initializing the video output failed.
    pub const VO_INIT_FAILED: MpvErrorCode = -15;
    /// No audio or video data to play.
    pub const NOTHING_TO_PLAY: MpvErrorCode = -16;
    /// Unknown or broken file format.
    pub const UNKNOWN_FORMAT: MpvErrorCode = -17;
    /// Unsupported system requirements.
    pub const UNSUPPORTED: MpvErrorCode = -18;
    /// Stub only.
    pub const NOT_IMPLEMENTED: MpvErrorCode = -19;
    /// Unspecified error.
    pub const GENERIC: MpvErrorCode = -20;
}

/// `mpv_render_param_type`.
pub type MpvRenderParamType = c_int;

/// `mpv_render_param_type` values.
pub mod render_param {
    use super::MpvRenderParamType;

    /// Terminator of a render parameter array.
    pub const INVALID: MpvRenderParamType = 0;
    /// Backend selection, `char *`.
    pub const API_TYPE: MpvRenderParamType = 1;
    /// OpenGL init params (not used by the software path).
    pub const OPENGL_INIT_PARAMS: MpvRenderParamType = 2;
    /// OpenGL FBO (not used by the software path).
    pub const OPENGL_FBO: MpvRenderParamType = 3;
    /// Flip the target vertically, `int *`.
    pub const FLIP_Y: MpvRenderParamType = 4;
    /// Target depth, `int *`.
    pub const DEPTH: MpvRenderParamType = 5;
    /// ICC profile, `char *`.
    pub const ICC_PROFILE: MpvRenderParamType = 6;
    /// Ambient light, `double[3]`.
    pub const AMBIENT_LIGHT: MpvRenderParamType = 7;
    /// X11 display, `Display *`.
    pub const X11_DISPLAY: MpvRenderParamType = 8;
    /// Wayland display, `wl_display *`.
    pub const WL_DISPLAY: MpvRenderParamType = 9;
    /// Advanced render control, `int *`.
    pub const ADVANCED_CONTROL: MpvRenderParamType = 10;
    /// Next frame info, `mpv_render_frame_info *`.
    pub const NEXT_FRAME_INFO: MpvRenderParamType = 11;
    /// Block for the target display time, `int *`.
    pub const BLOCK_FOR_TARGET_TIME: MpvRenderParamType = 12;
    /// Skip rendering while still advancing the queue, `int *`.
    pub const SKIP_RENDERING: MpvRenderParamType = 13;
    /// Software target size, `int[2]`.
    pub const SW_SIZE: MpvRenderParamType = 17;
    /// Software target pixel format, `char *`.
    pub const SW_FORMAT: MpvRenderParamType = 18;
    /// Software target stride in bytes, `size_t *`.
    pub const SW_STRIDE: MpvRenderParamType = 19;
    /// Software target pixel pointer, `void *`.
    pub const SW_POINTER: MpvRenderParamType = 20;
}

/// `MPV_RENDER_API_TYPE_SW`: the software renderer backend name.
pub const RENDER_API_TYPE_SW: &str = "sw";

/// `MPV_RENDER_UPDATE_FRAME`: a new frame must be rendered.
pub const RENDER_UPDATE_FRAME: u64 = 1 << 0;

/// `mpv_event`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct MpvEvent {
    /// One of [`event`].
    pub event_id: MpvEventId,
    /// Status code for reply events (0 or a negative [`MpvErrorCode`]).
    pub error: c_int,
    /// `reply_userdata` of the request this event answers.
    pub reply_userdata: u64,
    /// Event payload; the type depends on `event_id` (see the header docs).
    pub data: *mut c_void,
}

/// `mpv_event_property` (payload of `PROPERTY_CHANGE` and
/// `GET_PROPERTY_REPLY`).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct MpvEventProperty {
    /// Property name (owned by mpv).
    pub name: *const c_char,
    /// Format of `data`; [`format::NONE`] when retrieval failed.
    pub format: MpvFormat,
    /// Pointer to the value (e.g. `char **` for [`format::STRING`]).
    pub data: *mut c_void,
}

/// `mpv_event_end_file` (payload of `END_FILE`).
///
/// `playlist_entry_id`, `playlist_insert_id` and
/// `playlist_insert_num_entries` exist since client API 1.108; the layout
/// check in `tests/fixtures/mpv_abi_layout.json` pins the concrete offsets.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct MpvEventEndFile {
    /// One of [`end_file_reason`].
    pub reason: MpvEndFileReason,
    /// Mpv error code when `reason == end_file_reason::ERROR`.
    pub error: c_int,
    /// Playlist entry id of the file that ended.
    pub playlist_entry_id: i64,
    /// First inserted playlist entry id (redirects).
    pub playlist_insert_id: i64,
    /// Number of inserted playlist entries.
    pub playlist_insert_num_entries: c_int,
}

/// `mpv_event_start_file` (payload of `START_FILE`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct MpvEventStartFile {
    /// Playlist entry id of the file being loaded.
    pub playlist_entry_id: i64,
}

/// `mpv_event_command` (payload of `COMMAND_REPLY`).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct MpvEventCommand {
    /// Command result; owned by mpv and valid only until the next
    /// `mpv_wait_event`.
    pub result: MpvNode,
}

/// `mpv_event_log_message` (payload of `LOG_MESSAGE`).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct MpvEventLogMessage {
    /// Module prefix (owned by mpv).
    pub prefix: *const c_char,
    /// Log level as string (owned by mpv).
    pub level: *const c_char,
    /// One line of text, newline terminated (owned by mpv).
    pub text: *const c_char,
    /// Log level as a number.
    pub log_level: c_int,
}

/// `mpv_event_hook` (payload of `HOOK`).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct MpvEventHook {
    /// Hook name (owned by mpv).
    pub name: *const c_char,
    /// Id to pass to `mpv_hook_continue`.
    pub id: u64,
}

/// `mpv_event_client_message` (payload of `CLIENT_MESSAGE`).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct MpvEventClientMessage {
    /// Number of arguments.
    pub num_args: c_int,
    /// Argument array (owned by mpv).
    pub args: *const *const c_char,
}

/// `mpv_node`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct MpvNode {
    /// Value; its meaning is selected by [`MpvNode::format`].
    pub u: MpvNodeUnion,
    /// One of [`format`].
    pub format: MpvFormat,
}

/// The `mpv_node` value union.
#[repr(C)]
#[derive(Clone, Copy)]
pub union MpvNodeUnion {
    /// Valid for [`format::STRING`] (`char *`).
    pub string: *mut c_char,
    /// Valid for [`format::FLAG`].
    pub flag: c_int,
    /// Valid for [`format::INT64`].
    pub int64: i64,
    /// Valid for [`format::DOUBLE`].
    pub double_: f64,
    /// Valid for [`format::NODE_ARRAY`] and [`format::NODE_MAP`].
    pub list: *mut MpvNodeList,
    /// Valid for [`format::BYTE_ARRAY`].
    pub ba: *mut MpvByteArray,
}

impl std::fmt::Debug for MpvNodeUnion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Reading a union is unsafe; print the address of the union instead.
        write!(f, "MpvNodeUnion({:p})", self as *const Self)
    }
}

impl Default for MpvNode {
    fn default() -> Self {
        MpvNode {
            u: MpvNodeUnion {
                list: std::ptr::null_mut(),
            },
            format: format::NONE,
        }
    }
}

impl MpvNode {
    /// An empty node (`format == format::NONE`), as an out-parameter.
    pub fn none() -> Self {
        Self::default()
    }
}

/// `mpv_node_list`: backing storage for array and map nodes.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct MpvNodeList {
    /// Number of entries.
    pub num: c_int,
    /// Values (array items, or map values).
    pub values: *mut MpvNode,
    /// Keys (map only, `num` entries); `NULL` for arrays.
    pub keys: *mut *mut c_char,
}

/// `mpv_byte_array`: raw byte payload of a node.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct MpvByteArray {
    /// Raw bytes (owned by mpv).
    pub data: *mut c_void,
    /// Byte count.
    pub size: usize,
}

/// `mpv_render_param`: one entry of a render parameter array.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct MpvRenderParam {
    /// One of [`render_param`].
    pub type_: MpvRenderParamType,
    /// Pointer to the value; the pointee type is documented per parameter.
    pub data: *mut c_void,
}

impl MpvRenderParam {
    /// The array terminator (`type == render_param::INVALID`).
    pub fn terminator() -> Self {
        MpvRenderParam {
            type_: render_param::INVALID,
            data: std::ptr::null_mut(),
        }
    }
}

/// `mpv_render_frame_info` (payload of `render_param::NEXT_FRAME_INFO`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct MpvRenderFrameInfo {
    /// Bitset of frame flags.
    pub flags: u64,
    /// Target display time in nanoseconds.
    pub target_time: i64,
}

/// The client API version the loader requires: `(2 << 16) | 2`, i.e. libmpv
/// 0.37 or newer (SPEC §7.1, §3.1).
pub const MIN_CLIENT_API_VERSION: u32 = (2 << 16) | 2;

/// The client API version the development machine's libmpv exposes
/// (`MPV_CLIENT_API_VERSION` = `(2 << 16) | 6` for Homebrew mpv 0.42.0).
pub const DEV_CLIENT_API_VERSION: u32 = (2 << 16) | 6;
