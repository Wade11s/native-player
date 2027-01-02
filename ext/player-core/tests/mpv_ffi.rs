//! End-to-end tests of the dynamically loaded libmpv layer.
//!
//! These tests exercise the **real** libmpv when one is installed (the dev
//! Mac has Homebrew mpv at `/opt/homebrew/lib/libmpv.2.dylib`) and self-skip
//! cleanly when none is — GitHub's `macos-15` runners have no Homebrew mpv,
//! and CI must stay green there (AGENTS.md §4.1, SPEC §7.1).
//!
//! Every handle here is created with `ao=null`: nothing in this file can make
//! a sound. Playback handles in the app must **not** do that (SPEC §7.2) —
//! these are throwaway probe handles.
//!
//! No test mutates process-global environment variables: the override is
//! passed as an argument, so tests never race each other under the parallel
//! test harness.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use player_core::ffi::{
    self, HOMEBREW_APPLE_SILICON, HOMEBREW_INTEL, LibLoadError, LoadedLibmpv, MpvEventSnapshot,
    MpvHandle, RenderParams, abi, bundle_dylib_path, env_override_path,
};

/// How long an event-wait loop may run before the test fails.
const EVENT_TIMEOUT: Duration = Duration::from_secs(20);

/// Load libmpv, or skip the test when this machine simply has none.
///
/// A machine that *does* have a default candidate installed must not silently
/// skip: a load failure there is a real defect, so it panics.
fn load_or_skip(test_name: &str) -> Option<LoadedLibmpv> {
    match LoadedLibmpv::load() {
        Ok(library) => Some(library),
        Err(error) => {
            let default_installed = [HOMEBREW_APPLE_SILICON, HOMEBREW_INTEL]
                .iter()
                .any(|path| Path::new(path).exists())
                || bundle_dylib_path().is_some_and(|path| path.exists());
            let overridden = env_override_path().is_some();
            if default_installed && !overridden {
                panic!("{test_name}: libmpv is installed but failed to load: {error}");
            }
            // Structured, non-fatal, and reported: the whole point of the
            // error taxonomy (SPEC §7.1).
            assert!(
                matches!(
                    error,
                    LibLoadError::LibraryNotFound { .. } | LibLoadError::LibraryLoadFailed { .. }
                ),
                "{test_name}: unexpected load failure: {error:?}"
            );
            assert!(!error.to_string().is_empty());
            eprintln!(
                "SKIP {test_name}: libmpv unavailable ({}): {error}",
                error.problem_kind()
            );
            None
        }
    }
}

/// A fresh, empty scratch directory owned by this test binary.
fn scratch_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("np-mpv-ffi-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create the scratch directory");
    dir
}

/// Write a short, silent-friendly PCM WAV (mono 16-bit, 8 kHz sine).
///
/// Generated in Rust rather than by `ffmpeg` so the test needs no external
/// tool. `ao=null` on the handle guarantees nothing is ever audible.
fn write_test_wav(path: &Path) {
    const SAMPLE_RATE: u32 = 8_000;
    // Long enough that even unthrottled null audio output cannot reach EOF
    // during test assertions (short clips reaching EOF drop duration).
    const SECONDS: f64 = 2.0;
    let samples = (SAMPLE_RATE as f64 * SECONDS) as u32;
    let data_len = samples * 2;
    let mut bytes = Vec::with_capacity(44 + data_len as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
    bytes.extend_from_slice(&1u16.to_le_bytes()); // mono
    bytes.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    bytes.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes()); // byte rate
    bytes.extend_from_slice(&2u16.to_le_bytes()); // block align
    bytes.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for index in 0..samples {
        let t = index as f64 / SAMPLE_RATE as f64;
        let value = (t * 440.0 * std::f64::consts::TAU).sin() * 0.2;
        bytes.extend_from_slice(&((value * f64::from(i16::MAX)) as i16).to_le_bytes());
    }
    let mut file = std::fs::File::create(path).expect("create the test wav");
    file.write_all(&bytes).expect("write the test wav");
}

/// Wait for the first event matching `predicate`, collecting names for the
/// failure message.
fn wait_for_event(
    handle: &MpvHandle,
    description: &str,
    mut predicate: impl FnMut(&MpvEventSnapshot) -> bool,
) -> MpvEventSnapshot {
    let deadline = Instant::now() + EVENT_TIMEOUT;
    let mut seen = Vec::new();
    while Instant::now() < deadline {
        let event = handle.wait_event(0.05);
        if predicate(&event) {
            return event;
        }
        if event.id() != abi::event::NONE {
            seen.push(format!("{}({})", event.name(), event.reply_userdata()));
        }
    }
    panic!("{description}: timed out; saw events [{}]", seen.join(", "));
}

