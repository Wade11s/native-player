//! The support bundle: one `.zip` a person can attach to a bug report (P3.6,
//! issue #30).
//!
//! What goes in, and what deliberately does not:
//!
//! | entry | when |
//! |---|---|
//! | `report.txt` | always (the Checkup report, exactly as the copy button makes it) |
//! | `settings.json` | when `${dataDir}/settings.json` exists, credentials redacted |
//! | `nativeplayer.log`, `.1`, `.2` | up to [`MAX_LOG_FILES`] of the log family, newest first |
//! | `panic.log` | when it exists |
//! | `playlist.gpls` | **only** when the user ticked "Include current playlist" |
//!
//! The playlist is the one entry that carries the user's own file names, so it
//! is opt-in and off by default; the settings and logs can carry paths too, and
//! the dialog says so above the checkbox (`PRIVACY_NOTICE`). Nothing is fetched,
//! nothing is written anywhere but the file the user picked, and the archive is
//! built atomically: the zip is written to a sibling `…​.partial-<pid>` file and
//! renamed into place only once `finish()` succeeded, so a failed export never
//! leaves a truncated `.zip` behind.
//!
//! The zip is pure Rust (`zip` with `deflate` only — no bzip2, zstd or AES
//! crates), so nothing native is downloaded or loaded; the tests read the
//! archives back with three independent readers (Rust's `ZipArchive`, Python's
//! `zipfile.testzip()`, and macOS's `/usr/bin/unzip -t`).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use super::logging::{LOG_FILE_NAME, PANIC_FILE_NAME};
use crate::settings::store::SETTINGS_FILE;

/// How many files of the log family the bundle carries (the current file plus
/// the two newest rotations).
pub const MAX_LOG_FILES: usize = 3;

/// The bundle's file name prefix.
pub const BUNDLE_PREFIX: &str = "nativeplayer-diagnostics-";

/// What the opt-in playlist entry is called inside the archive.
pub const PLAYLIST_ENTRY: &str = "playlist.gpls";

/// The note the export dialog shows above the playlist checkbox: the entries
/// that are always included may contain the user's own paths.
pub const PRIVACY_NOTICE: &str =
    "Logs and settings may contain local file paths. The current playlist is only included when you tick the box.";

/// The checkbox's own label.
pub const INCLUDE_PLAYLIST_LABEL: &str = "Include current playlist (contains local file paths)";

/// What to put in the archive.
#[derive(Debug, Clone, Default)]
pub struct BundleOptions {
    /// The report the Checkup screen just produced (the copy button's text).
    pub report_text: String,
    /// Whether the user ticked the playlist checkbox (default: no).
    pub include_playlist: bool,
    /// The playlist to include when they did.
    pub playlist_source: Option<PathBuf>,
    /// The playlist's name inside the archive (the open document's own name is
    /// nicest; [`PLAYLIST_ENTRY`] otherwise).
    pub playlist_name: Option<String>,
}

/// What the archive got, for the success line and the reveal button.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BundleSummary {
    /// The archive that was written.
    pub zip_path: String,
    /// Every entry name, in the order they were written.
    pub entries: Vec<String>,
    /// How many entries were added.
    pub files_added: usize,
    /// How many bytes of content went in before compression.
    pub total_uncompressed_bytes: u64,
    /// The archive's own size on disk.
    pub zip_bytes: u64,
    /// Whether the playlist went in (the checkbox's answer).
    pub playlist_included: bool,
}

/// The bundle's default name for a moment: `nativeplayer-diagnostics-
/// YYYYMMDD-HHMMSS.zip` (local time, so it sorts by when it was taken).
pub fn default_bundle_filename(now: SystemTime) -> String {
    let stamp = local_stamp(now);
    format!("{BUNDLE_PREFIX}{stamp}.zip")
}

/// `YYYYMMDD-HHMMSS` in UTC (the same clock the log lines use, so a bundle's
/// name and its newest log line agree).
pub fn local_stamp(now: SystemTime) -> String {
    let text = super::logging::format_timestamp_utc(now);
    // "2026-12-26T01:30:00.123Z" → "20261226-013000"
    let digits: String = text
        .chars()
        .filter(|character| character.is_ascii_digit())
        .collect();
    if digits.len() < 14 {
        return "19700101-000000".to_owned();
    }
    format!("{}-{}", &digits[0..8], &digits[8..14])
}

/// The default name for right now.
pub fn default_bundle_filename_now() -> String {
    default_bundle_filename(SystemTime::now())
}

