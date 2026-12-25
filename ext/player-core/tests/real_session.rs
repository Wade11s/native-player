//! The real libmpv adapter, end to end: load, duration, position, seek, close.
//!
//! These tests exercise the **real** libmpv when one is installed (the dev
//! Mac has Homebrew mpv) and self-skip cleanly when none is (GitHub's macOS
//! runners have no Homebrew mpv, and CI must stay green there — AGENTS.md
//! §4.1). A machine that *has* libmpv but cannot load it fails loudly: that is
//! a real defect, not a skip.
//!
//! **Nothing here can make a sound.** Every handle is created with `ao=null`
//! (`RealMpvBackend::open_with_options`), every session starts paused, and the
//! upstream default the session applies is muted. The test media is a 2 s PCM
//! WAV generated in Rust, so no `ffmpeg` and no committed video file is
//! needed.
//!
//! The discipline under test is the session's, not libmpv's: one event thread
//! per handle, one command lock with `is_closing` checked inside it, and a
//! teardown that returns quickly (SPEC §7.3).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use player_core::engine::{
    DirtyNotifier, MediaSource, MpvBackend, PlaybackState, PlayerSession, RealMpvBackend,
    SessionStatus,
};
use player_core::ffi::{
    self, HOMEBREW_APPLE_SILICON, HOMEBREW_INTEL, LibLoadError, LoadedLibmpv, bundle_dylib_path,
    env_override_path,
};

/// How long a load or a seek may take before the test fails.
const EVENT_TIMEOUT: Duration = Duration::from_secs(20);

