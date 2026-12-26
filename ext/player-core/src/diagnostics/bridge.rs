//! `Diagnostics`, the `#[module]` the shell imports from `player-core` (P3.6,
//! issue #30).
//!
//! The split follows the issue's threading rule. Every probe that could block —
//! opening a libmpv handle, decoding the self-check clip, writing a zip — runs
//! on NSH's **blocking pool** through `blocking(...)`, so the Checkup list fills
//! in while the UI keeps painting and playback is never touched. The shell owns
//! the run: it calls one member per row, shows each answer as it arrives, and
//! guards against a stale run with its own generation counter. Nothing in this
//! module holds state between calls except the last decoder the self-check saw.
//!
//! Every answer is a JSON envelope (`{"ok": true, "result": …}` /
//! `{"ok": false, "error": …}`), never an exception, so the shell shows a
//! notice and keeps going. `result` is always a `CheckResult`
//! (`{"status", "summary", "hint"}`), and `data` carries the raw facts a
//! support engineer may want — the candidate list, the version strings, the
//! decode numbers — so the dialog can show detail without re-probing.
//!
//! The members:
//!
//! | member | what it answers |
//! |---|---|
//! | `plan()` | the rows, grouped, all pending (the dialog draws the list from it) |
//! | `constants()` | the strings both sides must agree on (privacy notice, label, bundle prefix, row ids) |
//! | `checkAppInfo(displaysJson)` | app/NSH/macOS/CPU and the displays the shell passed |
//! | `checkDataDirectory(dataDir)` | the resolved data directory and whether the shell and the store agree |
//! | `checkLibrary()` | where libmpv came from, or the exact reason there is none |
//! | `checkRuntime()` | mpv/FFmpeg/API versions, zimg, the software pixel format |
//! | `checkFilters()` | the filter and demuxer counts, and what this build is missing |
//! | `checkSelfCheck()` | a real decode of the committed clip, with position and ms |
//! | `checkVideoToolbox()` | `VTIsHardwareDecodeSupported` for H.264 and HEVC |
//! | `checkStorage(dataDir, screenshotsDir)` | the three directories and the free space |
//! | `report(rowsJson)` | the plain-text report the copy button puts on the clipboard |
//! | `defaultBundleFilename()` | the save panel's suggested name |
//! | `exportSupportBundle(requestJson)` | the `.zip` |
//! | `installLogging(dataDir)` | the rotating log and the panic hook (idempotent) |
//! | `setDebugLogging(enabled)` | the log level |
//!
//! **No test calls `exportSupportBundle`'s save panel or `report`'s clipboard
//! with the general pasteboard**: the TSX controller injects a clipboard port
//! and a save-dialog port, so the headless tests exercise the controller with
//! fakes and the Rust side is proved by `cargo test` against a private
//! pasteboard and a temporary directory.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use nsh_core::prelude::*;
use serde_json::{Value, json};

use super::bundle::{
    INCLUDE_PLAYLIST_LABEL, PRIVACY_NOTICE, build_support_bundle, default_bundle_filename_now,
};
use super::checkup::{CheckResult, CheckStatus, CheckupPlan};
use super::logging::{
    LogInitOutcome, ensure_panic_hook_installed, init_file_logging, installed_logs_dir, log_event,
    log_level_filter, log_startup_summary, logs_dir, panic_file_path, set_debug_logging,
};
use super::probe::{
    DisplaySummary, SELF_CHECK_TIMEOUT, app_info, app_info_check, filters_check, last_decoder_text,
    library_check, library_probe, plan, run_self_check, runtime_check, runtime_probe,
    self_check_check, storage_checks, storage_probe, videotoolbox_check, videotoolbox_support,
};
use super::report::{build_report_with_summary, local_minutes, rows_from_json};

/// A failure envelope: never an exception across the bridge.
fn failure(error: impl Into<String>) -> String {
    json!({ "ok": false, "error": error.into() }).to_string()
}

/// A row's envelope: the check's answer plus whatever facts the dialog may show.
fn row(result: CheckResult, data: Value) -> String {
    json!({ "ok": true, "result": result, "data": data }).to_string()
}

/// A skipped row (libmpv is not there, so there is nothing to measure).
fn skipped(summary: impl Into<String>, hint: impl Into<String>) -> String {
    row(CheckResult::new(CheckStatus::Skipped, summary, hint), Value::Null)
}

/// The `Diagnostics` TSX-facing module.
#[module]
pub struct Diagnostics;

