//! The process-wide half of the file log: the `log` facade install, the level
//! toggle and the panic hook (P3.6, issue #30).
//!
//! Why a separate test binary: `log::set_logger` may only be called once per
//! **process**, and the panic hook is process-global too. Putting both here
//! keeps the rest of the crate's tests free of a logger pointed at a temporary
//! directory — the unit tests in `src/diagnostics/logging.rs` build their own
//! `FileLogger`/`RotatingFileWriter` and never touch the globals.
//!
//! The tests in this file share one directory (a `OnceLock<TempDir>` that lives
//! as long as the process) and run one at a time, because a logger and a panic
//! hook are both single-instance things.

use std::panic::PanicHookInfo;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use player_core::diagnostics::logging::{
    LogInitOutcome, PANIC_FILE_NAME, init_file_logging, install_panic_hook, log_level_filter,
    logs_dir, set_debug_logging,
};

/// The data directory the logger writes into, alive for the whole test process:
/// a `TempDir` dropped early would pull the directory out from under the global
/// logger.
fn state() -> &'static Path {
    static STATE: OnceLock<tempfile::TempDir> = OnceLock::new();
    STATE
        .get_or_init(|| tempfile::tempdir().expect("a temporary data directory"))
        .path()
}

/// One test at a time: a logger and a panic hook are process-wide.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// A timestamp starts a record: four digits, a dash, two digits, a dash.
fn looks_like_a_timestamp(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() > 10
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && bytes[4] == b'-'
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[7] == b'-'
}

#[test]
fn a_second_install_is_not_a_failure_and_the_level_toggles() {
    let _serial = serial();
    let data_dir = state();

    let first = init_file_logging(data_dir).expect("the first install");
    let second = init_file_logging(data_dir).expect("a second install is not an error");
    assert_eq!(first, LogInitOutcome::Initialized, "the first call installs");
    assert_eq!(
        second,
        LogInitOutcome::AlreadyInitialized,
        "a hot reload's second call is not an error"
    );

    // A record at the default level lands in the file with its timestamp, level
    // and target, and its secret is redacted on the way.
    log::info!(target: "diagnostics", "the global logger writes this line token=zzTop1");
    let log_path = logs_dir(data_dir).join("nativeplayer.log");
    let text = std::fs::read_to_string(&log_path).expect("the log file");
    assert!(
        text.contains("[INFO] [diagnostics] the global logger writes this line"),
        "{text}"
    );
    assert!(text.contains("token=<redacted>"), "redaction applies: {text}");
    assert!(!text.contains("zzTop1"), "the secret never reaches the file: {text}");
    let first_line = text.lines().next().expect("a line");
    assert!(looks_like_a_timestamp(first_line), "an ISO-8601 timestamp: {first_line}");
    assert!(first_line.contains('T') && first_line.contains('Z'), "{first_line}");

    // Debug records follow the toggle both ways.
    set_debug_logging(true);
    assert_eq!(log_level_filter(), log::LevelFilter::Debug);
    log::debug!(target: "diagnostics", "a debug record that only Debug writes");
    set_debug_logging(false);
    assert_eq!(log_level_filter(), log::LevelFilter::Info);
    log::debug!(target: "diagnostics", "a debug record Info must drop");
    log::info!(target: "diagnostics", "an info record Info keeps");

    let text = std::fs::read_to_string(&log_path).expect("the log file");
    assert!(text.contains("a debug record that only Debug writes"), "{text}");
    assert!(!text.contains("a debug record Info must drop"), "{text}");
    assert!(text.contains("an info record Info keeps"), "{text}");
}

#[test]
fn a_panicking_named_thread_is_recorded_and_the_previous_hook_is_restored() {
    let _serial = serial();
    let data_dir = state();
    let log_dir = logs_dir(data_dir).to_path_buf();
    std::fs::create_dir_all(&log_dir).expect("the logs directory");
    let panic_path = log_dir.join(PANIC_FILE_NAME);
    let _ = std::fs::remove_file(&panic_path);

    // The hook that stands in for "whatever was there before": it counts, and
    // prints nothing, so the two panics below stay quiet.
    let previous = std::panic::take_hook();
    let sentinel_hits = Arc::new(AtomicUsize::new(0));
    {
        let hits = Arc::clone(&sentinel_hits);
        std::panic::set_hook(Box::new(move |_info: &PanicHookInfo<'_>| {
            hits.fetch_add(1, Ordering::SeqCst);
        }));
    }

    let guard = install_panic_hook(&log_dir);

    let handle = std::thread::Builder::new()
        .name("np-panic-probe-thread".to_owned())
        .spawn(|| panic!("intentional diagnostics test panic {}", 42))
        .expect("a named thread");
    assert!(handle.join().is_err(), "the probe thread really panicked");
    assert_eq!(sentinel_hits.load(Ordering::SeqCst), 1, "the hook chained");

    let text = std::fs::read_to_string(&panic_path).expect("the panic record");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 1, "one record per panic: {text}");
    let line = lines[0];
    assert!(looks_like_a_timestamp(line), "a timestamp: {line}");
    assert!(line.contains("[PANIC]"), "{line}");
    assert!(line.contains("[np-panic-probe-thread]"), "the thread's name: {line}");
    assert!(line.contains("intentional diagnostics test panic 42"), "{line}");
    assert!(line.contains(".rs:"), "the location (file and line): {line}");

    // Dropping the guard puts the previous hook back: the next panic reaches it
    // and never reaches the file.
    drop(guard);
    let handle = std::thread::Builder::new()
        .name("np-panic-after-restore".to_owned())
        .spawn(|| panic!("after the guard"))
        .expect("a second thread");
    assert!(handle.join().is_err());
    assert_eq!(
        sentinel_hits.load(Ordering::SeqCst),
        2,
        "the restored hook is the one that runs"
    );
    let text = std::fs::read_to_string(&panic_path).expect("the panic record");
    assert_eq!(
        text.lines().count(),
        1,
        "the restored hook writes no panic record: {text}"
    );

    // Leave the harness's own hook installed for the rest of the binary.
    std::panic::set_hook(previous);
}