#[test]
fn loads_libmpv_and_reports_versions() {
    let Some(library) = load_or_skip("loads_libmpv_and_reports_versions") else {
        return;
    };
    assert!(
        library.client_api_version() >= abi::MIN_CLIENT_API_VERSION,
        "client API {} is below the required floor",
        library.client_api_string()
    );
    if cfg!(target_os = "macos") && library.source().to_ascii_lowercase().contains("homebrew") {
        assert_eq!(
            library.client_api_version(),
            abi::DEV_CLIENT_API_VERSION,
            "the development baseline is Homebrew mpv 0.42 (client API 2.6); \
             update docs/SPEC.md §3.1 when the baseline moves"
        );
    }
    assert!(!library.path().is_empty());
    assert!(!library.source().is_empty());

    let version = library
        .runtime_version()
        .expect("mpv-version is available on an initialized handle");
    assert!(
        version.contains("mpv"),
        "unexpected mpv version string: {version:?}"
    );

    // Symbol-table level checks that need a live library.
    assert_eq!(player_core::ffi::MpvSymbolTable::REQUIRED.len(), 31);
    assert_eq!(library.event_name(abi::event::FILE_LOADED), "file-loaded");
    let message = library.error(abi::error::OPTION_NOT_FOUND);
    assert_eq!(message.code, abi::error::OPTION_NOT_FOUND);
    assert!(!message.message.is_empty());
}

#[test]
fn create_and_destroy_fifty_handles_cleanly() {
    let Some(library) = load_or_skip("create_and_destroy_fifty_handles_cleanly") else {
        return;
    };
    for iteration in 0..50 {
        let handle = library
            .create_silent_probe_handle()
            .unwrap_or_else(|error| panic!("iteration {iteration}: create failed: {error}"));
        assert!(handle.is_initialized());
        assert!(handle.library_path().ends_with(".dylib") || !handle.library_path().is_empty());
        if iteration % 2 == 0 {
            // Explicit terminate path.
            handle.terminate_destroy();
        } else {
            // Implicit `Drop` → `mpv_destroy` path.
            drop(handle);
        }
    }
}

