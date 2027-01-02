//! The dynamically loaded libmpv layer (P0.2).
//!
//! `client.h` and `render.h` are bound by hand and resolved with `dlsym` at
//! runtime; the crate never links `libmpv` (no `#[link]`, no build script),
//! so it builds and tests wherever Rust builds, including CI runners without
//! Homebrew mpv. SPEC §7.1 fixes the search order, the error taxonomy and the
//! minimum client API version; §7.3/§7.4 fix the threading and render
//! contracts the wrappers here are shaped for.
//!
//! Layering:
//!
//! - [`abi`] — the exact C types, layouts and enum values (verified against
//!   the headers by `scripts/verify_mpv_ffi_layout.sh` and the committed
//!   `tests/fixtures/mpv_abi_layout.json`).
//! - [`MpvSymbolTable`] — the resolved function pointers.
//! - [`LoadedLibmpv`] — search, load, symbol and version checks; keeps the
//!   dylib mapped for every handle created from it.
//! - [`MpvHandle`] — one cell's client handle: options, commands,
//!   properties, observation, events, explicit teardown.
//! - [`MpvNodeGuard`] / [`MpvOwnedCString`] — RAII for libmpv allocations.
//! - [`RenderParams`] / [`MpvRenderContext`] — the software render path.
//!
//! Nothing here knows about UI, sessions or tracks; those are P1.x (#4/#7).

mod error;
mod handle;
mod library;
mod module;
mod node;
mod render;
mod symbols;

pub mod abi;

pub use error::{LibLoadError, LoadAttempt, MpvError};
pub use handle::{MpvEventSnapshot, MpvHandle, MpvLogMessageSnapshot, MpvPropertySnapshot};
pub use library::{
    Candidate, DYLIB_FILE_NAME, ENV_OVERRIDE, HOMEBREW_APPLE_SILICON, HOMEBREW_INTEL,
    LibmpvLocation, LoadedLibmpv, SILENT_PROBE_OPTIONS, bundle_dylib_path,
    check_client_api_version, env_override_path, locate, search_candidates,
};
pub use module::{LibmpvStatus, MpvLibrary};
pub use node::{MpvNodeGuard, MpvNodeListRef, MpvNodeRef, MpvOwnedCString};
pub use render::{MpvRenderContext, RenderParams};
pub use symbols::{MpvSymbolTable, types};

#[cfg(test)]
mod abi_layout_tests {
    //! Mechanical verification of every `#[repr(C)]` binding against the C
    //! header probe's committed output.

    use std::mem::{align_of, offset_of, size_of};

    use super::abi;
    use super::symbols::MpvSymbolTable;

    const FIXTURE: &str = include_str!("../../tests/fixtures/mpv_abi_layout.json");

    fn fixture() -> serde_json::Value {
        serde_json::from_str(FIXTURE).expect("the committed ABI fixture is valid JSON")
    }

    struct StructCheck {
        name: &'static str,
        size: usize,
        align: usize,
        offsets: Vec<(&'static str, usize)>,
    }

