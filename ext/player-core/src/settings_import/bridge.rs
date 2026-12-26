//! The `LegacyImport` nshm module the shell calls (issue #24).
//!
//! Every method answers a JSON envelope (`{"ok": true, …}` /
//! `{"ok": false, "error": …}`) and never panics across the bridge: file bytes,
//! JSON arguments and paths all come from the shell, so every one is checked.
//!
//! Methods:
//!
//! - `discover(homeDir, userDataDir, envUserDataDir, portableExeDir)` — the
//!   existing legacy candidates, with path, kind and origin. Empty arguments
//!   mean "unset"; an empty `homeDir` reads `$HOME` (production), while a test
//!   always passes a temporary home, so no automated run looks at the user's
//!   real preferences.
//! - `analyze(path)` — parse + migrate + map one file into an `ImportPlan`.
//!   Reads only; nothing is written and nothing is changed.
//! - `applyImport(dataDir, patchJson, keymapJson, sourcePath)` — back up the
//!   current settings, apply the validated patch in one atomic write, record
//!   the flag. A failure envelope carries `"applied": true` when the settings
//!   write succeeded and only the flag write failed, so the dialog can say what
//!   really happened instead of "nothing was changed" (review L1).
//! - `markOffered(dataDir, decision, sourcePath)` / `offeredState(dataDir)` /
//!   `settingsExists(dataDir)` — the one-time offer.
//! - `migrateIniText(text)` — the pure INI → migrated-map step, for diagnostics
//!   and the bridge's own tests.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use nsh_core::prelude::*;
use serde_json::{Value, json};

use super::ini;
use super::locate::{self, Kind, LocateInput};
use super::map::{self, SourceInfo};
use super::migrate;
use super::plist_read;
use super::store_io;

/// A failure envelope: never an exception across the bridge.
fn failure(error: impl Into<String>) -> String {
    json!({ "ok": false, "error": error.into() }).to_string()
}

/// An optional path argument: an empty string means "unset".
fn optional_path(value: &str) -> Option<PathBuf> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}

/// One parsed legacy file.
struct LegacyFile {
    entries: BTreeMap<String, Value>,
    parsed_entries: usize,
    skipped_values: Vec<String>,
    kind: Kind,
}