#[module]
impl Diagnostics {
    /// The rows the dialog draws, in run order, all pending.
    pub fn plan() -> String {
        let plan: CheckupPlan = plan();
        match serde_json::to_value(&plan) {
            Ok(plan) => json!({ "ok": true, "plan": plan }).to_string(),
            Err(error) => failure(format!("the plan did not serialize: {error}")),
        }
    }

    /// The strings and numbers both sides must agree on.
    pub fn constants() -> String {
        json!({
            "ok": true,
            "constants": {
                "reportTitle": super::report::REPORT_TITLE,
                "nshVersion": super::probe::NSH_VERSION,
                "privacyNotice": PRIVACY_NOTICE,
                "includePlaylistLabel": INCLUDE_PLAYLIST_LABEL,
                "bundlePrefix": super::bundle::BUNDLE_PREFIX,
                "playlistEntry": super::bundle::PLAYLIST_ENTRY,
                "maxLogFiles": super::bundle::MAX_LOG_FILES,
                "logMaxBytes": super::logging::LOG_MAX_BYTES,
                "logKeepRotated": super::logging::LOG_KEEP_ROTATED,
                "logFileName": super::logging::LOG_FILE_NAME,
                "panicFileName": super::logging::PANIC_FILE_NAME,
                "selfCheckTimeoutMs": u64::try_from(SELF_CHECK_TIMEOUT.as_millis()).unwrap_or(10_000),
                "statusTags": {
                    "passed": CheckStatus::Passed.tag(),
                    "warning": CheckStatus::Warning.tag(),
                    "failed": CheckStatus::Failed.tag(),
                    "skipped": CheckStatus::Skipped.tag(),
                    "pending": super::checkup::status_tag(None),
                },
                "pendingSummary": "Not run",
            }
        })
        .to_string()
    }

    /// "App and hardware": the versions and the machine, with the shell's
    /// displays folded in.
    ///
    /// Runs a few bounded millisecond system queries (a `sysctl` version string)
    /// synchronously by design; the libmpv handle, decode and zip work all use
    /// `blocking`.
    pub fn check_app_info(displays_json: String) -> String {
        let displays = match DisplaySummary::from_json(&displays_json) {
            Ok(displays) => displays,
            Err(error) => return failure(error),
        };
        let info = app_info();
        let result = app_info_check(&info, &displays);
        match serde_json::to_value(&info) {
            Ok(data) => {
                let mut envelope: Value = serde_json::from_str(&row(result, data))
                    .unwrap_or_else(|_| json!({ "ok": true }));
                envelope["data"]["displays"] = json!({
                    "count": displays.count,
                    "scales": displays.scales,
                });
                envelope.to_string()
            }
            Err(error) => failure(format!("the app info did not serialize: {error}")),
        }
    }

    /// "Data directory": the path the shell passed, whether it exists, and
    /// whether the store would resolve the same one.
    ///
    /// The two sides of that parity are the shell's `process.dataDir` and the
    /// store's own precedence (`--user-data-dir`, then `NATIVEPLAYER_DATA_DIR`,
    /// then the host's directory). They differ only when the test hook is set,
    /// which is exactly what a support report should show.
    pub fn check_data_directory(data_dir: String) -> String {
        let shell = Path::new(&data_dir);
        let env_dir = std::env::var("NATIVEPLAYER_DATA_DIR").ok();
        let resolved = crate::settings::store::Store::resolve_data_dir(
            None,
            env_dir.as_deref(),
            Some(&data_dir),
        );
        let resolved = resolved.unwrap_or_else(|| shell.to_path_buf());
        let exists = shell.is_dir();
        let agree = resolved == shell;

        let summary = if agree {
            format!("{} (shell and store agree)", resolved.display())
        } else {
            format!(
                "{} (the store resolves {}: NATIVEPLAYER_DATA_DIR is set)",
                shell.display(),
                resolved.display()
            )
        };
        let result = if !exists {
            CheckResult::new(
                CheckStatus::Failed,
                summary,
                "The data directory does not exist; NativePlayer creates it on first launch."
                    .to_owned(),
            )
        } else if !agree {
            CheckResult::new(
                CheckStatus::Warning,
                summary,
                "A test hook overrides the data directory: settings and logs are being written elsewhere."
                    .to_owned(),
            )
        } else {
            CheckResult::passed(summary)
        };

        row(
            result,
            json!({
                "shellDataDir": shell.display().to_string(),
                "resolvedDataDir": resolved.display().to_string(),
                "exists": exists,
                "parity": agree,
            }),
        )
    }