    fn struct_checks() -> Vec<StructCheck> {
        vec![
            StructCheck {
                name: "mpv_event",
                size: size_of::<abi::MpvEvent>(),
                align: align_of::<abi::MpvEvent>(),
                offsets: vec![
                    ("event_id", offset_of!(abi::MpvEvent, event_id)),
                    ("error", offset_of!(abi::MpvEvent, error)),
                    ("reply_userdata", offset_of!(abi::MpvEvent, reply_userdata)),
                    ("data", offset_of!(abi::MpvEvent, data)),
                ],
            },
            StructCheck {
                name: "mpv_event_property",
                size: size_of::<abi::MpvEventProperty>(),
                align: align_of::<abi::MpvEventProperty>(),
                offsets: vec![
                    ("name", offset_of!(abi::MpvEventProperty, name)),
                    ("format", offset_of!(abi::MpvEventProperty, format)),
                    ("data", offset_of!(abi::MpvEventProperty, data)),
                ],
            },
            StructCheck {
                name: "mpv_event_end_file",
                size: size_of::<abi::MpvEventEndFile>(),
                align: align_of::<abi::MpvEventEndFile>(),
                offsets: vec![
                    ("reason", offset_of!(abi::MpvEventEndFile, reason)),
                    ("error", offset_of!(abi::MpvEventEndFile, error)),
                    (
                        "playlist_entry_id",
                        offset_of!(abi::MpvEventEndFile, playlist_entry_id),
                    ),
                    (
                        "playlist_insert_id",
                        offset_of!(abi::MpvEventEndFile, playlist_insert_id),
                    ),
                    (
                        "playlist_insert_num_entries",
                        offset_of!(abi::MpvEventEndFile, playlist_insert_num_entries),
                    ),
                ],
            },
            StructCheck {
                name: "mpv_event_start_file",
                size: size_of::<abi::MpvEventStartFile>(),
                align: align_of::<abi::MpvEventStartFile>(),
                offsets: vec![(
                    "playlist_entry_id",
                    offset_of!(abi::MpvEventStartFile, playlist_entry_id),
                )],
            },
            StructCheck {
                name: "mpv_event_command",
                size: size_of::<abi::MpvEventCommand>(),
                align: align_of::<abi::MpvEventCommand>(),
                offsets: vec![("result", offset_of!(abi::MpvEventCommand, result))],
            },
            StructCheck {
                name: "mpv_event_log_message",
                size: size_of::<abi::MpvEventLogMessage>(),
                align: align_of::<abi::MpvEventLogMessage>(),
                offsets: vec![
                    ("prefix", offset_of!(abi::MpvEventLogMessage, prefix)),
                    ("level", offset_of!(abi::MpvEventLogMessage, level)),
                    ("text", offset_of!(abi::MpvEventLogMessage, text)),
                    ("log_level", offset_of!(abi::MpvEventLogMessage, log_level)),
                ],
            },
            StructCheck {
                name: "mpv_event_hook",
                size: size_of::<abi::MpvEventHook>(),
                align: align_of::<abi::MpvEventHook>(),
                offsets: vec![
                    ("name", offset_of!(abi::MpvEventHook, name)),
                    ("id", offset_of!(abi::MpvEventHook, id)),
                ],
            },
            StructCheck {
                name: "mpv_event_client_message",
                size: size_of::<abi::MpvEventClientMessage>(),
                align: align_of::<abi::MpvEventClientMessage>(),
                offsets: vec![
                    ("num_args", offset_of!(abi::MpvEventClientMessage, num_args)),
                    ("args", offset_of!(abi::MpvEventClientMessage, args)),
                ],
            },
            StructCheck {
                name: "mpv_node",
                size: size_of::<abi::MpvNode>(),
                align: align_of::<abi::MpvNode>(),
                offsets: vec![
                    ("u", offset_of!(abi::MpvNode, u)),
                    ("format", offset_of!(abi::MpvNode, format)),
                ],
            },
            StructCheck {
                name: "mpv_node_list",
                size: size_of::<abi::MpvNodeList>(),
                align: align_of::<abi::MpvNodeList>(),
                offsets: vec![
                    ("num", offset_of!(abi::MpvNodeList, num)),
                    ("values", offset_of!(abi::MpvNodeList, values)),
                    ("keys", offset_of!(abi::MpvNodeList, keys)),
                ],
            },
            StructCheck {
                name: "mpv_byte_array",
                size: size_of::<abi::MpvByteArray>(),
                align: align_of::<abi::MpvByteArray>(),
                offsets: vec![
                    ("data", offset_of!(abi::MpvByteArray, data)),
                    ("size", offset_of!(abi::MpvByteArray, size)),
                ],
            },
            StructCheck {
                name: "mpv_render_param",
                size: size_of::<abi::MpvRenderParam>(),
                align: align_of::<abi::MpvRenderParam>(),
                offsets: vec![
                    ("type", offset_of!(abi::MpvRenderParam, type_)),
                    ("data", offset_of!(abi::MpvRenderParam, data)),
                ],
            },
            StructCheck {
                name: "mpv_render_frame_info",
                size: size_of::<abi::MpvRenderFrameInfo>(),
                align: align_of::<abi::MpvRenderFrameInfo>(),
                offsets: vec![
                    ("flags", offset_of!(abi::MpvRenderFrameInfo, flags)),
                    (
                        "target_time",
                        offset_of!(abi::MpvRenderFrameInfo, target_time),
                    ),
                ],
            },
        ]
    }

