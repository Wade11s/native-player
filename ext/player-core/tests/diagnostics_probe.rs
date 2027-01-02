//! The diagnostics probes against the **real** libmpv (P3.6, issue #30).
//!
//! These are the facts the issue asks Checkup to report, measured on this Mac
//! rather than described: the runtime version strings, zimg and the software
//! pixel format it selects, the filter set, VideoToolbox's own answer, the
//! library search, and a real decode of the committed one-second clip. Every
//! one prints what it measured, so `cargo test -- --nocapture` is the evidence
//! in `docs/spike/p3.6-diagnostics-verification.md`.
//!
//! Safety, because this runs on the owner's Mac:
//!
//! - every handle is created with `vo=null`, `ao=null`, `mute=yes`, `config=no`
//!   and `load-scripts=no`: nothing audible, no window, no `mpv.conf`;
//! - the probes open and close **their own** handles inside the production
//!   functions; no test calls the global engine's shutdown or touches a
//!   playback session;
//! - the suite self-skips when libmpv is missing (GitHub's `macos-15` runners
//!   have neither libmpv nor ffmpeg) and fails **loudly** when a Homebrew
//!   libmpv is installed but will not load — that is a real defect, never a
//!   reason to skip;
//! - the clip is the committed fixture, so no `ffmpeg` is needed at test time.

use std::path::Path;

use player_core::diagnostics::checkup::CheckStatus;
use player_core::diagnostics::probe::{
    FOURCC_H264, FOURCC_HEVC, SELF_CHECK_TIMEOUT, app_info, default_self_check_clip,
    filters_check, library_check, library_probe, run_self_check, runtime_check, runtime_probe,
    videotoolbox_check, videotoolbox_support,
};
use player_core::ffi::{
    HOMEBREW_APPLE_SILICON, HOMEBREW_INTEL, LibLoadError, LoadedLibmpv, bundle_dylib_path,
    env_override_path,
};
use player_core::render::pixels::software_format;

/// Load libmpv, or report that this machine simply has none.
///
/// The shape is the repo's canonical one (`tests/bookmarks_real_session.rs`):
/// a default installation that will not load is a **panic**, an explicit
/// override that will not load is a **panic** (never silently skipped), and
/// only a genuinely missing library skips.
fn libmpv_available(test_name: &str) -> bool {
    match LoadedLibmpv::load() {
        Ok(_) => true,
        Err(error) => {
            let default_installed = [HOMEBREW_APPLE_SILICON, HOMEBREW_INTEL]
                .iter()
                .any(|path| Path::new(path).exists())
                || bundle_dylib_path().is_some_and(|path| path.exists());
            if default_installed && env_override_path().is_none() {
                panic!("{test_name}: libmpv is installed but failed to load: {error}");
            }
            if env_override_path().is_some() {
                panic!(
                    "{test_name}: NATIVEPLAYER_LIBMPV is set but libmpv did not load: {error}"
                );
            }
            assert!(
                matches!(error, LibLoadError::LibraryNotFound { .. }),
                "{test_name}: unexpected load failure: {error:?}"
            );
            eprintln!(
                "SKIP {test_name}: libmpv unavailable ({}): {error}",
                error.problem_kind()
            );
            false
        }
    }
}

#[test]
fn the_probe_reports_the_real_runtime_and_a_zimg_format_the_renderer_agrees_with() {
    let test = "the_probe_reports_the_real_runtime_and_a_zimg_format_the_renderer_agrees_with";
    if !libmpv_available(test) {
        return;
    }
    let library = LoadedLibmpv::load().expect("the library loaded above");
    let probe = runtime_probe(&library).expect("one silent handle answers");

    println!("=== runtime: {}", runtime_check(&probe).summary);
    println!("    has_zimg: {}", probe.has_zimg);
    println!("    software_format: {}", probe.software_format);
    println!("    filters: {}", probe.filters.len());
    println!("    demuxers: {}", probe.demuxers.len());
    println!(
        "    gpu_contexts: {}",
        probe.gpu_contexts.join(", ")
    );
    println!(
        "    unavailable deinterlace modes: [{}]",
        probe.unavailable_deinterlace.join(", ")
    );

    assert!(
        probe.mpv_version.contains("mpv"),
        "the real mpv version: {:?}",
        probe.mpv_version
    );
    assert!(
        !probe.ffmpeg_version.is_empty(),
        "`ffmpeg-version` is a real property: {:?}",
        probe.ffmpeg_version
    );
    assert_eq!(probe.client_api, library.client_api_string());
    assert_eq!(probe.library_path, library.path());

    // The checkup's format answer is the renderer's own rule, not a copy of it.
    assert_eq!(probe.software_format, software_format(probe.has_zimg));
    assert!(
        probe.software_format == "bgra" || probe.software_format == "bgr0",
        "the software render format: {}",
        probe.software_format
    );

    // The filters the app actually asks mpv for (avparams and deinterlace).
    for filter in ["hflip", "vflip", "transpose", "firequalizer", "volume"] {
        assert!(
            probe.filters.iter().any(|name| name == filter),
            "`{filter}` is listed on this build: {} filters",
            probe.filters.len()
        );
    }
    assert!(
        probe.demuxers.iter().any(|name| name == "mp4"),
        "the mp4 demuxer is listed"
    );
    assert!(
        probe.demuxers.iter().any(|name| name == "srt"),
        "the srt demuxer is listed"
    );
    assert_eq!(
        runtime_check(&probe).status,
        CheckStatus::Passed,
        "the runtime row passes on a working libmpv"
    );

    let filters = filters_check(&probe);
    println!("=== filters row: [{}] {}", filters.status.as_str(), filters.summary);
    if !filters.hint.is_empty() {
        for line in filters.hint.lines() {
            println!("    hint: {line}");
        }
    }
}

