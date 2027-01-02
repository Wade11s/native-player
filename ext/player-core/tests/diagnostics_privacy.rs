//! The privacy and read-only rules of the diagnostics module (P3.6, issue
//! #30), checked two ways: by auditing the module's own source, and by running
//! the probes against a directory the process may not write.
//!
//! Two of the owner's rules are absolute, and a comment cannot enforce either:
//!
//! 1. **no automated test may touch the user's clipboard**, so nothing in this
//!    module may reach for the app-wide pasteboard — the production path takes
//!    the `NSPasteboard` as an argument and the test passes a private one;
//! 2. **no automated test may launch an application**, so nothing here may run
//!    `open`, reveal a file in Finder, or pop a save panel: the shell injects
//!    those ports and the tests use spies.
//!
//! The audit reads the source text and fails if either rule is broken. The
//! needles are built with `concat!` so this file cannot match itself — the
//! naive version of this test fails on its own source, which is a trap worth
//! avoiding deliberately.
//!
//! The check is source text, not intent: a review still reads the code. What it
//! buys is that a runtime `open` in a probe, or a stray general-pasteboard call,
//! cannot slip in unnoticed.

use std::path::{Path, PathBuf};

use player_core::diagnostics::checkup::CheckStatus;
use player_core::diagnostics::probe::{storage_checks, storage_probe, write_permission};

/// The crate's root (`ext/player-core`).
fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Every `.rs` file under `src/diagnostics`.
fn diagnostic_sources() -> Vec<PathBuf> {
    let mut files = Vec::new();
    collect(&manifest_dir().join("src/diagnostics"), &mut files);
    files.sort();
    files
}

/// Every `tests/diagnostics*.rs` file.
fn diagnostic_tests() -> Vec<PathBuf> {
    let tests = manifest_dir().join("tests");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&tests)
        .expect("the tests directory")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension().is_some_and(|extension| extension == "rs")
                && path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("diagnostics"))
        })
        .collect();
    files.sort();
    files
}

/// Collect `.rs` files below `dir`.
fn collect(dir: &Path, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("a diagnostics source directory") {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            collect(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}

#[test]
fn no_diagnostics_source_reaches_for_the_app_wide_pasteboard_or_launches_anything() {
    let pasteboard_needle = concat!("general", "Pasteboard");
    let launch_needle = concat!("Comm", "and::new");
    let open_needle = concat!("\"op", "en\"");
    let workspace_needle = concat!("NSWork", "space");

    let sources = diagnostic_sources();
    assert!(sources.len() >= 6, "the module's files: {}", sources.len());
    for path in &sources {
        let text = std::fs::read_to_string(path).expect("a diagnostics source file");
        for (needle, what) in [
            (pasteboard_needle, "the app-wide pasteboard"),
            (launch_needle, "a launched process"),
            (open_needle, "the shell's open command"),
            (workspace_needle, "the Finder reveal API"),
        ] {
            assert!(
                !text.contains(needle),
                "{} mentions {what} (`{needle}`): the shell owns that, and a test may not run it",
                path.display()
            );
        }
    }

    // The tests that do run a process run only the two non-GUI readers the zip
    // verification needs, and this module's own sources run nothing at all.
    for path in &diagnostic_tests() {
        let text = std::fs::read_to_string(path).expect("a diagnostics test file");
        assert!(
            !text.contains(pasteboard_needle),
            "{} touches the app-wide pasteboard",
            path.display()
        );
        assert!(
            !text.contains(open_needle),
            "{} would launch the `open` command",
            path.display()
        );
        assert!(
            !text.contains(workspace_needle),
            "{} would ask Finder to reveal a file",
            path.display()
        );
        // No test here may spawn anything but two archive readers or its own
        // binary (the broken-library child).
        if text.contains(launch_needle) {
            assert!(
                text.contains("/usr/bin/unzip")
                    || text.contains("/usr/bin/python3")
                    || text.contains("current_exe"),
                "{} spawns a process that is not an archive reader or its own binary",
                path.display()
            );
        }
    }
}

#[test]
fn the_diagnostics_module_makes_no_network_call() {
    // The issue's rule: the checkup and the bundle are entirely local. A socket
    // would need one of these names, and the module has none of them.
    let needles = [
        concat!("std::", "net"),
        concat!("Tcp", "Stream"),
        concat!("req", "west"),
        concat!("NS", "URLSession"),
        concat!("Unsafe", "Url"),
    ];
    for path in diagnostic_sources() {
        let text = std::fs::read_to_string(&path).expect("a diagnostics source file");
        for needle in needles {
            assert!(
                !text.contains(needle),
                "{} mentions `{needle}`: the checkup must not phone home",
                path.display()
            );
        }
    }
}

#[test]
fn a_directory_that_refuses_a_write_is_a_failed_row_with_the_os_reason() {
    // `chmod 0o500` blocks a normal user; root ignores the mode, and the GitHub
    // macOS runner is not root, so the assertion is skipped only for root.
    let directory = tempfile::tempdir().expect("a temp dir");
    let locked = directory.path().join("locked");
    std::fs::create_dir(&locked).expect("the locked directory");

    let mut permissions = std::fs::metadata(&locked).expect("its mode").permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        permissions.set_mode(0o500);
        std::fs::set_permissions(&locked, permissions).expect("chmod 0o500");
    }

    let probe = write_permission(&locked);
    let rows = storage_checks(&storage_probe(&locked, &locked));

    // Restore the mode: the temporary directory's cleanup needs it, and a failed
    // `cargo test` must not leave an undeletable directory behind.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut restore = std::fs::metadata(&locked).expect("its mode").permissions();
        restore.set_mode(0o700);
        std::fs::set_permissions(&locked, restore).expect("chmod 0o700");
    }

    #[cfg(not(unix))]
    {
        eprintln!("SKIP the 0o500 assertion: POSIX directory mode bits do not apply on non-Unix");
        let _ = (probe, rows);
        return;
    }

    #[cfg(unix)]
    {
        // SAFETY: `geteuid` takes no arguments and cannot fail.
        let is_root = unsafe { libc::geteuid() } == 0;
        if is_root {
            eprintln!("SKIP the 0o500 assertion: this process is root, which ignores the mode");
            return;
        }
    }

    let error = probe.expect_err("a 0o500 directory refuses a write");
    assert!(!error.is_empty(), "the OS reason is reported: {error:?}");

    // The storage rows carry the same reason instead of a pass.
    assert_eq!(rows[0].0, "Settings file");
    assert_eq!(rows[0].1.status, CheckStatus::Failed);
    assert!(
        rows[0].1.hint.contains("not writable"),
        "the row explains it: {}",
        rows[0].1.hint
    );
    assert_eq!(rows[1].1.status, CheckStatus::Failed, "the logs folder row");
}

#[test]
fn the_probe_writes_and_removes_only_its_own_named_file() {
    let directory = tempfile::tempdir().expect("a temp dir");
    // A user file next to the probe's target must survive untouched.
    let keep = directory.path().join("settings.json");
    std::fs::write(&keep, "{}").expect("a user file");

    write_permission(directory.path()).expect("the directory takes a write");
    assert_eq!(
        std::fs::read_to_string(&keep).expect("the user file"),
        "{}",
        "the probe never touches a file it did not create"
    );

    let names: Vec<String> = std::fs::read_dir(directory.path())
        .expect("the dir")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["settings.json".to_owned()], "no probe file is left");
}
