//! The self-check with a **broken** libmpv, in an isolated subprocess (P3.6,
//! issue #30).
//!
//! The acceptance criterion is that a missing or broken library produces a
//! clear, **bounded** failure — never a hang and never a panic that takes the
//! Checkup dialog down. Proving that in-process is impossible: the loader's
//! failure is process-wide state and `NATIVEPLAYER_LIBMPV` is read from the
//! environment, so the test forks the test binary itself.
//!
//! The shape:
//!
//! - `self_check_broken_library_helper` is a normal test that returns
//!   immediately unless `NP_DIAG_BROKEN_LIB_CHILD=1`. In the child it sets the
//!   override to a path that does not exist, runs the **production**
//!   `run_self_check`, writes the result as JSON and exits successfully — the
//!   failure lives in the JSON, not in the exit code.
//! - `self_check_broken_library_subprocess_fails_cleanly` spawns `current_exe`
//!   with `--exact self_check_broken_library_helper`, waits at most 15 s
//!   (`try_wait` + `kill`), and asserts the child's JSON says `failed` with a
//!   reason that mentions the path, and that the whole run took far less than
//!   the deadline.
//!
//! Neither test needs libmpv installed: the override points at nothing, which
//! is exactly the failure being proved. That keeps the test meaningful on
//! GitHub's `macos-15` runners, which have no libmpv at all.

use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use player_core::diagnostics::checkup::CheckStatus;
use player_core::diagnostics::probe::{SELF_CHECK_TIMEOUT, run_self_check};

/// The environment marker that turns the helper into the child's body.
const CHILD_MARKER: &str = "NP_DIAG_BROKEN_LIB_CHILD";

/// Where the child writes its result.
const RESULT_PATH: &str = "NP_DIAG_RESULT_PATH";

/// The path the child is told to load: nothing is there, on any machine.
const BROKEN_LIBRARY: &str = "/nonexistent/np-i30-nonexistent-libmpv.dylib";

/// How long the parent waits for the child before killing it.
const CHILD_DEADLINE: Duration = Duration::from_secs(15);

/// A fixed timeout for the check itself (shorter than the child deadline, so a
/// hang shows up as a slow result rather than a killed child).
const CHECK_TIMEOUT: Duration = Duration::from_secs(8);

/// The production self-check must fail, and fail quickly, when the explicit
/// override points at nothing.
#[test]
fn self_check_broken_library_helper() {
    if std::env::var(CHILD_MARKER).as_deref() != Ok("1") {
        // The normal run: this test's body is the child's, so assert the
        // contract it depends on instead — the environment variable the child
        // sets is the one the loader reads.
        assert_eq!(
            player_core::ffi::ENV_OVERRIDE,
            "NATIVEPLAYER_LIBMPV",
            "the override the child sets is the loader's own"
        );
        // And an override that points at nothing is a load failure, not a skip.
        let probe =
            player_core::diagnostics::probe::library_probe(Some(Path::new(BROKEN_LIBRARY)));
        assert!(probe.loaded.is_none(), "the broken override loads nothing");
        assert!(
            probe.error.is_some(),
            "the loader reports the reason: {:?}",
            probe.error
        );
        return;
    }

    // A fresh, single-threaded child: mutating its own environment is safe and
    // is the only way to exercise the override the loader reads at call time.
    // SAFETY: this process is a child the test spawned for exactly this, and no
    // other thread exists yet.
    unsafe {
        std::env::set_var(player_core::ffi::ENV_OVERRIDE, BROKEN_LIBRARY);
    }

    let started = Instant::now();
    let run = run_self_check(None, CHECK_TIMEOUT);
    let elapsed_ms = started.elapsed().as_millis();

    let result_path = std::env::var(RESULT_PATH).expect("the parent set NP_DIAG_RESULT_PATH");
    let payload = serde_json::json!({
        "status": run.result.status.as_str(),
        "summary": run.result.summary,
        "hint": run.result.hint,
        "elapsedMs": elapsed_ms,
        "reportedElapsedMs": run.elapsed_ms,
        "error": run.error,
        "frames": run.frames,
    });
    let mut file = std::fs::File::create(&result_path).expect("the result file");
    serde_json::to_writer(&mut file, &payload).expect("the result JSON");
    file.flush().expect("the result is written");
}