#[test]
fn the_real_self_check_decodes_the_committed_clip() {
    let test = "the_real_self_check_decodes_the_committed_clip";
    if !libmpv_available(test) {
        return;
    }

    let clip = default_self_check_clip();
    assert!(clip.is_file(), "the committed clip is there: {}", clip.display());
    let size = std::fs::metadata(&clip).expect("the clip's size").len();
    assert!(size > 0 && size < 204_800, "the clip is under 200 KB: {size}");

    let run = run_self_check(Some(&clip), SELF_CHECK_TIMEOUT);
    println!(
        "=== self-check: [{}] {}",
        run.result.status.as_str(),
        run.result.summary
    );
    println!(
        "    frames {} · position {:.3}s of {:.3}s · audio {} · {} ms",
        run.frames, run.position_seconds, run.duration_seconds, run.has_audio, run.elapsed_ms
    );

    assert_eq!(
        run.result.status,
        CheckStatus::Passed,
        "the real decode passes: {} ({:?})",
        run.result.summary,
        run.error
    );
    assert!(run.frames > 0, "frames were decoded: {}", run.frames);
    assert!(run.has_audio, "the sound decoded too (`audio-params` answered)");
    assert!(
        run.position_seconds > 0.0,
        "the position advanced: {}",
        run.position_seconds
    );
    assert!(
        run.duration_seconds >= 0.9,
        "the clip is one second: {}",
        run.duration_seconds
    );
    assert!(run.elapsed_ms < SELF_CHECK_TIMEOUT.as_millis());
    assert!(
        run.result.summary.contains("frames") && run.result.summary.contains(" ms)"),
        "the summary carries the numbers: {}",
        run.result.summary
    );
}

#[test]
fn videotoolbox_answers_for_this_mac_and_agrees_with_the_documented_fourcc() {
    // No libmpv needed: `VTIsHardwareDecodeSupported` is a system framework
    // call, present on every macOS runner.
    assert_eq!(FOURCC_H264, 0x6176_6331);
    assert_eq!(FOURCC_HEVC, 0x6876_6331);

    let support = videotoolbox_support();
    println!(
        "=== VideoToolbox: H.264 {} · HEVC {} (arch {})",
        support.h264,
        support.hevc,
        std::env::consts::ARCH
    );

    let row = videotoolbox_check(&support, None);
    println!("=== VideoToolbox row: [{}] {}", row.status.as_str(), row.summary);
    assert!(row.summary.contains("H.264"), "{}", row.summary);
    assert!(row.summary.contains("HEVC"), "{}", row.summary);

    // Apple Silicon macOS decodes both; other platforms / VMs may not.
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    assert!(support.h264, "H.264 hardware decode on Apple Silicon");
}

#[test]
fn the_library_probe_names_the_rule_that_resolved_the_dylib() {
    let test = "the_library_probe_names_the_rule_that_resolved_the_dylib";
    if !libmpv_available(test) {
        return;
    }
    let probe = library_probe(None);
    let loaded = probe.loaded.as_ref().expect("libmpv loaded above");
    println!(
        "=== library: {} (client API {}) resolved via {}",
        loaded.path, loaded.client_api, loaded.source
    );
    for candidate in &probe.candidates {
        println!(
            "    candidate: {:<40} {:<36} exists={} explicit={}",
            candidate.source, candidate.path, candidate.exists, candidate.explicit
        );
    }

    assert!(!loaded.path.is_empty());
    assert!(
        [
            "explicit override (NATIVEPLAYER_LIBMPV)",
            "app bundle Contents/Frameworks",
            "app directory",
            "app lib directory",
            "app directory (mpv-2.dll)",
            "Homebrew (Apple Silicon)",
            "Homebrew (Intel) or MacPorts",
            "loader default search path",
            "loader default search path (unversioned)",
            "loader default search path (mpv-2.dll)",
        ]
        .contains(&loaded.source.as_str()),
        "the loader's own source string: {:?}",
        loaded.source
    );
    assert_eq!(library_check(&probe).status, CheckStatus::Passed);
}

#[test]
fn the_app_probe_names_this_mac() {
    // No libmpv needed: `sysctl` and the crate version.
    let info = app_info();
    println!(
        "=== app: {} on {} {} ({})",
        info.app_version, info.os_version, info.cpu_brand, info.arch
    );
    assert_eq!(info.arch, std::env::consts::ARCH);
    #[cfg(target_os = "macos")]
    {
        assert!(info.os_version.starts_with("macOS "), "{}", info.os_version);
        assert_ne!(info.cpu_brand, "unknown", "the CPU brand string on a Mac");
    }
    #[cfg(not(target_os = "macos"))]
    assert!(!info.os_version.is_empty());
    assert!(!info.nsh_version.is_empty());
}
