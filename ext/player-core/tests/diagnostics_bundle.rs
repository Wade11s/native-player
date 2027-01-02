//! The support bundle, read back by three independent readers (P3.6, issue
//! #30).
//!
//! The unit tests in `src/diagnostics/bundle.rs` prove what goes into the
//! archive. This file proves the archive is a **real zip**: the same bytes are
//! read by Rust's `ZipArchive` (with its CRC check), by Python's
//! `zipfile.testzip()` and by macOS's own `/usr/bin/unzip -t`. Those two
//! command-line readers are the closest thing to the archive tools a user will
//! reach for, and both are non-GUI binaries, so running them in a test opens no
//! window.
//!
//! The last test is the privacy one the issue fixes as a hard line: the
//! playlist's content — the user's own file paths — must not appear anywhere in
//! an archive that was built without the opt-in.

use std::io::Read;
use std::path::Path;
use std::process::Command;

use player_core::diagnostics::bundle::{
    BundleOptions, MAX_LOG_FILES, PLAYLIST_ENTRY, build_support_bundle,
};
use player_core::diagnostics::logging::{LOG_FILE_NAME, PANIC_FILE_NAME, logs_dir};
use player_core::settings::store::SETTINGS_FILE;

/// A seeded data directory: settings with a token, four log files, a panic
/// record.
fn seeded_data_dir(root: &Path) -> std::path::PathBuf {
    let data = root.join("data");
    std::fs::create_dir_all(logs_dir(&data)).expect("the logs directory");
    std::fs::write(
        data.join(SETTINGS_FILE),
        r#"{"player/language":"en_US","api_key":"zzKey9","player/decode_mode":"auto"}"#,
    )
    .expect("settings.json");
    for index in 0..4 {
        let name = if index == 0 {
            LOG_FILE_NAME.to_owned()
        } else {
            format!("{LOG_FILE_NAME}.{index}")
        };
        std::fs::write(
            logs_dir(&data).join(name),
            format!("2026-12-26T01:30:0{index}.000Z [INFO] [diagnostics] line {index}\n"),
        )
        .expect("a log file");
    }
    std::fs::write(
        logs_dir(&data).join(PANIC_FILE_NAME),
        "2026-12-26T01:31:00.000Z [PANIC] [main] an earlier crash\n",
    )
    .expect("a panic record");
    data
}

/// Run a reader and return its exit status and output.
fn run(program: &str, args: &[&str]) -> (bool, String) {
    let output = Command::new(program)
        .args(args)
        .output()
        .unwrap_or_else(|error| panic!("{program} did not run: {error}"));
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    (output.status.success(), text)
}

#[test]
fn the_archive_is_read_by_rust_python_and_macos_unzip() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let data = seeded_data_dir(dir.path());
    let dest = dir.path().join("nativeplayer-diagnostics-20261226-013000.zip");

    let summary = build_support_bundle(
        &dest,
        &data,
        &BundleOptions {
            report_text: "NativePlayer Checkup - 2026-12-26 14:05\n\n[ ok ] App and hardware: 0.1.0\n"
                .to_owned(),
            include_playlist: false,
            playlist_source: None,
            playlist_name: None,
        },
    )
    .expect("the bundle");

    assert!(dest.is_file());
    assert_eq!(summary.files_added, summary.entries.len());
    assert_eq!(
        summary.entries,
        vec![
            "report.txt".to_owned(),
            SETTINGS_FILE.to_owned(),
            LOG_FILE_NAME.to_owned(),
            format!("{LOG_FILE_NAME}.1"),
            format!("{LOG_FILE_NAME}.2"),
            PANIC_FILE_NAME.to_owned(),
        ],
        "report, redacted settings, at most {MAX_LOG_FILES} logs, the panic record"
    );
    assert_eq!(summary.entries.len(), 6);

    // 1. Rust's own reader, reading every entry to its end (CRC checked).
    let file = std::fs::File::open(&dest).expect("the archive");
    let mut archive = zip::ZipArchive::new(file).expect("a zip Rust can open");
    assert_eq!(archive.len(), summary.entries.len());
    let mut read_back = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).expect("an entry");
        let mut text = String::new();
        entry.read_to_string(&mut text).expect("the entry's text");
        assert!(!text.is_empty(), "{} is empty", entry.name());
        read_back.push((entry.name().to_owned(), text));
    }
    assert_eq!(read_back[0].0, "report.txt");
    assert!(read_back[0].1.contains("[ ok ] App and hardware: 0.1.0"));
    let settings = read_back
        .iter()
        .find(|(name, _)| name == SETTINGS_FILE)
        .map(|(_, text)| text.clone())
        .expect("settings.json is in the archive");
    assert!(!settings.contains("zzKey9"), "the token is redacted: {settings}");
    assert!(settings.contains("<redacted>"));
    assert!(settings.contains("\"player/decode_mode\": \"auto\""), "{settings}");

    // 2. Python's stdlib reader — an independent zlib implementation and CRC
    //    check, with no third-party package involved.
    let python = if cfg!(windows) { "python" } else { "python3" };
    let (python_ok, python_out) = run(
        python,
        &[
            "-c",
            "import sys, zipfile\n\
             path = sys.argv[1]\n\
             archive = zipfile.ZipFile(path)\n\
             bad = archive.testzip()\n\
             names = archive.namelist()\n\
             sys.exit(0 if bad is None and 'report.txt' in names else 1)\n",
            &dest.display().to_string(),
        ],
    );
    assert!(python_ok, "Python's zipfile reads the archive: {python_out}");

    // 3. System `unzip -t`: what a user's terminal would run on Unix/macOS.
    #[cfg(unix)]
    if Path::new("/usr/bin/unzip").is_file() {
        let (unzip_ok, unzip_out) = run("/usr/bin/unzip", &["-t", &dest.display().to_string()]);
        assert!(unzip_ok, "/usr/bin/unzip -t accepts the archive: {unzip_out}");
        assert!(
            unzip_out.contains("No errors detected"),
            "unzip reports no errors: {unzip_out}"
        );

        let (list_ok, list_out) = run("/usr/bin/unzip", &["-l", &dest.display().to_string()]);
        assert!(list_ok, "/usr/bin/unzip -l lists it: {list_out}");
        for name in &summary.entries {
            assert!(list_out.contains(name.as_str()), "{name} is listed: {list_out}");
        }
    }
}