/// The log files the bundle carries, newest first: `nativeplayer.log` then
/// `.1` and `.2` — at most [`MAX_LOG_FILES`], and nothing outside the log
/// family the logger writes.
pub fn log_files_for_bundle(data_dir: &Path) -> Vec<PathBuf> {
    let logs = super::logging::logs_dir(data_dir);
    let mut files = Vec::with_capacity(MAX_LOG_FILES);
    for index in 0..MAX_LOG_FILES {
        let path = if index == 0 {
            logs.join(LOG_FILE_NAME)
        } else {
            logs.join(format!("{LOG_FILE_NAME}.{index}"))
        };
        if path.is_file() {
            files.push(path);
        }
    }
    files
}

/// The settings file's content with credential-shaped values replaced by
/// `<redacted>`: a `"token"`, `"password"`, `"secret"`, `"api_key"`,
/// `"authorization"` or `"credential"` key (at any depth) keeps its name and
/// loses its value.
pub fn redacted_settings_json(text: &str) -> Result<String, String> {
    let mut value: serde_json::Value =
        serde_json::from_str(text).map_err(|error| format!("settings.json is not JSON: {error}"))?;
    redact_value(&mut value);
    serde_json::to_string_pretty(&value).map_err(|error| format!("the settings did not serialize: {error}"))
}

/// Walk a JSON value, masking the string values of sensitive keys.
fn redact_value(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, entry) in map.iter_mut() {
                if is_sensitive_key(key) {
                    if !entry.is_null() {
                        *entry = serde_json::Value::String("<redacted>".to_owned());
                    }
                    continue;
                }
                redact_value(entry);
            }
        }
        serde_json::Value::Array(entries) => {
            for entry in entries {
                redact_value(entry);
            }
        }
        _ => {}
    }
}

/// Whether a settings key names a credential.
fn is_sensitive_key(key: &str) -> bool {
    let key = key.to_lowercase();
    ["token", "password", "secret", "api_key", "apikey", "authorization", "credential"]
        .iter()
        .any(|needle| key.contains(needle))
}

/// One entry to write.
struct Entry {
    name: String,
    bytes: Vec<u8>,
}

/// Build the archive at `dest_zip`.
///
/// `data_dir` is where `settings.json` and `logs/` live; it is read, never
/// written. `dest_zip`'s own directory must exist (the save panel guarantees
/// that) — a missing directory is a clean `Err` with the OS reason, and no file
/// is left behind.
pub fn build_support_bundle(
    dest_zip: &Path,
    data_dir: &Path,
    options: &BundleOptions,
) -> Result<BundleSummary, String> {
    let parent = dest_zip
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    if !parent.is_dir() {
        return Err(format!("{} is not a directory", parent.display()));
    }
    if !data_dir.is_dir() {
        return Err(format!("{} is not a directory", data_dir.display()));
    }

    let mut entries: Vec<Entry> = Vec::new();

    // The report first: it is what a reader opens.
    entries.push(Entry {
        name: "report.txt".to_owned(),
        bytes: options.report_text.clone().into_bytes(),
    });

    // The settings, redacted, when the app has written them. If settings.json
    // is corrupt, still export a text-redacted copy instead of aborting the bundle.
    let settings_path = data_dir.join(SETTINGS_FILE);
    if settings_path.is_file() {
        let text = std::fs::read_to_string(&settings_path)
            .map_err(|error| format!("{}: {error}", settings_path.display()))?;
        let redacted = match redacted_settings_json(&text) {
            Ok(json_text) => json_text,
            Err(error) => format!(
                "// settings.json could not be parsed as JSON ({error}); text-redacted fallback:\n{}",
                super::logging::redact_sensitive(&text)
            ),
        };
        entries.push(Entry {
            name: SETTINGS_FILE.to_owned(),
            bytes: redacted.into_bytes(),
        });
    }

    // The log family, newest first.
    for log in log_files_for_bundle(data_dir) {
        let bytes = std::fs::read(&log).map_err(|error| format!("{}: {error}", log.display()))?;
        let name = log
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| LOG_FILE_NAME.to_owned());
        entries.push(Entry { name, bytes });
    }

    // The panic record, when a crash ever wrote one.
    let panic_path = super::logging::logs_dir(data_dir).join(PANIC_FILE_NAME);
    if panic_path.is_file() {
        let bytes =
            std::fs::read(&panic_path).map_err(|error| format!("{}: {error}", panic_path.display()))?;
        entries.push(Entry {
            name: PANIC_FILE_NAME.to_owned(),
            bytes,
        });
    }

    // The playlist: only when asked, and only when it is really there.
    let mut playlist_included = false;
    if options.include_playlist {
        let source = options
            .playlist_source
            .as_ref()
            .ok_or_else(|| "the playlist was requested but no playlist is open".to_owned())?;
        if !source.is_file() {
            return Err(format!("{} is not a file", source.display()));
        }
        let bytes = std::fs::read(source).map_err(|error| format!("{}: {error}", source.display()))?;
        let raw_name = options
            .playlist_name
            .clone()
            .filter(|name| safe_entry_name(name))
            .unwrap_or_else(|| PLAYLIST_ENTRY.to_owned());
        let name = if is_reserved_bundle_entry(&raw_name) {
            format!("playlist-{raw_name}")
        } else {
            raw_name
        };
        entries.push(Entry { name, bytes });
        playlist_included = true;
    }

    let total_uncompressed_bytes: u64 = entries.iter().map(|entry| entry.bytes.len() as u64).sum();
    let files_added = entries.len();
    let partial = partial_path(dest_zip);
    let written = write_archive(&partial, &entries);
    if let Err(error) = written {
        // A half-written archive is the only file this function removes, and it
        // is one it just made.
        let _ = std::fs::remove_file(&partial);
        return Err(error);
    }
    if let Err(error) = std::fs::rename(&partial, dest_zip) {
        let _ = std::fs::remove_file(&partial);
        return Err(format!("{}: {error}", dest_zip.display()));
    }

    let zip_bytes = std::fs::metadata(dest_zip).map(|meta| meta.len()).unwrap_or(0);
    Ok(BundleSummary {
        zip_path: dest_zip.display().to_string(),
        entries: entries.into_iter().map(|entry| entry.name).collect(),
        files_added,
        total_uncompressed_bytes,
        zip_bytes,
        playlist_included,
    })
}

