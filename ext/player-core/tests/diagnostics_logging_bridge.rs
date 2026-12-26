//! The **production** log install: a real `install_logging` installs exactly one
//! panic hook, records one panic and feeds the support bundle (P3.6, issue #30).
//!
//! `install_panic_hook` returns a guard that puts the previous hook back when it
//! is dropped — right for a test, wrong for an app. The production path is
//! `Diagnostics::install_logging`, which installs the process-lifetime hook
//! through `ensure_panic_hook_installed`'s `Once`. Two behaviours only a real
//! process can prove:
//!
//! - the hook is **live after `install_logging`**, writing to the exact
//!   `panicFile` the bridge reports (and the bundle includes);
//! - calling `install_logging` twice does not chain a second writer, so one
//!   panic is **one** record.
//!
//! Both live in a child process (`current_exe`, `--exact
//! production_install_logging_child`): a process-lifetime panic hook and
//! `log::set_logger` are global, so the parent must not install either. The
//! child's stdio is `Stdio::null()` (it writes its answer to a JSON file
//! instead), so a full pipe can never deadlock the `try_wait` loop, and a 20 s
//! deadline with `kill` + `wait` keeps CI from hanging.
//!
//! No libmpv is loaded anywhere in this file, so both tests run unskipped on
//! GitHub's `macos-15` runners.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use player_core::diagnostics::bridge::Diagnostics;
use player_core::diagnostics::bundle::{BundleOptions, build_support_bundle};
use player_core::diagnostics::logging::{PANIC_FILE_NAME, logs_dir, panic_file_path};

/// The environment marker that turns the helper into the child's body.
const CHILD_MARKER: &str = "NP_DIAG_INSTALL_CHILD";

/// The data directory the child installs into.
const CHILD_DATA_DIR: &str = "NP_DIAG_INSTALL_DATA_DIR";

/// How long the parent waits for the child before killing it.
const CHILD_DEADLINE: Duration = Duration::from_secs(20);

/// The token the child logs: it must never reach the log file.
const LOG_TOKEN: &str = "secret-token-123";

/// The panic payload the child raises, and the count the parent asserts.
const PANIC_PAYLOAD: &str = "production bridge panic payload 77";

/// The named thread the child panics on.
const PANIC_THREAD: &str = "np-prod-hook-probe";

/// The helper's body in the child; a plain contract check in the parent run.
#[test]
fn production_install_logging_child() {
    let data_dir = match std::env::var(CHILD_MARKER).as_deref() {
        Ok("1") => std::env::var(CHILD_DATA_DIR).expect("the parent set NP_DIAG_INSTALL_DATA_DIR"),
        _ => {
            // The normal run: assert the path contract the child relies on —
            // the panic file lives in `dataDir/logs`, which is what the bridge
            // reports and the bundle reads.
            let data = Path::new("/tmp/np-i30-install-contract");
            assert_eq!(panic_file_path(data), logs_dir(data).join("panic.log"));
            assert!(panic_file_path(data).ends_with("logs/panic.log"));
            return;
        }
    };

    let data = Path::new(&data_dir);

    // `install_logging` twice: the first installs, the second must not fail and
    // must not chain another hook.
    let first: serde_json::Value =
        serde_json::from_str(&Diagnostics::install_logging(data_dir.clone()))
            .expect("the first install answers JSON");
    let second: serde_json::Value =
        serde_json::from_str(&Diagnostics::install_logging(data_dir.clone()))
            .expect("the second install answers JSON");
    assert_eq!(first["ok"], true, "{first}");
    assert_eq!(second["ok"], true, "{second}");
    assert_eq!(first["outcome"], "initialized", "{first}");
    assert_eq!(second["outcome"], "already_initialized", "{second}");
    assert_eq!(first["panicHook"], "installed", "{first}");
    assert_eq!(second["panicHook"], "already_installed", "{second}");

    // One record through the installed logger, carrying a token the writer must
    // redact on its way to disk.
    log::info!(
        target: "diag-install-test",
        "install bridge log line token={LOG_TOKEN}"
    );

    // A panicking named thread: the hook must write it to `panicFile`.
    let handle = std::thread::Builder::new()
        .name(PANIC_THREAD.to_owned())
        .spawn(|| panic!("{PANIC_PAYLOAD}"))
        .expect("a named probe thread");
    assert!(handle.join().is_err(), "the probe thread really panicked");

    // The answer the parent reads (no stdout pipe to deadlock).
    let result = serde_json::json!({
        "panicFile": first["panicFile"],
        "r1": first,
        "r2": second,
    });
    std::fs::write(
        data.join("result.json"),
        serde_json::to_string(&result).expect("the result JSON"),
    )
    .expect("the result file is written");
}