    #[test]
    fn repr_c_struct_sizes_alignments_and_offsets_match_the_c_header() {
        let fixture = fixture();
        let structs = fixture["structs"]
            .as_object()
            .expect("the fixture describes structs");
        let checks = struct_checks();

        for check in &checks {
            let entry = structs
                .get(check.name)
                .unwrap_or_else(|| panic!("{} is missing from the ABI fixture", check.name));
            assert_eq!(
                entry["size"].as_u64().map(|size| size as usize),
                Some(check.size),
                "{} size",
                check.name
            );
            assert_eq!(
                entry["align"].as_u64().map(|align| align as usize),
                Some(check.align),
                "{} alignment",
                check.name
            );
            let offsets = entry["offsets"]
                .as_object()
                .expect("the fixture lists offsets");
            for (field, offset) in &check.offsets {
                assert_eq!(
                    offsets.get(*field).and_then(|value| value.as_u64()),
                    Some(*offset as u64),
                    "{}::{field} offset",
                    check.name
                );
            }
            assert_eq!(
                offsets.len(),
                check.offsets.len(),
                "{} has {} offsets in the fixture but {} are bound in Rust: {}",
                check.name,
                offsets.len(),
                check.offsets.len(),
                offsets.keys().cloned().collect::<Vec<_>>().join(", ")
            );
        }
        assert_eq!(
            checks.len(),
            structs.len(),
            "the fixture has structs this test does not verify: {:?}",
            structs.keys().collect::<Vec<_>>()
        );
    }

    macro_rules! check_constants {
        ($($name:literal => $value:expr),* $(,)?) => {{
            let fixture = fixture();
            let constants = fixture["constants"]
                .as_object()
                .expect("the fixture lists constants");
            $(
                let expected = constants
                    .get($name)
                    .unwrap_or_else(|| panic!("{} is missing from the ABI fixture", $name))
                    .as_i64()
                    .unwrap_or_else(|| panic!("{} is not numeric in the fixture", $name));
                assert_eq!(expected, i64::from($value), "constant {}", $name);
            )*
            [$($name),*].len()
        }};
    }