    /// "libmpv library": the search list, the winner and its rule.
    ///
    /// Runs a few bounded millisecond candidate `exists()` stats plus the
    /// loader's own (already cached) dlopen synchronously by design; every
    /// potentially slow operation in this module uses `blocking`.
    pub fn check_library() -> String {
        let probe = library_probe(None);
        let result = library_check(&probe);
        match serde_json::to_value(&probe) {
            Ok(data) => row(result, data),
            Err(error) => failure(format!("the library probe did not serialize: {error}")),
        }
    }

    /// "libmpv runtime": the version strings and zimg, from one throwaway
    /// handle (blocking pool: a handle opens in tens of milliseconds, and it
    /// must not sit on the UI thread).
    pub async fn check_runtime() -> String {
        blocking(|| {
            let library = match crate::ffi::LoadedLibmpv::load() {
                Ok(library) => library,
                Err(error) => {
                    return skipped(
                        format!("libmpv did not load: {}", error.problem_kind()),
                        error.to_string(),
                    );
                }
            };
            match runtime_probe(&library) {
                Ok(probe) => {
                    let result = runtime_check(&probe);
                    match serde_json::to_value(&probe) {
                        Ok(data) => row(result, data),
                        Err(error) => failure(format!("the runtime probe did not serialize: {error}")),
                    }
                }
                Err(error) => row(
                    CheckResult::new(CheckStatus::Failed, "the probe handle did not answer", error),
                    Value::Null,
                ),
            }
        })
        .await
        .unwrap_or_else(|error| failure(format!("the runtime probe task failed: {error}")))
    }

    /// "Filters and effects": what the build can and cannot do.
    pub async fn check_filters() -> String {
        blocking(|| {
            let library = match crate::ffi::LoadedLibmpv::load() {
                Ok(library) => library,
                Err(error) => {
                    return skipped(
                        format!("libmpv did not load: {}", error.problem_kind()),
                        error.to_string(),
                    );
                }
            };
            match runtime_probe(&library) {
                Ok(probe) => {
                    let result = filters_check(&probe);
                    row(
                        result,
                        json!({
                            "hasZimg": probe.has_zimg,
                            "softwareFormat": probe.software_format,
                            "filterCount": probe.filters.len(),
                            "demuxerCount": probe.demuxers.len(),
                            "gpuContexts": probe.gpu_contexts,
                            "unavailableDeinterlace": probe.unavailable_deinterlace,
                        }),
                    )
                }
                Err(error) => row(
                    CheckResult::new(CheckStatus::Failed, "the probe handle did not answer", error),
                    Value::Null,
                ),
            }
        })
        .await
        .unwrap_or_else(|error| failure(format!("the filters probe task failed: {error}")))
    }

    /// "Decode self-check": a real decode of the committed clip on an isolated,
    /// silent handle, bounded by [`SELF_CHECK_TIMEOUT`].
    pub async fn check_self_check() -> String {
        blocking(|| {
            let run = run_self_check(None, SELF_CHECK_TIMEOUT);
            let result = self_check_check(&run);
            match serde_json::to_value(&run) {
                Ok(data) => row(result, data),
                Err(error) => failure(format!("the self-check did not serialize: {error}")),
            }
        })
        .await
        .unwrap_or_else(|error| failure(format!("the self-check task failed: {error}")))
    }

    /// "VideoToolbox support": the framework's own answer for H.264 and HEVC,
    /// plus the decoder the last self-check engaged.
    pub fn check_video_toolbox() -> String {
        let support = videotoolbox_support();
        let engaged = last_decoder_text();
        // The framework's answer is `hwdec-current`'s vocabulary: `no` is
        // software, `videotoolbox`/`videotoolbox-copy` are the hardware modes.
        let engaged = engaged.as_deref().map(|decoder| match decoder {
            "no" => "software",
            "videotoolbox" => "videotoolbox",
            "videotoolbox-copy" => "videotoolbox-copy",
            other => other,
        });
        let result = videotoolbox_check(&support, engaged);
        row(
            result,
            json!({
                "h264": support.h264,
                "hevc": support.hevc,
                "lastDecoder": engaged,
            }),
        )
    }