#[test]
fn the_playlists_paths_are_absent_until_the_opt_in_and_then_byte_identical() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let data = seeded_data_dir(dir.path());
    let playlist = dir.path().join("open-playlist.gpls");
    let marker = "/Users/test/SecretFolder/secret-video.mp4";
    let playlist_text = format!(
        r#"{{"version":"2.1.2","settings":{{}},"playlist":{{"videos":[{{"uri":"{marker}"}}]}}}}"#
    );
    std::fs::write(&playlist, &playlist_text).expect("a playlist");

    // Without the opt-in the marker is in no entry at all.
    let without = dir.path().join("without.zip");
    let summary = build_support_bundle(
        &without,
        &data,
        &BundleOptions {
            report_text: "report".to_owned(),
            include_playlist: false,
            playlist_source: Some(playlist.clone()),
            playlist_name: Some(PLAYLIST_ENTRY.to_owned()),
        },
    )
    .expect("the bundle");
    assert!(!summary.playlist_included);
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&without).expect("the zip"))
        .expect("a zip");
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).expect("an entry");
        let mut text = String::new();
        entry.read_to_string(&mut text).expect("text");
        assert!(
            !text.contains("secret-video.mp4"),
            "`{}` leaked the playlist: {text}",
            entry.name()
        );
    }

    // With it, the entry is the playlist, byte for byte.
    let with = dir.path().join("with.zip");
    let summary = build_support_bundle(
        &with,
        &data,
        &BundleOptions {
            report_text: "report".to_owned(),
            include_playlist: true,
            playlist_source: Some(playlist.clone()),
            playlist_name: Some(PLAYLIST_ENTRY.to_owned()),
        },
    )
    .expect("the bundle");
    assert!(summary.playlist_included);
    let mut archive =
        zip::ZipArchive::new(std::fs::File::open(&with).expect("the zip")).expect("a zip");
    let mut entry = archive.by_name(PLAYLIST_ENTRY).expect("the playlist entry");
    let mut included = String::new();
    entry.read_to_string(&mut included).expect("the playlist's text");
    assert_eq!(included, playlist_text);
    assert!(included.contains(marker));

    // And the independent readers still agree on the archive with the playlist in it.
    let python = if cfg!(windows) { "python" } else { "python3" };
    let (python_ok, python_out) = run(
        python,
        &[
            "-c",
            "import sys, zipfile\n\
             sys.exit(0 if zipfile.ZipFile(sys.argv[1]).testzip() is None else 1)\n",
            &with.display().to_string(),
        ],
    );
    assert!(python_ok, "{python_out}");
    #[cfg(unix)]
    if Path::new("/usr/bin/unzip").is_file() {
        let (unzip_ok, unzip_out) = run("/usr/bin/unzip", &["-t", &with.display().to_string()]);
        assert!(unzip_ok, "{unzip_out}");
    }
}

#[test]
fn an_archive_of_an_empty_data_directory_still_has_the_report() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).expect("the data dir");
    let dest = dir.path().join("empty.zip");
    let summary = build_support_bundle(
        &dest,
        &data,
        &BundleOptions {
            report_text: "only the report".to_owned(),
            ..BundleOptions::default()
        },
    )
    .expect("the bundle");
    assert_eq!(summary.entries, vec!["report.txt".to_owned()]);

    #[cfg(unix)]
    if Path::new("/usr/bin/unzip").is_file() {
        let (unzip_ok, unzip_out) = run("/usr/bin/unzip", &["-t", &dest.display().to_string()]);
        assert!(unzip_ok, "{unzip_out}");
    }
}