/// Read and parse a legacy file (INI or plist), decoding upstream's JSON-valued
/// settings. Never writes.
fn read_legacy_file(path: &Path) -> Result<LegacyFile, String> {
    let bytes = std::fs::read(path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;

    if bytes.is_empty() {
        return Err(format!("{} is empty", path.display()));
    }

    let kind = locate::sniff(&bytes);
    let (mut entries, skipped_values) = match kind {
        Kind::Ini => {
            let text = String::from_utf8(bytes)
                .map_err(|error| format!("{} is not UTF-8 text: {error}", path.display()))?;
            let document = ini::parse(&text);
            (document.entries, document.skipped)
        }
        Kind::Plist => {
            let document = plist_read::read(&bytes)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            (document.entries, document.skipped)
        }
    };

    if entries.is_empty() {
        return Err(format!(
            "{} holds no GridPlayer settings ({} values could not be read)",
            path.display(),
            skipped_values.len()
        ));
    }

    let parsed_entries = entries.len();
    super::decode_json_settings(&mut entries);

    Ok(LegacyFile {
        entries,
        parsed_entries,
        skipped_values,
        kind,
    })
}

/// The legacy settings import module.
#[module]
pub struct LegacyImport;

#[module]
impl LegacyImport {
    /// The existing legacy settings files, ordered from the most explicit
    /// override to the macOS plist fallbacks.
    pub fn discover(
        home_dir: String,
        user_data_dir: String,
        env_user_data_dir: String,
        portable_exe_dir: String,
    ) -> String {
        let home = optional_path(&home_dir).or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|path| !path.as_os_str().is_empty())
        });

        let Some(home) = home else {
            return failure("no home directory: pass one explicitly");
        };

        let input = LocateInput {
            home_dir: home,
            user_data_dir: optional_path(&user_data_dir),
            env_user_data_dir: optional_path(&env_user_data_dir),
            portable_exe_dir: optional_path(&portable_exe_dir),
        };

        let candidates: Vec<Value> = locate::discover(&input)
            .into_iter()
            .map(|candidate| {
                json!({
                    "path": candidate.path.display().to_string(),
                    "kind": candidate.kind.as_str(),
                    "origin": candidate.origin,
                })
            })
            .collect();

        json!({ "ok": true, "candidates": candidates }).to_string()
    }

    /// Parse, migrate and map one legacy file into an import plan.
    pub fn analyze(path: String) -> String {
        let path_buf = PathBuf::from(path.trim());

        if path_buf.as_os_str().is_empty() {
            return failure("no legacy settings file was given");
        }

        let file = match read_legacy_file(&path_buf) {
            Ok(file) => file,
            Err(error) => return failure(error),
        };

        let mut entries = file.entries;
        let warnings = migrate::migrate(&mut entries);

        let plan = map::build_plan(
            &entries,
            SourceInfo {
                path: path_buf.display().to_string(),
                kind: file.kind.as_str(),
                origin: "chosen file",
            },
            file.parsed_entries,
            file.skipped_values,
            warnings,
        );

        plan.to_json().to_string()
    }

    /// Back up the current settings, apply the validated patch atomically, and
    /// record the import.
    pub fn apply_import(
        data_dir: String,
        patch_json: String,
        keymap_json: String,
        source_path: String,
    ) -> String {
        let data_dir = PathBuf::from(data_dir.trim());
        if data_dir.as_os_str().is_empty() {
            return failure("no data directory was given");
        }

        let patch: Value = match serde_json::from_str(&patch_json) {
            Ok(value) => value,
            Err(error) => return failure(format!("the settings patch is not JSON: {error}")),
        };

        let keymap: Option<Value> = if keymap_json.trim().is_empty() {
            None
        } else {
            match serde_json::from_str::<Value>(&keymap_json) {
                Ok(value) => Some(value),
                Err(error) => {
                    return failure(format!("the keymap overrides are not JSON: {error}"));
                }
            }
        };

        let source = if source_path.trim().is_empty() {
            None
        } else {
            Some(SourceInfo {
                path: source_path,
                kind: "chosen file",
                origin: "import",
            })
        };

        match store_io::apply_import(&data_dir, &patch, keymap.as_ref(), source.as_ref()) {
            Ok(report) => store_io::apply_report_json(&report).to_string(),
            Err(error) => json!({
                "ok": false,
                "error": error.message,
                "applied": error.applied,
                "backupPath": error
                    .backup
                    .as_ref()
                    .map(|path| path.display().to_string()),
            })
            .to_string(),
        }
    }

    /// Record that the one-time offer was answered.
    pub fn mark_offered(data_dir: String, decision: String, source_path: String) -> String {
        let data_dir = PathBuf::from(data_dir.trim());
        if data_dir.as_os_str().is_empty() {
            return failure("no data directory was given");
        }

        let source = optional_path(&source_path);
        match store_io::mark_offered(&data_dir, &decision, source.as_ref().and_then(|path| path.to_str())) {
            Ok(state) => state.to_json().to_string(),
            Err(error) => failure(error),
        }
    }

    /// Read the one-time offer's state.
    pub fn offered_state(data_dir: String) -> String {
        let data_dir = PathBuf::from(data_dir.trim());
        if data_dir.as_os_str().is_empty() {
            return failure("no data directory was given");
        }

        store_io::offered_state(&data_dir).to_json().to_string()
    }

    /// Whether `settings.json` already exists (the first-launch test).
    pub fn settings_exists(data_dir: String) -> bool {
        let data_dir = PathBuf::from(data_dir.trim());
        !data_dir.as_os_str().is_empty() && store_io::settings_exists(&data_dir)
    }

    /// Parse Qt INI text, migrate it, and answer the flat map — the pure step
    /// the oracle harness and diagnostics use.
    pub fn migrate_ini_text(text: String) -> String {
        let document = ini::parse(&text);
        let mut entries = document.entries;
        let parsed_entries = entries.len();
        super::decode_json_settings(&mut entries);
        let warnings = migrate::migrate(&mut entries);

        json!({
            "ok": true,
            "parsedEntries": parsed_entries,
            "entries": entries,
            "skipped": document.skipped,
            "warnings": warnings,
        })
        .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let unique = format!(
            "np-i24-bridge-{}-{tag}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        );
        let path = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&path).expect("temp dir");
        path
    }

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(format!(
            "{}/tests/fixtures/legacy_settings/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
    }

    #[test]
    fn analyze_reads_the_real_qt_ini_fixture_and_never_writes() {
        let before = std::fs::read(fixture("settings.ini")).expect("fixture");

        let answer: Value = serde_json::from_str(&LegacyImport::analyze(
            fixture("settings.ini").display().to_string(),
        ))
        .expect("json");

        assert_eq!(answer["ok"], json!(true));
        assert_eq!(answer["source"]["kind"], json!("ini"));
        assert_eq!(answer["settings"]["playlist/grid_rows"], json!(2));
        assert_eq!(answer["settings"]["video_defaults/subtitle_size"], json!(120));
        assert_eq!(answer["settings"]["playlist/overlay_marks_shown"], json!(["paused", "loud"]));
        assert_eq!(answer["legacyKeymap"]["Play / Pause"], json!(["Ctrl+Space"]));
        // Network, update checks and SponsorBlock are counted, not imported.
        let categories: Vec<&str> = answer["ignored"]
            .as_array()
            .expect("ignored")
            .iter()
            .filter_map(|group| group["category"].as_str())
            .collect();
        assert!(categories.contains(&"network and proxy"));
        assert!(categories.contains(&"update checks"));
        assert!(categories.contains(&"SponsorBlock"));
        assert!(!answer["settings"].as_object().expect("settings").contains_key("network/proxy_mode"));

        assert_eq!(std::fs::read(fixture("settings.ini")).expect("fixture"), before);
    }

    #[test]
    fn analyze_reads_the_binary_plist_fixture() {
        let answer: Value = serde_json::from_str(&LegacyImport::analyze(
            fixture("qsettings_native.bin.plist").display().to_string(),
        ))
        .expect("json");

        assert_eq!(answer["ok"], json!(true));
        assert_eq!(answer["source"]["kind"], json!("plist"));
        assert_eq!(answer["settings"]["player/color_scheme"], json!("light"));
        assert_eq!(answer["settings"]["video_defaults/volume_max"], json!(150));
        assert_eq!(answer["legacyKeymap"]["Play / Pause"], json!(["Ctrl+Space"]));
    }

    #[test]
    fn analyze_answers_an_error_envelope_for_a_bad_file() {
        let dir = temp_dir("bad-file");
        let path = dir.join("settings.ini");
        std::fs::write(&path, "").expect("seed");

        let answer: Value =
            serde_json::from_str(&LegacyImport::analyze(path.display().to_string())).expect("json");
        assert_eq!(answer["ok"], json!(false));
        assert!(answer["error"].as_str().expect("error").contains("empty"));

        let answer: Value =
            serde_json::from_str(&LegacyImport::analyze("/nonexistent/settings.ini".to_owned()))
                .expect("json");
        assert_eq!(answer["ok"], json!(false));

        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn discover_uses_only_the_injected_home() {
        let home = temp_dir("home");
        let preferences = home.join("Library/Preferences");
        std::fs::create_dir_all(&preferences).expect("prefs");
        std::fs::write(preferences.join("vzhd1701.GridPlayer.plist"), b"bplist00").expect("fixture");

        let answer: Value = serde_json::from_str(&LegacyImport::discover(
            home.display().to_string(),
            String::new(),
            String::new(),
            String::new(),
        ))
        .expect("json");

        let candidates = answer["candidates"].as_array().expect("candidates");
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0]["kind"], json!("plist"));
        assert!(candidates[0]["path"]
            .as_str()
            .expect("path")
            .starts_with(&home.display().to_string()));

        std::fs::remove_dir_all(&home).expect("cleanup");
    }

    #[test]
    fn apply_import_marks_offered_and_keeps_the_backup() {
        let dir = temp_dir("apply");
        std::fs::write(dir.join("settings.json"), "{\"playlist/grid_rows\": 5}\n").expect("seed");

        let answer: Value = serde_json::from_str(&LegacyImport::apply_import(
            dir.display().to_string(),
            json!({"playlist/grid_rows": 2}).to_string(),
            json!({"playback.playPause": ["mod+space"]}).to_string(),
            "/tmp/legacy/settings.ini".to_owned(),
        ))
        .expect("json");

        assert_eq!(answer["ok"], json!(true));
        assert_eq!(answer["settingsImported"], json!(2));
        assert_eq!(
            std::fs::read_to_string(dir.join("settings.json.pre-import-backup")).expect("backup"),
            "{\"playlist/grid_rows\": 5}\n"
        );
        assert_eq!(
            serde_json::from_str::<Value>(&LegacyImport::offered_state(dir.display().to_string()))
                .expect("json")["offered"],
            json!(true)
        );

        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn apply_import_reports_an_applied_flag_failure_as_applied() {
        // The last step (the offered flag) is the only one that can fail after
        // the settings write; the envelope must say the settings were imported.
        let dir = temp_dir("apply-flag-failure");
        std::fs::write(dir.join("settings.json"), "{\"playlist/grid_rows\": 5}\n").expect("seed");
        std::fs::create_dir_all(dir.join("legacy-import.json").join("busy"))
            .expect("a directory where the flag file must go");

        let answer: Value = serde_json::from_str(&LegacyImport::apply_import(
            dir.display().to_string(),
            json!({"playlist/grid_rows": 2}).to_string(),
            String::new(),
            "/tmp/legacy/settings.ini".to_owned(),
        ))
        .expect("json");

        assert_eq!(answer["ok"], json!(false));
        assert_eq!(answer["applied"], json!(true));
        assert!(
            answer["error"].as_str().expect("error").contains("were imported"),
            "{}",
            answer["error"]
        );
        assert_eq!(
            answer["backupPath"],
            json!(dir.join("settings.json.pre-import-backup").display().to_string())
        );

        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn a_rejected_patch_answers_an_envelope_that_says_nothing_was_applied() {
        let dir = temp_dir("apply-rejected");

        let answer: Value = serde_json::from_str(&LegacyImport::apply_import(
            dir.display().to_string(),
            json!({"player/mpv_output": "gpu"}).to_string(),
            String::new(),
            String::new(),
        ))
        .expect("json");

        assert_eq!(answer["ok"], json!(false));
        assert_eq!(answer["applied"], json!(false));
        assert!(!dir.join("settings.json").exists());

        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn migrate_ini_text_matches_the_migration_layer() {
        let answer: Value = serde_json::from_str(&LegacyImport::migrate_ini_text(
            "[playlist]\ndisable_click_pause=true\ndisable_overlay=true\n".to_owned(),
        ))
        .expect("json");

        assert_eq!(answer["entries"]["playlist/disable_mouse_click_events"], json!("true"));
        assert_eq!(answer["entries"]["playlist/overlay_show"], json!("never"));
        assert_eq!(answer["entries"]["playlist/show_overlay_border"], json!(false));
    }
}