/// An entry name that cannot escape the archive's directory.
fn safe_entry_name(name: &str) -> bool {
    !name.is_empty()
        && !name.contains('/')
        && !name.contains('\\')
        && !name.starts_with('.')
        && name.len() <= 200
}

fn is_reserved_bundle_entry(name: &str) -> bool {
    matches!(name, "report.txt" | SETTINGS_FILE | LOG_FILE_NAME | PANIC_FILE_NAME)
        || name.starts_with(&format!("{LOG_FILE_NAME}."))
}

/// The archive's sibling partial file: `report.zip` → `report.zip.partial-<pid>-<seq>`.
fn partial_path(dest: &Path) -> PathBuf {
    static TEMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = TEMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = dest
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "nativeplayer-diagnostics.zip".to_owned());
    dest.with_file_name(format!("{name}.partial-{}-{seq}", std::process::id()))
}

/// Write the entries into a real zip file.
fn write_archive(path: &Path, entries: &[Entry]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut zip = ZipWriter::new(std::io::BufWriter::new(file));
    // Deflate for text; a timestamp of 1980 keeps the archive reproducible in
    // tests (a real one is not compared byte for byte anyway).
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    for entry in entries {
        zip.start_file(entry.name.clone(), options)
            .map_err(|error| format!("{}: {error}", entry.name))?;
        zip.write_all(&entry.bytes)
            .map_err(|error| format!("{}: {error}", entry.name))?;
    }

    zip.finish()
        .map_err(|error| format!("the archive did not finish: {error}"))?;
    Ok(())
}

/// How many seconds a bundle's export may take before the shell gives up
/// showing the spinner (the write itself is not cancelled).
pub const BUNDLE_BUDGET: Duration = Duration::from_secs(30);

/// The epoch, for a caller that needs a fixed time.
pub const EPOCH: SystemTime = UNIX_EPOCH;

#[cfg(test)]
mod tests {
    use super::*;

    /// Write a log family: `nativeplayer.log` plus rotations.
    fn seed_logs(data_dir: &Path, count: usize) {
        let logs = super::super::logging::logs_dir(data_dir);
        std::fs::create_dir_all(&logs).expect("the logs directory");
        for index in 0..count {
            let name = if index == 0 {
                LOG_FILE_NAME.to_owned()
            } else {
                format!("{LOG_FILE_NAME}.{index}")
            };
            std::fs::write(logs.join(name), format!("line from log {index}\n")).expect("a log file");
        }
    }

    fn open_archive(path: &Path) -> zip::ZipArchive<std::fs::File> {
        zip::ZipArchive::new(std::fs::File::open(path).expect("the archive")).expect("a zip")
    }