    /// "Settings file", "Logs folder", "Screenshots folder", "Free disk
    /// space": four rows in one answer, because they are four cheap file-system
    /// calls on one directory pair.
    ///
    /// Runs a few bounded millisecond file-system queries (a write/unlink probe
    /// and a `statvfs`) synchronously by design; the libmpv handle, decode and
    /// zip work all use `blocking`.
    pub fn check_storage(data_dir: String, screenshots_dir: String) -> String {
        let probe = storage_probe(Path::new(&data_dir), Path::new(&screenshots_dir));
        let rows = storage_checks(&probe);
        let payload: Vec<Value> = rows
            .into_iter()
            .map(|(title, result)| json!({ "title": title, "result": result }))
            .collect();
        json!({
            "ok": true,
            "rows": payload,
            "data": {
                "settingsFile": probe.settings_file,
                "settingsExists": probe.settings_exists,
                "logsDir": probe.logs_dir.path,
                "logsDirExists": probe.logs_dir.exists,
                "screenshotsDir": probe.screenshots_dir.path,
                "screenshotsDirExists": probe.screenshots_dir.exists,
                "freeBytes": probe.free_bytes,
                "freeBytesError": probe.free_bytes_error,
            }
        })
        .to_string()
    }

    /// The plain-text report for the rows the shell has.
    ///
    /// `rows_json` is `[[title, result|null], …]` — a row that never ran stays
    /// `null` and prints as `[ -- ] …: Not run`, which is upstream's own
    /// contract for an abandoned run.
    pub fn report(rows_json: String) -> String {
        let rows = match rows_from_json(&rows_json) {
            Ok(rows) => rows,
            Err(error) => return failure(error),
        };
        let (text, summary) = build_report_with_summary(&rows, SystemTime::now());
        json!({
            "ok": true,
            "text": text,
            "summary": summary,
            "now": local_minutes(SystemTime::now()),
        })
        .to_string()
    }

    /// The name the save panel suggests:
    /// `nativeplayer-diagnostics-YYYYMMDD-HHMMSS.zip`.
    pub fn default_bundle_filename() -> String {
        json!({ "ok": true, "filename": default_bundle_filename_now() }).to_string()
    }

    /// Build the support bundle at the path the user picked.
    ///
    /// The request is
    /// `{destPath, dataDir, reportText, includePlaylist, playlistPath?, playlistName?}`.
    /// The write runs on the blocking pool; the playlist is read **only** when
    /// `includePlaylist` is true. A failure names the path and the OS reason and
    /// leaves no partial archive behind.
    pub async fn export_support_bundle(request_json: String) -> String {
        blocking(move || export_now(&request_json))
            .await
            .unwrap_or_else(|error| failure(format!("the export task failed: {error}")))
    }

    /// Install the rotating file log and the one-shot panic hook for `data_dir`.
    ///
    /// Idempotent: the second call (a hot reload, a second window) reports
    /// `already_initialized` instead of failing on `log::set_logger`, and it
    /// never chains a second panic hook — `panicHook` answers `already_installed`
    /// and one panic is one record. The hook is the process-lifetime form
    /// (`ensure_panic_hook_installed`): it writes to `panicFile` below and keeps
    /// chaining to whatever hook was installed before it.
    pub fn install_logging(data_dir: String) -> String {
        match init_file_logging(Path::new(&data_dir)) {
            Ok(outcome) => {
                let hook_installed = ensure_panic_hook_installed(Path::new(&data_dir));
                let logs = installed_logs_dir().unwrap_or_else(|| logs_dir(Path::new(&data_dir)));
                json!({
                    "ok": true,
                    "outcome": match outcome {
                        LogInitOutcome::Initialized => "initialized",
                        LogInitOutcome::AlreadyInitialized => "already_initialized",
                    },
                    "logsDir": logs.display().to_string(),
                    "panicFile": panic_file_path(Path::new(&data_dir)).display().to_string(),
                    "panicHook": if hook_installed { "installed" } else { "already_installed" },
                    "level": format!("{:?}", log_level_filter()).to_lowercase(),
                })
                .to_string()
            }
            Err(error) => failure(error),
        }
    }

    /// Apply the debug level to this process's logger: `true` writes `Debug`
    /// records, `false` writes `Info` and above.
    ///
    /// The **choice** is the shell's: it persists the boolean
    /// `player/debug_logging` through the settings store (`Kind::Bool`) and
    /// restores it when the controller is built. This member only moves the live
    /// filter, so a call never writes settings and never surprises the store.
    pub fn set_debug_logging(enabled: bool) -> String {
        set_debug_logging(enabled);
        json!({
            "ok": true,
            "level": format!("{:?}", log_level_filter()).to_lowercase(),
        })
        .to_string()
    }