/// The parent: a broken override fails the self-check cleanly, in bounded time,
/// without taking the process down.
#[test]
fn self_check_broken_library_subprocess_fails_cleanly() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let result_path = dir.path().join("result.json");

    let exe = std::env::current_exe().expect("this test binary's path");
    let mut child = std::process::Command::new(&exe)
        .args([
            "--exact",
            "self_check_broken_library_helper",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD_MARKER, "1")
        .env(RESULT_PATH, &result_path)
        .env(player_core::ffi::ENV_OVERRIDE, BROKEN_LIBRARY)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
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
                        "the broken-library self-check did not finish in {:?}: it must fail, \
                         not hang",
                        CHILD_DEADLINE
                    );
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    };
    let elapsed = started.elapsed();

    // The child's own output, for the failure message.
    let mut output = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        let mut text = String::new();
        let _ = std::io::Read::read_to_string(&mut stdout, &mut text);
        output.push_str(&text);
    }
    if let Some(mut stderr) = child.stderr.take() {
        let mut text = String::new();
        let _ = std::io::Read::read_to_string(&mut stderr, &mut text);
        output.push_str(&text);
    }

    assert!(
        status.success(),
        "the child ran its test body and exited cleanly ({status}): {output}"
    );
    assert!(
        elapsed < CHILD_DEADLINE,
        "the child finished in {elapsed:?}, well under the {CHILD_DEADLINE:?} deadline"
    );

    let text = std::fs::read_to_string(&result_path)
        .unwrap_or_else(|error| panic!("the child wrote no result ({error}): {output}"));
    let result: serde_json::Value = serde_json::from_str(&text).expect("the result JSON");

    println!(
        "=== broken-library self-check: [{}] {} ({} ms in the child, {} ms end to end)",
        result["status"].as_str().unwrap_or("?"),
        result["summary"].as_str().unwrap_or("?"),
        result["elapsedMs"].as_u64().unwrap_or_default(),
        elapsed.as_millis()
    );

    assert_eq!(
        result["status"].as_str(),
        Some(CheckStatus::Failed.as_str()),
        "a broken libmpv is a FAILED row: {text}"
    );
    let summary = result["summary"].as_str().unwrap_or_default();
    assert!(
        summary.contains("libmpv"),
        "the summary names the library: {summary}"
    );
    assert!(
        summary.contains(BROKEN_LIBRARY) || summary.contains("nonexistent"),
        "the summary names the override path: {summary}"
    );
    assert_eq!(result["frames"].as_i64(), Some(0), "nothing decoded");
    let reported = result["elapsedMs"].as_u64().unwrap_or(u64::MAX);
    assert!(
        reported < SELF_CHECK_TIMEOUT.as_millis() as u64,
        "the check returned in {reported} ms, under its own bound"
    );
}

/// The parent's own loader is untouched: a broken override in a child process
/// cannot poison the library this one uses.
#[test]
fn the_parent_process_still_loads_libmpv_after_the_broken_child() {
    let test = "the_parent_process_still_loads_libmpv_after_the_broken_child";
    let available = match player_core::ffi::LoadedLibmpv::load() {
        Ok(_) => true,
        Err(error) => {
            let installed = [
                player_core::ffi::HOMEBREW_APPLE_SILICON,
                player_core::ffi::HOMEBREW_INTEL,
            ]
            .iter()
            .any(|path| Path::new(path).exists());
            if installed && player_core::ffi::env_override_path().is_none() {
                panic!("{test}: libmpv is installed but failed to load: {error}");
            }
            eprintln!("SKIP {test}: libmpv unavailable ({})", error.problem_kind());
            false
        }
    };
    if !available {
        return;
    }
    // A fresh probe in this process still succeeds: the child had its own
    // address space, so nothing it did reached this loader.
    let probe = player_core::diagnostics::probe::library_probe(None);
    assert!(
        probe.loaded.is_some(),
        "this process still loads libmpv: {:?}",
        probe.error
    );
    assert_eq!(
        player_core::diagnostics::probe::library_check(&probe).status,
        CheckStatus::Passed
    );
}