/// Load libmpv, or report that this machine simply has none.
fn libmpv_available(test_name: &str) -> bool {
    match LoadedLibmpv::load() {
        Ok(_) => true,
        Err(error) => {
            let default_installed = [HOMEBREW_APPLE_SILICON, HOMEBREW_INTEL]
                .iter()
                .any(|path| Path::new(path).exists())
                || bundle_dylib_path().is_some_and(|path| path.exists());
            if default_installed && !env_override_path().is_some() {
                panic!("{test_name}: libmpv is installed but failed to load: {error}");
            }
            assert!(
                matches!(
                    error,
                    LibLoadError::LibraryNotFound { .. } | LibLoadError::LibraryLoadFailed { .. }
                ),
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

/// A fresh scratch directory owned by this test binary.
fn scratch_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("np-session-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create the scratch directory");
    dir
}

/// A short, silent-friendly PCM WAV (mono 16-bit, 8 kHz), generated in Rust so
/// the test needs no external tool.
fn write_test_wav(path: &Path) {
    const SAMPLE_RATE: u32 = 8_000;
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
    bytes.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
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

/// A counting notifier: proves the session announced its state changes.
fn counting_notifier() -> (Arc<AtomicUsize>, DirtyNotifier) {
    let counter = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&counter);
    let notifier: DirtyNotifier = Arc::new(move || {
        seen.fetch_add(1, Ordering::SeqCst);
    });
    (counter, notifier)
}

/// A session on a silent real backend, plus its media path.
fn silent_session(dir: &Path) -> (Arc<PlayerSession>, Arc<RealMpvBackend>, Arc<AtomicUsize>) {
    let media = dir.join("clip.wav");
    write_test_wav(&media);
    let source = MediaSource::local(media.to_string_lossy().to_string()).expect("a local source");
    let backend = RealMpvBackend::open_with_options(&source, &[("ao", "null")])
        .expect("the real backend");
    let (dirty, notifier) = counting_notifier();
    let session = PlayerSession::open(
        "real-session".to_owned(),
        source,
        Arc::clone(&backend) as Arc<dyn MpvBackend>,
        notifier,
        false,
    )
    .expect("open the session");
    (session, backend, dirty)
}

/// Poll `predicate` until it holds or the timeout expires.
fn wait_until(description: &str, mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + EVENT_TIMEOUT;
    while Instant::now() < deadline {
        if predicate() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out after {EVENT_TIMEOUT:?} waiting for {description}");
}

#[test]
fn a_real_file_loads_reports_its_duration_and_closes_without_hanging() {
    if !libmpv_available("a_real_file_loads_reports_its_duration_and_closes_without_hanging") {
        return;
    }
    let dir = scratch_dir("load");
    let (session, backend, dirty) = silent_session(&dir);

    // Loading: the spinner state, then a decoded file.
    assert_eq!(session.snapshot().status, SessionStatus::Loading);
    wait_until("the file to load", || {
        session.snapshot().status == SessionStatus::Ready
    });
    // The backend initializes with `pause=yes`, so libmpv itself reports the
    // paused state: the session reflects the player, not a wish. The report is
    // an observed-property event, so wait for it instead of racing
    // `file-loaded` (mpv may deliver the initial observation after it).
    wait_until("the paused state", || {
        session.snapshot().playback == PlaybackState::Paused
    });
    let snapshot = session.snapshot();
    assert_eq!(snapshot.playback, PlaybackState::Paused, "loaded paused");
    assert!(snapshot.error.is_none(), "{:?}", snapshot.error);
    wait_until("the duration", || session.snapshot().duration_ms > 0);
    let duration = session.snapshot().duration_ms;
    assert!(
        (1_500..=2_500).contains(&duration),
        "the 2 s WAV reported {duration} ms"
    );
    assert!(dirty.load(Ordering::SeqCst) > 0, "the session announced changes");
    // Paused at the start: nothing has advanced the position yet.
    assert!(session.snapshot().position_ms < 500);

    let started = Instant::now();
    session.close();
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(5),
        "closing a paused session took {elapsed:?}"
    );
    assert!(session.is_closing());
    assert!(!backend.is_alive(), "the backend is dead after a close");
    assert!(session.play().is_err(), "a closed session takes no commands");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn playing_publishing_and_seeking_work_on_the_real_core() {
    if !libmpv_available("playing_publishing_and_seeking_work_on_the_real_core") {
        return;
    }
    let dir = scratch_dir("play");
    let (session, backend, _dirty) = silent_session(&dir);
    wait_until("the file to load", || {
        session.snapshot().status == SessionStatus::Ready
    });

    // `ao=null` and the session's muted default: audible output is impossible.
    session.play().expect("play");
    wait_until("playback to start", || {
        session.snapshot().playback == PlaybackState::Playing
            && session.snapshot().position_ms > 0
    });
    let advanced = session.snapshot().position_ms;
    assert!(advanced > 0, "the position advances while playing");

    // An exact seek lands near its target (the WAV has a single stream, so the
    // landing is tight).
    session.seek_absolute_ms(1_000, true).expect("seek");
    wait_until("the seek to report", || {
        let position = session.live_position_ms();
        (800..=1_400).contains(&position)
    });

    session.pause().expect("pause");
    wait_until("the pause", || {
        session.snapshot().playback == PlaybackState::Paused
    });
    // A report from the seek can still land right after the pause; let the
    // event stream settle, then prove the position is frozen.
    std::thread::sleep(Duration::from_millis(300));
    let frozen = session.live_position_ms();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        session.live_position_ms(),
        frozen,
        "a paused position does not move"
    );

    // A reload bumps the generation: the new load starts from the beginning.
    session.reload().expect("reload");
    assert_eq!(session.generation(), 2);
    wait_until("the reload", || {
        session.snapshot().status == SessionStatus::Ready
    });
    assert!(session.live_position_ms() < 500);

    let started = Instant::now();
    session.close();
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "a playing session must close within the 5 s abandon rule"
    );
    assert!(!backend.is_alive());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_handle_contract_raises_mpvs_volume_ceiling_and_matches_upstream() {
    if !libmpv_available("the_handle_contract_raises_mpvs_volume_ceiling_and_matches_upstream") {
        return;
    }
    let dir = scratch_dir("options");
    let media = dir.join("clip.wav");
    write_test_wav(&media);

    // Exactly the option set the adapter initializes a playback handle with.
    let library = LoadedLibmpv::load().expect("libmpv");
    let options = player_core::engine::pre_init_options(&[("ao", "null"), ("vo", "null")]);
    let pairs: Vec<(&str, &str)> = options
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let handle = library
        .create_initialized_handle(pairs)
        .expect("initialize the handle");

    // H-1: without this mpv's own default of 130 stands and a 150 % set is
    // rejected outright ("error running command"), so the user's volume never
    // reaches the player. L-2/M-3: the requested default and upstream's
    // osd/keep-open choices are what mpv actually holds.
    assert_eq!(
        handle.get_property_f64("volume-max").expect("volume-max"),
        200.0
    );
    assert_eq!(
        handle.get_property_f64("volume").expect("volume"),
        100.0
    );
    assert_eq!(handle.get_property_i64("osd-level").expect("osd-level"), 0);
    assert_eq!(
        handle.get_property_string("keep-open").expect("keep-open"),
        "always"
    );

    // A file gives mpv the audio chain a volume set needs; then 150 % (above
    // mpv's 130 default) must be accepted and read back unchanged.
    handle
        .command(&["loadfile", &media.to_string_lossy(), "replace"])
        .expect("loadfile");
    wait_until("the file to load", || {
        handle
            .get_property_f64("duration")
            .is_ok_and(|duration| duration > 0.0)
    });
    handle.command(&["set", "volume", "150"]).expect("a 150 % volume set");
    assert_eq!(
        handle.get_property_f64("volume").expect("volume"),
        150.0,
        "the played volume is the requested 150 %, not a clamped 130"
    );
    drop(handle);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_nonblocking_quit_close_returns_at_once_on_a_real_handle() {
    if !libmpv_available("the_nonblocking_quit_close_returns_at_once_on_a_real_handle") {
        return;
    }
    let dir = scratch_dir("quit");
    let (session, backend, _dirty) = silent_session(&dir);
    wait_until("the file to load", || {
        session.snapshot().status == SessionStatus::Ready
    });

    let started = Instant::now();
    assert!(session.begin_close_nonblocking());
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_millis(50),
        "the quit hook took {elapsed:?}; NSH's whole quit budget is 200 ms"
    );
    assert!(session.is_closing());
    assert!(session.play().is_err());

    // The blocking close (the quit teardown thread's job) waits, bounded.
    let started = Instant::now();
    session.close();
    assert!(
        started.elapsed() < Duration::from_secs(6),
        "the teardown exceeded the 5 s rule"
    );
    assert!(!backend.is_alive());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_missing_file_reports_a_friendly_error_instead_of_hanging() {
    if !libmpv_available("a_missing_file_reports_a_friendly_error_instead_of_hanging") {
        return;
    }
    let dir = scratch_dir("missing");
    let source = MediaSource::local(dir.join("does-not-exist.wav").to_string_lossy().to_string())
        .expect("a local source");
    let backend = RealMpvBackend::open_with_options(&source, &[("ao", "null")])
        .expect("the real backend");
    let (_dirty, notifier) = counting_notifier();
    let session = PlayerSession::open(
        "missing-session".to_owned(),
        source,
        Arc::clone(&backend) as Arc<dyn MpvBackend>,
        notifier,
        false,
    )
    .expect("the command is queued");

    // libmpv answers with an `end-file` error: the session must show a message
    // rather than spin in `loading` forever.
    wait_until("the error state", || {
        let snapshot = session.snapshot();
        snapshot.status == SessionStatus::Error || snapshot.error.is_some()
    });
    let snapshot = session.snapshot();
    assert!(snapshot.error.is_some(), "an error message is shown");
    session.close();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_adapter_reports_the_library_it_used() {
    if !libmpv_available("the_adapter_reports_the_library_it_used") {
        return;
    }
    let dir = scratch_dir("library");
    let (session, backend, _dirty) = silent_session(&dir);
    assert!(
        backend.library_path().contains("libmpv"),
        "the dylib path is recorded for Checkup: {}",
        backend.library_path()
    );
    assert!(!ffi::DYLIB_FILE_NAME.is_empty());
    session.close();
    let _ = std::fs::remove_dir_all(&dir);
}
