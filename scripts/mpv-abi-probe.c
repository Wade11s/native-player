
/* libmpv C ABI probe: prints the ground truth our Rust #[repr(C)] bindings
 * are checked against (ext/player-core/tests/fixtures/mpv_abi_layout.json).
 *
 * Build and run through scripts/verify_mpv_ffi_layout.sh; requires an mpv
 * development header set (e.g. Homebrew mpv) and is never run under
 * `cargo test` — the committed JSON is what CI verifies, so CI needs neither
 * Homebrew nor the headers.
 */
#include <stdio.h>
#include <stddef.h>
#include <stdint.h>
#include <mpv/client.h>
#include <mpv/render.h>

#define SZ(t) printf("struct\t%s\tsize\t%zu\talign\t%zu\n", #t, sizeof(t), _Alignof(t))
#define OFF(t, f) printf("struct\t%s\toffset\t%s\t%zu\n", #t, #f, offsetof(t, f))
#define CONST(n) printf("const\t%s\t%ld\n", #n, (long)(n))

int main(void) {
    SZ(mpv_event);
    OFF(mpv_event, event_id); OFF(mpv_event, error);
    OFF(mpv_event, reply_userdata); OFF(mpv_event, data);

    SZ(mpv_event_property);
    OFF(mpv_event_property, name); OFF(mpv_event_property, format); OFF(mpv_event_property, data);

    SZ(mpv_event_end_file);
    OFF(mpv_event_end_file, reason); OFF(mpv_event_end_file, error);
    OFF(mpv_event_end_file, playlist_entry_id); OFF(mpv_event_end_file, playlist_insert_id);
    OFF(mpv_event_end_file, playlist_insert_num_entries);

    SZ(mpv_event_start_file); OFF(mpv_event_start_file, playlist_entry_id);
    SZ(mpv_event_command); OFF(mpv_event_command, result);
    SZ(mpv_event_log_message);
    OFF(mpv_event_log_message, prefix); OFF(mpv_event_log_message, level);
    OFF(mpv_event_log_message, text); OFF(mpv_event_log_message, log_level);
    SZ(mpv_event_hook); OFF(mpv_event_hook, name); OFF(mpv_event_hook, id);
    SZ(mpv_event_client_message);
    OFF(mpv_event_client_message, num_args); OFF(mpv_event_client_message, args);

    SZ(mpv_node); OFF(mpv_node, u); OFF(mpv_node, format);
    SZ(mpv_node_list); OFF(mpv_node_list, num); OFF(mpv_node_list, values);
    OFF(mpv_node_list, keys);
    SZ(mpv_byte_array); OFF(mpv_byte_array, data); OFF(mpv_byte_array, size);

    SZ(mpv_render_param); OFF(mpv_render_param, type); OFF(mpv_render_param, data);
    SZ(mpv_render_frame_info); OFF(mpv_render_frame_info, flags);
    OFF(mpv_render_frame_info, target_time);

    CONST(MPV_CLIENT_API_VERSION);
    CONST(MPV_FORMAT_NONE); CONST(MPV_FORMAT_STRING); CONST(MPV_FORMAT_OSD_STRING);
    CONST(MPV_FORMAT_FLAG); CONST(MPV_FORMAT_INT64); CONST(MPV_FORMAT_DOUBLE);
    CONST(MPV_FORMAT_NODE); CONST(MPV_FORMAT_NODE_ARRAY); CONST(MPV_FORMAT_NODE_MAP);
    CONST(MPV_FORMAT_BYTE_ARRAY);
    CONST(MPV_EVENT_NONE); CONST(MPV_EVENT_SHUTDOWN); CONST(MPV_EVENT_LOG_MESSAGE);
    CONST(MPV_EVENT_GET_PROPERTY_REPLY); CONST(MPV_EVENT_SET_PROPERTY_REPLY);
    CONST(MPV_EVENT_COMMAND_REPLY); CONST(MPV_EVENT_START_FILE); CONST(MPV_EVENT_END_FILE);
    CONST(MPV_EVENT_FILE_LOADED); CONST(MPV_EVENT_CLIENT_MESSAGE);
    CONST(MPV_EVENT_VIDEO_RECONFIG); CONST(MPV_EVENT_AUDIO_RECONFIG);
    CONST(MPV_EVENT_SEEK); CONST(MPV_EVENT_PLAYBACK_RESTART);
    CONST(MPV_EVENT_PROPERTY_CHANGE); CONST(MPV_EVENT_QUEUE_OVERFLOW); CONST(MPV_EVENT_HOOK);
    CONST(MPV_END_FILE_REASON_EOF); CONST(MPV_END_FILE_REASON_STOP);
    CONST(MPV_END_FILE_REASON_QUIT); CONST(MPV_END_FILE_REASON_ERROR);
    CONST(MPV_END_FILE_REASON_REDIRECT);
    CONST(MPV_ERROR_SUCCESS); CONST(MPV_ERROR_EVENT_QUEUE_FULL); CONST(MPV_ERROR_NOMEM);
    CONST(MPV_ERROR_UNINITIALIZED); CONST(MPV_ERROR_INVALID_PARAMETER);
    CONST(MPV_ERROR_OPTION_NOT_FOUND); CONST(MPV_ERROR_OPTION_FORMAT);
    CONST(MPV_ERROR_OPTION_ERROR); CONST(MPV_ERROR_PROPERTY_NOT_FOUND);
    CONST(MPV_ERROR_PROPERTY_FORMAT); CONST(MPV_ERROR_PROPERTY_UNAVAILABLE);
    CONST(MPV_ERROR_PROPERTY_ERROR); CONST(MPV_ERROR_COMMAND);
    CONST(MPV_ERROR_LOADING_FAILED); CONST(MPV_ERROR_AO_INIT_FAILED);
    CONST(MPV_ERROR_VO_INIT_FAILED); CONST(MPV_ERROR_NOTHING_TO_PLAY);
    CONST(MPV_ERROR_UNKNOWN_FORMAT); CONST(MPV_ERROR_UNSUPPORTED);
    CONST(MPV_ERROR_NOT_IMPLEMENTED); CONST(MPV_ERROR_GENERIC);
    CONST(MPV_RENDER_PARAM_INVALID); CONST(MPV_RENDER_PARAM_API_TYPE);
    CONST(MPV_RENDER_PARAM_OPENGL_INIT_PARAMS); CONST(MPV_RENDER_PARAM_OPENGL_FBO);
    CONST(MPV_RENDER_PARAM_FLIP_Y); CONST(MPV_RENDER_PARAM_DEPTH);
    CONST(MPV_RENDER_PARAM_ICC_PROFILE); CONST(MPV_RENDER_PARAM_AMBIENT_LIGHT);
    CONST(MPV_RENDER_PARAM_ADVANCED_CONTROL); CONST(MPV_RENDER_PARAM_NEXT_FRAME_INFO);
    CONST(MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME); CONST(MPV_RENDER_PARAM_SKIP_RENDERING);
    CONST(MPV_RENDER_PARAM_SW_SIZE); CONST(MPV_RENDER_PARAM_SW_FORMAT);
    CONST(MPV_RENDER_PARAM_SW_STRIDE); CONST(MPV_RENDER_PARAM_SW_POINTER);
    CONST(MPV_RENDER_UPDATE_FRAME);
    printf("const\tMPV_RENDER_API_TYPE_SW\t%s\n", MPV_RENDER_API_TYPE_SW);

    printf("primitive\tchar\t%zu\n", sizeof(char));
    printf("primitive\tshort\t%zu\n", sizeof(short));
    printf("primitive\tint\t%zu\n", sizeof(int));
    printf("primitive\tunsigned_long\t%zu\n", sizeof(unsigned long));
    printf("primitive\tsize_t\t%zu\n", sizeof(size_t));
    printf("primitive\tvoid_ptr\t%zu\n", sizeof(void *));
    printf("primitive\tint64_t\t%zu\n", sizeof(int64_t));
    printf("primitive\tdouble\t%zu\n", sizeof(double));
    return 0;
}