    #[test]
    fn numeric_enum_values_match_the_c_header() {
        use super::abi::{end_file_reason, error, event, format, render_param};

        let checked = check_constants![
            "MPV_FORMAT_NONE" => format::NONE,
            "MPV_FORMAT_STRING" => format::STRING,
            "MPV_FORMAT_OSD_STRING" => format::OSD_STRING,
            "MPV_FORMAT_FLAG" => format::FLAG,
            "MPV_FORMAT_INT64" => format::INT64,
            "MPV_FORMAT_DOUBLE" => format::DOUBLE,
            "MPV_FORMAT_NODE" => format::NODE,
            "MPV_FORMAT_NODE_ARRAY" => format::NODE_ARRAY,
            "MPV_FORMAT_NODE_MAP" => format::NODE_MAP,
            "MPV_FORMAT_BYTE_ARRAY" => format::BYTE_ARRAY,
            "MPV_EVENT_NONE" => event::NONE,
            "MPV_EVENT_SHUTDOWN" => event::SHUTDOWN,
            "MPV_EVENT_LOG_MESSAGE" => event::LOG_MESSAGE,
            "MPV_EVENT_GET_PROPERTY_REPLY" => event::GET_PROPERTY_REPLY,
            "MPV_EVENT_SET_PROPERTY_REPLY" => event::SET_PROPERTY_REPLY,
            "MPV_EVENT_COMMAND_REPLY" => event::COMMAND_REPLY,
            "MPV_EVENT_START_FILE" => event::START_FILE,
            "MPV_EVENT_END_FILE" => event::END_FILE,
            "MPV_EVENT_FILE_LOADED" => event::FILE_LOADED,
            "MPV_EVENT_CLIENT_MESSAGE" => event::CLIENT_MESSAGE,
            "MPV_EVENT_VIDEO_RECONFIG" => event::VIDEO_RECONFIG,
            "MPV_EVENT_AUDIO_RECONFIG" => event::AUDIO_RECONFIG,
            "MPV_EVENT_SEEK" => event::SEEK,
            "MPV_EVENT_PLAYBACK_RESTART" => event::PLAYBACK_RESTART,
            "MPV_EVENT_PROPERTY_CHANGE" => event::PROPERTY_CHANGE,
            "MPV_EVENT_QUEUE_OVERFLOW" => event::QUEUE_OVERFLOW,
            "MPV_EVENT_HOOK" => event::HOOK,
            "MPV_END_FILE_REASON_EOF" => end_file_reason::EOF,
            "MPV_END_FILE_REASON_STOP" => end_file_reason::STOP,
            "MPV_END_FILE_REASON_QUIT" => end_file_reason::QUIT,
            "MPV_END_FILE_REASON_ERROR" => end_file_reason::ERROR,
            "MPV_END_FILE_REASON_REDIRECT" => end_file_reason::REDIRECT,
            "MPV_ERROR_SUCCESS" => error::SUCCESS,
            "MPV_ERROR_EVENT_QUEUE_FULL" => error::EVENT_QUEUE_FULL,
            "MPV_ERROR_NOMEM" => error::NOMEM,
            "MPV_ERROR_UNINITIALIZED" => error::UNINITIALIZED,
            "MPV_ERROR_INVALID_PARAMETER" => error::INVALID_PARAMETER,
            "MPV_ERROR_OPTION_NOT_FOUND" => error::OPTION_NOT_FOUND,
            "MPV_ERROR_OPTION_FORMAT" => error::OPTION_FORMAT,
            "MPV_ERROR_OPTION_ERROR" => error::OPTION_ERROR,
            "MPV_ERROR_PROPERTY_NOT_FOUND" => error::PROPERTY_NOT_FOUND,
            "MPV_ERROR_PROPERTY_FORMAT" => error::PROPERTY_FORMAT,
            "MPV_ERROR_PROPERTY_UNAVAILABLE" => error::PROPERTY_UNAVAILABLE,
            "MPV_ERROR_PROPERTY_ERROR" => error::PROPERTY_ERROR,
            "MPV_ERROR_COMMAND" => error::COMMAND,
            "MPV_ERROR_LOADING_FAILED" => error::LOADING_FAILED,
            "MPV_ERROR_AO_INIT_FAILED" => error::AO_INIT_FAILED,
            "MPV_ERROR_VO_INIT_FAILED" => error::VO_INIT_FAILED,
            "MPV_ERROR_NOTHING_TO_PLAY" => error::NOTHING_TO_PLAY,
            "MPV_ERROR_UNKNOWN_FORMAT" => error::UNKNOWN_FORMAT,
            "MPV_ERROR_UNSUPPORTED" => error::UNSUPPORTED,
            "MPV_ERROR_NOT_IMPLEMENTED" => error::NOT_IMPLEMENTED,
            "MPV_ERROR_GENERIC" => error::GENERIC,
            "MPV_RENDER_PARAM_INVALID" => render_param::INVALID,
            "MPV_RENDER_PARAM_API_TYPE" => render_param::API_TYPE,
            "MPV_RENDER_PARAM_OPENGL_INIT_PARAMS" => render_param::OPENGL_INIT_PARAMS,
            "MPV_RENDER_PARAM_OPENGL_FBO" => render_param::OPENGL_FBO,
            "MPV_RENDER_PARAM_FLIP_Y" => render_param::FLIP_Y,
            "MPV_RENDER_PARAM_DEPTH" => render_param::DEPTH,
            "MPV_RENDER_PARAM_ICC_PROFILE" => render_param::ICC_PROFILE,
            "MPV_RENDER_PARAM_AMBIENT_LIGHT" => render_param::AMBIENT_LIGHT,
            "MPV_RENDER_PARAM_ADVANCED_CONTROL" => render_param::ADVANCED_CONTROL,
            "MPV_RENDER_PARAM_NEXT_FRAME_INFO" => render_param::NEXT_FRAME_INFO,
            "MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME" => render_param::BLOCK_FOR_TARGET_TIME,
            "MPV_RENDER_PARAM_SKIP_RENDERING" => render_param::SKIP_RENDERING,
            "MPV_RENDER_PARAM_SW_SIZE" => render_param::SW_SIZE,
            "MPV_RENDER_PARAM_SW_FORMAT" => render_param::SW_FORMAT,
            "MPV_RENDER_PARAM_SW_STRIDE" => render_param::SW_STRIDE,
            "MPV_RENDER_PARAM_SW_POINTER" => render_param::SW_POINTER,
            "MPV_RENDER_UPDATE_FRAME" => abi::RENDER_UPDATE_FRAME as i32,
        ];
        assert!(
            checked >= 70,
            "expected the full constant set, got {checked}"
        );

        let fixture = fixture();
        assert_eq!(
            fixture["constants"]["MPV_RENDER_API_TYPE_SW"].as_str(),
            Some(abi::RENDER_API_TYPE_SW),
            "the software backend name"
        );
        assert_eq!(
            fixture["client_api_version"].as_u64(),
            Some(u64::from(abi::DEV_CLIENT_API_VERSION)),
            "the dev header's client API version moved: re-verify the render \
             and event bindings, then update DEV_CLIENT_API_VERSION"
        );
    }