    /// Log the startup facts a bug report needs: the versions, the data
    /// directory and the decode mode the shell resolved.
    pub fn log_startup(app_version: String, nsh_version: String, decode_mode: String, data_dir: String) -> String {
        let path = Path::new(&data_dir);
        log_startup_summary(
            &app_version,
            &nsh_version,
            None,
            &decode_mode,
            "not measured yet",
            path,
        );
        log_event(
            log::Level::Info,
            "diagnostics",
            &format!("checkup plan: {} rows", plan().check_titles().len()),
        );
        json!({
            "ok": true,
            "logFile": super::logging::log_file_path(path).display().to_string(),
        })
        .to_string()
    }
}

/// `export_support_bundle`'s job, on the blocking pool.
fn export_now(request_json: &str) -> String {
    let request: Value = match serde_json::from_str(request_json) {
        Ok(request) => request,
        Err(error) => return failure(format!("the export request is not JSON: {error}")),
    };
    let Some(dest) = request.get("destPath").and_then(Value::as_str) else {
        return failure("the export request has no destination path");
    };
    let Some(data_dir) = request.get("dataDir").and_then(Value::as_str) else {
        return failure("the export request has no data directory");
    };
    let report_text = request
        .get("reportText")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let include_playlist = request
        .get("includePlaylist")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let playlist_source: Option<PathBuf> = request
        .get("playlistPath")
        .and_then(Value::as_str)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from);
    let playlist_name = request
        .get("playlistName")
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .map(str::to_owned);

    let options = super::bundle::BundleOptions {
        report_text,
        include_playlist,
        playlist_source,
        playlist_name,
    };

    match build_support_bundle(Path::new(dest), Path::new(data_dir), &options) {
        Ok(summary) => {
            log_event(
                log::Level::Info,
                "diagnostics",
                &format!(
                    "support bundle written to {} ({} entries, {} bytes)",
                    summary.zip_path, summary.files_added, summary.zip_bytes
                ),
            );
            match serde_json::to_value(&summary) {
                Ok(data) => json!({ "ok": true, "summary": data }).to_string(),
                Err(error) => failure(format!("the bundle summary did not serialize: {error}")),
            }
        }
        Err(error) => {
            log_event(
                log::Level::Warn,
                "diagnostics",
                &format!("support bundle failed: {error}"),
            );
            failure(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A JSON envelope's fields.
    fn envelope(json: &str) -> Value {
        serde_json::from_str(json).expect("an envelope")
    }

    #[test]
    fn the_plan_lists_every_row_as_pending() {
        let answer = envelope(&Diagnostics::plan());
        assert_eq!(answer["ok"], true);
        let plan = &answer["plan"];
        assert_eq!(plan["title"], super::super::report::REPORT_TITLE);
        let groups = plan["groups"].as_array().expect("groups");
        assert_eq!(groups.len(), 3);
        let rows: Vec<&Value> = groups
            .iter()
            .flat_map(|group| group["checks"].as_array().expect("checks"))
            .collect();
        assert_eq!(rows.len(), 11);
        assert!(rows.iter().all(|row| row["result"].is_null()));
    }

    #[test]
    fn the_constants_are_the_strings_both_sides_use() {
        let answer = envelope(&Diagnostics::constants());
        assert_eq!(answer["ok"], true);
        let constants = &answer["constants"];
        assert_eq!(constants["includePlaylistLabel"], INCLUDE_PLAYLIST_LABEL);
        assert_eq!(constants["privacyNotice"], PRIVACY_NOTICE);
        assert_eq!(constants["pendingSummary"], "Not run");
        assert_eq!(constants["statusTags"]["pending"], "[ -- ]");
        assert_eq!(constants["statusTags"]["passed"], "[ ok ]");
        assert_eq!(constants["logFileName"], "nativeplayer.log");
        assert_eq!(constants["maxLogFiles"], 3);
        assert_eq!(constants["selfCheckTimeoutMs"], 10_000);
    }

    #[test]
    fn the_data_directory_row_reports_parity_and_creation() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let answer = envelope(&Diagnostics::check_data_directory(
            dir.path().display().to_string(),
        ));
        assert_eq!(answer["ok"], true);
        assert_eq!(answer["result"]["status"], "passed");
        assert_eq!(answer["data"]["parity"], true);
        assert!(answer["result"]["summary"]
            .as_str()
            .unwrap_or_default()
            .contains("agree"));

        let missing = envelope(&Diagnostics::check_data_directory(
            dir.path().join("nope").display().to_string(),
        ));
        assert_eq!(missing["result"]["status"], "failed");
        assert_eq!(missing["data"]["exists"], false);
    }

    #[test]
    fn the_storage_rows_come_back_with_their_titles() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let answer = envelope(&Diagnostics::check_storage(
            dir.path().display().to_string(),
            dir.path().display().to_string(),
        ));
        assert_eq!(answer["ok"], true);
        let rows = answer["rows"].as_array().expect("rows");
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0]["title"], "Settings file");
        assert_eq!(rows[3]["title"], "Free disk space");
        assert!(answer["data"]["freeBytes"].as_u64().unwrap_or(0) > 0);
    }

    #[test]
    fn the_report_envelope_is_upstreams_text() {
        let rows = json!([
            ["App and hardware", {"status":"passed","summary":"0.1.0","hint":""}],
            ["libmpv library", null]
        ])
        .to_string();
        let answer = envelope(&Diagnostics::report(rows));
        assert_eq!(answer["ok"], true);
        let text = answer["text"].as_str().expect("the report");
        assert!(text.starts_with(super::super::report::REPORT_TITLE), "{text}");
        assert!(text.contains("[ ok ] App and hardware: 0.1.0"), "{text}");
        assert!(text.contains("[ -- ] libmpv library: Not run"), "{text}");
        assert_eq!(answer["summary"]["ran"], 1);
        assert_eq!(answer["summary"]["summary"], "All good");

        let broken = envelope(&Diagnostics::report("not json".to_owned()));
        assert_eq!(broken["ok"], false);
    }

    #[test]
    fn the_bundle_name_is_the_documented_pattern() {
        let answer = envelope(&Diagnostics::default_bundle_filename());
        let name = answer["filename"].as_str().expect("a name");
        assert!(name.starts_with("nativeplayer-diagnostics-"), "{name}");
        assert!(name.ends_with(".zip"), "{name}");
        // `nativeplayer-diagnostics-YYYYMMDD-HHMMSS.zip`
        let stamp = &name["nativeplayer-diagnostics-".len()..name.len() - 4];
        assert_eq!(stamp.len(), 15, "{stamp}");
        assert_eq!(stamp.as_bytes()[8], b'-');
        assert!(stamp[..8].chars().all(|character| character.is_ascii_digit()));
        assert!(stamp[9..].chars().all(|character| character.is_ascii_digit()));
    }

    #[test]
    fn an_export_writes_the_archive_and_refuses_a_missing_request_field() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).expect("the data dir");
        let dest = dir.path().join("bundle.zip");
        let request = json!({
            "destPath": dest.display().to_string(),
            "dataDir": data.display().to_string(),
            "reportText": "NativePlayer Checkup - 2026-12-26 14:05\n\n[ ok ] App: fine",
            "includePlaylist": false,
        })
        .to_string();
        let answer = envelope(&export_now(&request));
        assert_eq!(answer["ok"], true);
        assert!(dest.is_file());
        assert!(answer["summary"]["filesAdded"].as_u64().unwrap_or(0) >= 1);
        assert_eq!(answer["summary"]["playlistIncluded"], false);

        let broken = envelope(&export_now("{}"));
        assert_eq!(broken["ok"], false);
        assert!(broken["error"]
            .as_str()
            .unwrap_or_default()
            .contains("destination"));
    }

    #[test]
    fn logging_install_is_idempotent_and_its_level_toggles() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let first = envelope(&Diagnostics::install_logging(dir.path().display().to_string()));
        assert_eq!(first["ok"], true, "{first}");
        let outcome = first["outcome"].as_str().unwrap_or_default();
        assert!(
            outcome == "initialized" || outcome == "already_initialized",
            "{outcome}"
        );
        let second = envelope(&Diagnostics::install_logging(dir.path().display().to_string()));
        assert_eq!(second["ok"], true, "{second}");
        assert_eq!(second["outcome"], "already_initialized");

        assert_eq!(envelope(&Diagnostics::set_debug_logging(true))["level"], "debug");
        assert_eq!(log::max_level(), log::LevelFilter::Debug);
        assert_eq!(envelope(&Diagnostics::set_debug_logging(false))["level"], "info");
        assert_eq!(log::max_level(), log::LevelFilter::Info);
    }
}