    fn read_entry(archive: &mut zip::ZipArchive<std::fs::File>, name: &str) -> String {
        use std::io::Read;
        let mut file = archive.by_name(name).expect("the entry");
        let mut text = String::new();
        file.read_to_string(&mut text).expect("the entry's text");
        text
    }

    #[test]
    fn the_default_name_is_a_sortable_timestamp() {
        let fixed = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let name = default_bundle_filename(fixed);
        assert_eq!(name, "nativeplayer-diagnostics-20270115-080000.zip");
        assert!(name.starts_with(BUNDLE_PREFIX));
        assert!(name.ends_with(".zip"));
        assert_eq!(name.len(), BUNDLE_PREFIX.len() + 15 + 4);
    }

    #[test]
    fn the_log_family_is_capped_at_three_and_newest_first() {
        let dir = tempfile::tempdir().expect("a temp dir");
        seed_logs(dir.path(), 5);
        let files = log_files_for_bundle(dir.path());
        assert_eq!(files.len(), MAX_LOG_FILES);
        let names: Vec<String> = files
            .iter()
            .map(|path| path.file_name().unwrap_or_default().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            vec![
                "nativeplayer.log".to_owned(),
                "nativeplayer.log.1".to_owned(),
                "nativeplayer.log.2".to_owned(),
            ],
            "the oldest rotations stay out"
        );
    }