#[test]
fn async_command_reply_and_property_observation_round_trip() {
    let Some(library) = load_or_skip("async_command_reply_and_property_observation_round_trip")
    else {
        return;
    };
    let dir = scratch_dir("async-command");
    let wav = dir.join("tone.wav");
    write_test_wav(&wav);

    // `vo=null` keeps the throwaway handle from creating a video output;
    // `ao=null` guarantees silence.
    let handle = library
        .create_silent_probe_handle()
        .expect("create the silent probe handle");
    // Load paused: `ao=null` otherwise drains audio as fast as possible and a
    // short file hits EOF (unloading duration) before assertions run.
    handle
        .set_property_flag("pause", true)
        .expect("pause before loading silent test clip");

    // 1. An async command answers with a COMMAND_REPLY carrying its id.
    const LOAD_REPLY: u64 = 7;
    handle
        .command_async(
            LOAD_REPLY,
            &["loadfile", &wav.display().to_string(), "replace"],
        )
        .expect("queue loadfile");
    let reply = wait_for_event(&handle, "COMMAND_REPLY", |event| {
        event.id() == abi::event::COMMAND_REPLY && event.is_reply_to(LOAD_REPLY)
    });
    assert_eq!(reply.error(), 0, "loadfile failed: {reply:?}");
    assert_eq!(reply.name(), "command-reply");

    // 2. The file loads and reports real media information.
    let loaded = wait_for_event(&handle, "FILE_LOADED", |event| {
        event.id() == abi::event::FILE_LOADED
    });
    assert_eq!(loaded.name(), "file-loaded");
    let start = loaded
        .start_file()
        .map(|start| start.playlist_entry_id)
        .unwrap_or_default();
    // Demuxer duration metadata can take a moment to populate after load;
    // because the file is paused it never reaches EOF, so polling to deadline
    // is deterministic.
    let duration_deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let result = handle.get_property_f64("duration");
        if matches!(&result, Ok(value) if *value > 0.0) {
            break;
        }
        assert!(
            Instant::now() < duration_deadline,
            "a loaded wave file reports a duration; last result: {result:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = start;

    // 3. `track-list` is a node array: the structure the session layer reads
    //    (SPEC §7.2). This also exercises the node guard's free path.
    let track_list = handle
        .get_property_node("track-list")
        .expect("track-list is a node property");
    let list = track_list
        .view()
        .as_list()
        .expect("track-list is a NODE_ARRAY or NODE_MAP");
    assert!(list.len() >= 1, "the test wav has one audio track");
    let first = list.value(0).expect("the first track");
    assert!(first.get("type").and_then(|value| value.as_str()).is_some());

    // 4. Observing a property delivers PROPERTY_CHANGE with the request id.
    const PAUSE_REPLY: u64 = 11;
    handle
        .observe_property(PAUSE_REPLY, "pause", abi::format::FLAG)
        .expect("observe pause");
    handle
        .set_property_flag("pause", true)
        .expect("pause the handle");
    let change = wait_for_event(&handle, "PROPERTY_CHANGE(pause)", |event| {
        event.id() == abi::event::PROPERTY_CHANGE && event.is_reply_to(PAUSE_REPLY)
    });
    let property = change.property().expect("a property payload");
    assert_eq!(property.name, "pause");
    assert_eq!(property.format, abi::format::FLAG);
    // SAFETY: the payload is valid until the next `wait_event`, and no other
    // call happens between the wait above and this read.
    let paused = unsafe { *property.data.cast::<std::ffi::c_int>() };
    assert_eq!(paused, 1, "pause was set to true");

    handle.unobserve_property(PAUSE_REPLY).expect("unobserve");

    // 5. A missing option is a structured error, never a crash.
    let error = handle
        .set_option_string("definitely-not-an-mpv-option", "1")
        .expect_err("unknown options fail");
    assert_eq!(error.code, abi::error::OPTION_NOT_FOUND);
    assert!(error.is_unavailable() || error.code == abi::error::OPTION_NOT_FOUND);

    handle.terminate_destroy();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_software_render_path_creates_renders_and_frees() {
    let Some(library) = load_or_skip("the_software_render_path_creates_renders_and_frees") else {
        return;
    };
    let handle = library
        .create_silent_probe_handle()
        .expect("create the silent probe handle");

    let mut create_params = RenderParams::new();
    create_params.push_api_type(abi::RENDER_API_TYPE_SW);
    let mut context = ffi::MpvRenderContext::create(&handle, &mut create_params)
        .expect("the software render backend is built in");

    assert_eq!(
        context.update(),
        0,
        "no frame is queued before a file is loaded"
    );

    // 1001 pixels is deliberately odd: the renderer must accept a stride
    // that is not just `width * 4` (SPEC §7.4 alignment rules).
    const WIDTH: i32 = 1001;
    const HEIGHT: i32 = 240;
    const STRIDE: usize = 4096; // multiple of 64 and of 256 (wgpu row alignment)
    let mut buffer = vec![0u8; STRIDE * HEIGHT as usize];
    assert_eq!(buffer.as_ptr() as usize % 64, 0, "Vec<u8> is 64 aligned");

    let mut render_params = RenderParams::new();
    render_params.push_sw_size(WIDTH, HEIGHT);
    render_params.push_sw_format("bgr0");
    render_params.push_sw_stride(STRIDE);
    // SAFETY: `buffer` outlives the render call and holds stride * height
    // bytes.
    unsafe { render_params.push_sw_pointer(buffer.as_mut_ptr()) };
    render_params.push_block_for_target_time(false);
    render_params.push_skip_rendering(true);

    context
        .render(&mut render_params)
        .expect("skipping a render still succeeds with no video");
    context.report_swap();

    // The context borrows the handle, so dropping it here proves the
    // tear-down order compiles: render context freed before the core.
    drop(context);
    handle.terminate_destroy();
}

#[test]
fn an_unusable_override_is_a_structured_error() {
    // No environment mutation: the override is an argument, so this cannot
    // race another test.
    let error = LoadedLibmpv::load_with_override(Some(Path::new(
        "/nonexistent/nativeplayer/libmpv.2.dylib",
    )))
    .expect_err("a nonexistent override must fail");
    assert_eq!(error.problem_kind(), "missing");
    assert_eq!(error.attempts().len(), 1);
    assert!(error.to_string().contains("libmpv.2.dylib"));

    // The `LoadedLibmpv` value is not constructed, so no dylib leaked.
    let _ = LibLoadError::SymbolMissing {
        name: "mpv_create".to_owned(),
    };
}