/// The parent: after two production installs, exactly one panic record exists at
/// the reported path, the log redacted its token, and the bundle carries it.
#[test]
fn production_install_logging_writes_one_panic_record_and_the_bundle_includes_it() {
    let root = tempfile::tempdir().expect("a temporary root");
    let data_dir = root.path().join("data");
    std::fs::create_dir_all(&data_dir).expect("the data directory");
    let result_path = data_dir.join("result.json");

    let exe = std::env::current_exe().expect("this test binary's path");
    let mut child = Command::new(&exe)
        .args([
            "--exact",
            "production_install_logging_child",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD_MARKER, "1")
        .env(CHILD_DATA_DIR, &data_dir)
        // The child answers in `result.json`; null stdio cannot fill a pipe and
        // so cannot deadlock the wait below.
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("the child test binary starts");

    let started = Instant::now();
    let status = loop {
        match child.try_wait().expect("the child is waitable") {
            Some(status) => break status,
            None => {
                if started.elapsed() > CHILD_DEADLINE {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!(
                        "the install-logging child did not finish in {:?}: the production \
                         install must not hang",
                        CHILD_DEADLINE
                    );
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    };
    assert!(
        status.success(),
        "the child installed the logger, panicked once and exited cleanly ({status})"
    );

    let text = std::fs::read_to_string(&result_path).expect("the child wrote result.json");
    let result: serde_json::Value = serde_json::from_str(&text).expect("the result JSON");

    // The reported path is the production helper's own, and the hook wrote there.
    let reported = result["panicFile"]
        .as_str()
        .expect("the bridge reports panicFile");
    assert_eq!(
        PathBuf::from(reported),
        panic_file_path(&data_dir),
        "panicFile is panic_file_path(dataDir), the path the bundle reads"
    );
    let panic_text = std::fs::read_to_string(panic_file_path(&data_dir))
        .expect("the installed hook wrote panic.log");
    assert!(
        panic_text.contains(PANIC_THREAD),
        "the thread's name: {panic_text}"
    );
    assert!(
        panic_text.contains(PANIC_PAYLOAD),
        "the payload: {panic_text}"
    );
    assert!(
        panic_text.contains(".rs:"),
        "the source location: {panic_text}"
    );
    assert_eq!(
        panic_text.matches(PANIC_PAYLOAD).count(),
        1,
        "two installs chain one hook, so one panic is one record: {panic_text}"
    );

    // The rotating file log was really installed by the same call.
    let log_text = std::fs::read_to_string(logs_dir(&data_dir).join("nativeplayer.log"))
        .expect("the install created nativeplayer.log");
    assert!(
        log_text.contains("install bridge log line"),
        "the record reached the file: {log_text}"
    );
    assert!(
        !log_text.contains(LOG_TOKEN),
        "the token is redacted on the production path: {log_text}"
    );

    // And the bundle the dialog exports carries that exact record.
    let dest = root.path().join("bundle.zip");
    let options = BundleOptions {
        report_text: "NativePlayer Checkup - 2026-12-26 14:05\n\n[ ok ] App and hardware: fine"
            .to_owned(),
        include_playlist: false,
        ..BundleOptions::default()
    };
    let summary = build_support_bundle(&dest, &data_dir, &options).expect("the bundle is written");
    assert!(
        summary
            .entries
            .iter()
            .any(|entry| entry.as_str() == PANIC_FILE_NAME),
        "the bundle lists panic.log: {:?}",
        summary.entries
    );
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&dest).expect("the archive opens"))
        .expect("a zip Rust can open");
    let mut entry = archive
        .by_name(PANIC_FILE_NAME)
        .expect("panic.log is an entry");
    let mut included = String::new();
    entry
        .read_to_string(&mut included)
        .expect("the entry decompresses");
    assert_eq!(
        included, panic_text,
        "the bundle's panic.log is the production hook's own bytes"
    );
}