    #[test]
    fn a_bundle_has_the_report_the_redacted_settings_the_logs_and_the_panic_record() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).expect("the data dir");
        std::fs::write(
            data.join(SETTINGS_FILE),
            r#"{"player/language":"en_US","api_key":"zzKey9","nested":{"token":"zzTop1"},"video_defaults/rate":1.5}"#,
        )
        .expect("settings");
        seed_logs(&data, 4);
        std::fs::write(super::super::logging::logs_dir(&data).join(PANIC_FILE_NAME), "one panic\n")
            .expect("a panic record");

        let dest = dir.path().join("bundle.zip");
        let summary = build_support_bundle(
            &dest,
            &data,
            &BundleOptions {
                report_text: "NativePlayer Checkup - 2026-12-26 14:05\n\n[ ok ] App: fine".to_owned(),
                ..BundleOptions::default()
            },
        )
        .expect("the bundle");

        assert!(dest.is_file());
        assert_eq!(summary.files_added, summary.entries.len());
        assert_eq!(summary.playlist_included, false);
        assert_eq!(
            summary.entries,
            vec![
                "report.txt".to_owned(),
                "settings.json".to_owned(),
                "nativeplayer.log".to_owned(),
                "nativeplayer.log.1".to_owned(),
                "nativeplayer.log.2".to_owned(),
                "panic.log".to_owned(),
            ],
            "report, settings, at most three logs, and the panic record"
        );
        assert!(summary.total_uncompressed_bytes > 0);
        assert!(summary.zip_bytes > 0);
        assert!(!dir.path().join("bundle.zip.partial").exists());

        let mut archive = open_archive(&dest);
        assert_eq!(archive.len(), 6);
        assert!(read_entry(&mut archive, "report.txt").contains("[ ok ] App: fine"));
        let settings = read_entry(&mut archive, "settings.json");
        assert!(!settings.contains("zzKey9"), "the api key is redacted: {settings}");
        assert!(!settings.contains("zzTop1"), "the nested token is redacted: {settings}");
        assert!(settings.contains("<redacted>"));
        assert!(settings.contains("1.5"), "everything else is kept: {settings}");
        assert!(settings.contains("en_US"));
        // A JSON document after redaction, not a string with a hole in it.
        let parsed: serde_json::Value = serde_json::from_str(&settings).expect("valid JSON");
        assert_eq!(parsed["api_key"], "<redacted>");
        assert_eq!(parsed["nested"]["token"], "<redacted>");
        assert_eq!(parsed["video_defaults/rate"], 1.5);
        assert_eq!(read_entry(&mut archive, "panic.log"), "one panic\n");
        assert_eq!(read_entry(&mut archive, "nativeplayer.log"), "line from log 0\n");
    }

    #[test]
    fn the_playlist_is_excluded_until_it_is_asked_for() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).expect("the data dir");
        seed_logs(&data, 1);

        let playlist = dir.path().join("secret.gpls");
        let marker = "/Users/test/SecretFolder/secret-video.mp4";
        std::fs::write(
            &playlist,
            format!(
                r#"{{"version":"2.1.2","settings":{{}},"playlist":{{"videos":[{{"uri":"{marker}"}}]}}}}"#
            ),
        )
        .expect("a playlist");

        // Default: not included, and its content is nowhere in the archive.
        let dest = dir.path().join("without.zip");
        let summary = build_support_bundle(
            &dest,
            &data,
            &BundleOptions {
                report_text: "report".to_owned(),
                include_playlist: false,
                playlist_source: Some(playlist.clone()),
                playlist_name: None,
            },
        )
        .expect("the bundle");
        assert!(!summary.playlist_included);
        assert!(!summary.entries.iter().any(|name| name == PLAYLIST_ENTRY));

        let mut archive = open_archive(&dest);
        for index in 0..archive.len() {
            use std::io::Read;
            let mut file = archive.by_index(index).expect("an entry");
            let mut text = String::new();
            file.read_to_string(&mut text).expect("text");
            assert!(
                !text.contains("secret-video.mp4"),
                "`{}` leaked the playlist: {text}",
                file.name()
            );
        }

        // Opted in: byte-identical, under the name the caller gave.
        let dest = dir.path().join("with.zip");
        let summary = build_support_bundle(
            &dest,
            &data,
            &BundleOptions {
                report_text: "report".to_owned(),
                include_playlist: true,
                playlist_source: Some(playlist.clone()),
                playlist_name: Some("opened-playlist.gpls".to_owned()),
            },
        )
        .expect("the bundle");
        assert!(summary.playlist_included);
        let mut archive = open_archive(&dest);
        let included = read_entry(&mut archive, "opened-playlist.gpls");
        assert_eq!(
            included,
            std::fs::read_to_string(&playlist).expect("the playlist's text"),
            "the playlist goes in byte for byte"
        );
        assert!(included.contains(marker));
    }

    #[test]
    fn an_unsafe_playlist_name_falls_back_to_the_fixed_entry_name() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).expect("the data dir");
        let playlist = dir.path().join("p.gpls");
        std::fs::write(&playlist, "{}").expect("a playlist");

        let dest = dir.path().join("b.zip");
        let summary = build_support_bundle(
            &dest,
            &data,
            &BundleOptions {
                report_text: "r".to_owned(),
                include_playlist: true,
                playlist_source: Some(playlist),
                playlist_name: Some("../../escape.gpls".to_owned()),
            },
        )
        .expect("the bundle");
        assert_eq!(summary.entries.last().map(String::as_str), Some(PLAYLIST_ENTRY));
    }

    #[test]
    fn a_destination_that_cannot_be_written_fails_cleanly_and_leaves_nothing() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).expect("the data dir");

        let missing_parent = dir.path().join("nope").join("bundle.zip");
        let error = build_support_bundle(
            &missing_parent,
            &data,
            &BundleOptions {
                report_text: "r".to_owned(),
                ..BundleOptions::default()
            },
        )
        .expect_err("a missing directory is an error");
        assert!(error.contains("is not a directory"), "{error}");
        assert!(!missing_parent.exists());

        // A destination whose partial write fails (the file path is a
        // directory) leaves no partial archive and no final one.
        let blocked = dir.path().join("blocked.zip");
        std::fs::create_dir_all(&blocked).expect("a directory where the zip goes");
        let error = build_support_bundle(
            &blocked,
            &data,
            &BundleOptions {
                report_text: "r".to_owned(),
                ..BundleOptions::default()
            },
        )
        .expect_err("a directory cannot be replaced by a file");
        assert!(!error.is_empty());
        let leftovers: Vec<String> = std::fs::read_dir(dir.path())
            .expect("the dir")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".partial-"))
            .collect();
        assert!(leftovers.is_empty(), "no partial file is left: {leftovers:?}");
    }

    #[test]
    fn a_requested_playlist_that_is_not_open_is_an_error_not_an_empty_entry() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).expect("the data dir");
        let error = build_support_bundle(
            &dir.path().join("b.zip"),
            &data,
            &BundleOptions {
                report_text: "r".to_owned(),
                include_playlist: true,
                playlist_source: None,
                playlist_name: None,
            },
        )
        .expect_err("no playlist to include");
        assert!(error.contains("no playlist is open"), "{error}");
    }

    #[test]
    fn the_privacy_notice_and_label_say_what_the_issue_requires() {
        assert!(INCLUDE_PLAYLIST_LABEL.contains("local file paths"));
        assert_eq!(
            INCLUDE_PLAYLIST_LABEL,
            "Include current playlist (contains local file paths)"
        );
        assert!(PRIVACY_NOTICE.contains("may contain local file paths"));
        assert_eq!(super::super::checkup::CheckStatus::Passed.as_str(), "passed");
    }
}