    #[test]
    fn primitive_sizes_match_the_c_header() {
        use std::ffi::{c_char, c_int, c_ulong, c_void};

        let fixture = fixture();
        let primitives = fixture["primitives"]
            .as_object()
            .expect("the fixture lists primitive sizes");
        let expect = |name: &str, value: usize| {
            assert_eq!(
                primitives.get(name).and_then(|size| size.as_u64()),
                Some(value as u64),
                "C {name} size"
            );
        };
        expect("char", size_of::<c_char>());
        expect("int", size_of::<c_int>());
        #[cfg(not(target_os = "windows"))]
        expect("unsigned_long", size_of::<c_ulong>());
        #[cfg(target_os = "windows")]
        assert_eq!(size_of::<c_ulong>(), 4, "Windows LLP64 unsigned long size");
        expect("size_t", size_of::<usize>());
        expect("void_ptr", size_of::<*mut c_void>());
        expect("int64_t", size_of::<i64>());
        expect("double", size_of::<f64>());
    }

    #[test]
    fn the_minimum_client_api_version_is_the_spec_floor() {
        assert_eq!(abi::MIN_CLIENT_API_VERSION, (2 << 16) | 2);
        assert!(super::check_client_api_version(abi::MIN_CLIENT_API_VERSION).is_ok());
    }

    #[test]
    fn every_required_symbol_is_namespaced_and_unique() {
        let required = MpvSymbolTable::REQUIRED;
        assert_eq!(required.len(), 31, "the bound symbol set changed");
        for symbol in required {
            assert!(
                symbol.starts_with("mpv_"),
                "{symbol} is not a client or render API symbol"
            );
        }
        let mut sorted = required.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), required.len(), "duplicate symbol names");
        for symbol in [
            "mpv_create",
            "mpv_terminate_destroy",
            "mpv_wait_event",
            "mpv_render_context_create",
            "mpv_render_context_render",
            "mpv_render_context_update",
            "mpv_render_context_free",
        ] {
            assert!(required.contains(&symbol), "{symbol} must be bound");
        }
        // `mpv_render_context_set_flip` does not exist in render.h (0.42):
        // flipping is the FLIP_Y render parameter. Never require it.
        assert!(
            !required.contains(&"mpv_render_context_set_flip"),
            "mpv_render_context_set_flip is not part of render.h (0.42)"
        );
    }
}
