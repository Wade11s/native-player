//! Applying an import: one backup, one atomic settings write, and the
//! "already offered" flag.
//!
//! # The apply order (issue #24's atomicity acceptance criterion)
//!
//! 1. The whole patch is validated against the schema again — a plan built by
//!    [`super::map`] already is, but the bridge accepts JSON from TypeScript, so
//!    nothing reaches the file on trust.
//! 2. If `settings.json` exists, its current text is written to
//!    `<dataDir>/settings.json.pre-import-backup` **atomically**, before
//!    anything else. A failed backup stops the import with the settings intact.
//! 3. One `set_many` call writes the merged patch through the settings store's
//!    own atomic writer (`settings.json.tmp` → `fsync` → rename). Every failure
//!    before that rename leaves the old file whole and the in-memory snapshot
//!    unchanged, so a bad import can never corrupt settings or bookmarks.
//! 4. Only then is the offered flag recorded. If that last write fails, the
//!    error says the settings **were** imported and that the record could not be
//!    saved ([`ApplyError::applied`]); nothing claims the settings are unchanged
//!    (review L1).
//!
//! # The offered flag
//!
//! `legacy_import_offered` is **not** a schema key (a test asserts
//! `schema::is_known` is false), so it must never be written into
//! `settings.json`. It lives in `<dataDir>/legacy-import.json`:
//!
//! ```json
//! {"legacy_import_offered": true, "decision": "start_fresh", "source": null}
//! ```
//!
//! Any decision — imported, start fresh, or a dismissed prompt — sets it, which
//! is what makes "Start Fresh" a one-time answer (issue #24 acceptance
//! criteria). A missing or malformed file counts as "not offered": the prompt
//! may show again, which is the safer failure.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::map::SourceInfo;
use crate::settings::schema;
use crate::settings::store::{SETTINGS_FILE, Store, write_text_atomically};

/// The backup the manual import writes before replacing the settings.
pub const BACKUP_FILE: &str = "settings.json.pre-import-backup";

/// The file that remembers the one-time offer.
pub const OFFERED_FILE: &str = "legacy-import.json";

/// The decisions the flag records.
pub const DECISIONS: &[&str] = &["imported", "start_fresh", "dismissed"];

/// What the offered flag says for one data directory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OfferedState {
    /// Whether the first-launch offer was answered.
    pub offered: bool,
    /// `imported`, `start_fresh`, `dismissed`, or `None`.
    pub decision: Option<String>,
    /// The legacy file the import came from, when it was an import.
    pub source: Option<String>,
}

impl OfferedState {
    /// The JSON envelope the bridge answers.
    pub fn to_json(&self) -> Value {
        json!({
            "ok": true,
            "offered": self.offered,
            "decision": self.decision,
            "source": self.source,
        })
    }
}

/// Whether `settings.json` already exists in `data_dir` (the first-launch test).
pub fn settings_exists(data_dir: &Path) -> bool {
    data_dir.join(SETTINGS_FILE).is_file()
}

/// Read `<dataDir>/legacy-import.json`; a missing or unreadable file is "not
/// offered".
pub fn offered_state(data_dir: &Path) -> OfferedState {
    let Ok(text) = std::fs::read_to_string(data_dir.join(OFFERED_FILE)) else {
        return OfferedState::default();
    };

    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return OfferedState::default();
    };

    OfferedState {
        offered: value
            .get("legacy_import_offered")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        decision: value
            .get("decision")
            .and_then(Value::as_str)
            .map(str::to_owned),
        source: value
            .get("source")
            .and_then(Value::as_str)
            .map(str::to_owned),
    }
}

/// Persist a decision in `<dataDir>/legacy-import.json`, atomically.
///
/// `decision` must be one of [`DECISIONS`]; anything else is refused, so a
/// typo from the shell cannot write a meaningless flag.
pub fn mark_offered(
    data_dir: &Path,
    decision: &str,
    source: Option<&str>,
) -> Result<OfferedState, String> {
    if !DECISIONS.contains(&decision) {
        return Err(format!(
            "unknown legacy import decision `{decision}` (expected one of {})",
            DECISIONS.join(", ")
        ));
    }

    std::fs::create_dir_all(data_dir)
        .map_err(|error| format!("could not create {}: {error}", data_dir.display()))?;

    let state = OfferedState {
        offered: true,
        decision: Some(decision.to_owned()),
        source: source.map(str::to_owned),
    };

    let text = format!(
        "{}\n",
        serde_json::to_string_pretty(&json!({
            "legacy_import_offered": true,
            "decision": decision,
            "source": state.source,
        }))
        .map_err(|error| format!("could not serialize the offered flag: {error}"))?
    );

    write_text_atomically(&data_dir.join(OFFERED_FILE), &text)
        .map_err(|error| format!("could not save {}: {error}", data_dir.join(OFFERED_FILE).display()))?;

    Ok(state)
}

/// What an applied import did.
#[derive(Debug, Clone, PartialEq)]
pub struct ApplyReport {
    /// Where the current settings were backed up (absent when there was no
    /// `settings.json` yet).
    pub backup: Option<PathBuf>,
    /// How many settings the one atomic write carried (the keymap included).
    pub settings_imported: usize,
    /// The snapshot after the write.
    pub snapshot: Value,
}

/// Why an import did not finish, and whether it was already written.
///
/// The distinction matters to the dialog: an error **before** the settings
/// write leaves everything as it was, while an error **after** it (only the
/// one-time flag write can fail there) means the settings were replaced and the
/// backup exists. Saying "nothing was changed" in that second case would be a
/// lie (review L1).
#[derive(Debug, Clone, PartialEq)]
pub struct ApplyError {
    /// What went wrong, in English, for the error step of the dialog.
    pub message: String,
    /// `true` when the settings were written and only the offered-flag write
    /// failed. The backup (if any) is in [`ApplyError::backup`].
    pub applied: bool,
    /// The backup written before the successful settings write, when there was
    /// one.
    pub backup: Option<PathBuf>,
}

impl ApplyError {
    /// A failure that happened before anything was written.
    fn nothing_changed(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            applied: false,
            backup: None,
        }
    }
}

impl From<String> for ApplyError {
    fn from(message: String) -> Self {
        Self::nothing_changed(message)
    }
}

/// Apply a validated patch (+ keymap overrides) to `data_dir`.
///
/// The patch must contain only known keys with valid values; the keymap, when
/// given, is validated as `player/keymap`. Any validation failure answers an
/// error **before** the backup and the write, so nothing changes. A failure of
/// the last step (recording the one-time flag) answers an error whose
/// [`ApplyError::applied`] is `true`, because the settings write already
/// succeeded.
pub fn apply_import(
    data_dir: &Path,
    patch: &Value,
    keymap: Option<&Value>,
    source: Option<&SourceInfo>,
) -> Result<ApplyReport, ApplyError> {
    let Value::Object(patch) = patch else {
        return Err(ApplyError::nothing_changed(
            "a settings patch must be a JSON object",
        ));
    };

    let mut merged: serde_json::Map<String, Value> = patch.clone();

    if let Some(keymap) = keymap {
        if !keymap.is_null() {
            schema::validate("player/keymap", keymap)?;
            merged.insert("player/keymap".to_owned(), keymap.clone());
        }
    }

    for (key, value) in &merged {
        if !schema::is_known(key) {
            return Err(ApplyError::nothing_changed(format!(
                "unknown setting: {key}"
            )));
        }
        schema::validate(key, value)?;
    }

    std::fs::create_dir_all(data_dir)
        .map_err(|error| format!("could not create {}: {error}", data_dir.display()))?;

    // The backup comes first and is atomic: a failed one aborts the import.
    let settings_path = data_dir.join(SETTINGS_FILE);
    let backup = if settings_path.is_file() {
        let current = std::fs::read_to_string(&settings_path)
            .map_err(|error| format!("could not read {}: {error}", settings_path.display()))?;
        let backup_path = data_dir.join(BACKUP_FILE);
        write_text_atomically(&backup_path, &current)
            .map_err(|error| format!("could not write {}: {error}", backup_path.display()))?;
        // Prove the backup holds what the settings held before the write.
        let written = std::fs::read_to_string(&backup_path)
            .map_err(|error| format!("could not verify {}: {error}", backup_path.display()))?;
        if written != current {
            return Err(ApplyError::nothing_changed(format!(
                "{} does not match settings.json after the backup",
                backup_path.display()
            )));
        }
        Some(backup_path)
    } else {
        None
    };

    let mut store = Store::open(data_dir);
    store.set_many(&Value::Object(merged.clone()))?;

    // The settings are written from here on: an error below is reported as
    // "imported, but …", never as "nothing was changed" (review L1).
    if let Err(error) = mark_offered(
        data_dir,
        "imported",
        source.map(|source| source.path.as_str()),
    ) {
        return Err(ApplyError {
            message: format!(
                "the settings were imported, but the one-time import record could not be saved: {error}"
            ),
            applied: true,
            backup: backup.clone(),
        });
    }

    Ok(ApplyReport {
        backup,
        settings_imported: merged.len(),
        snapshot: crate::settings::store::snapshot_json(&store),
    })
}

/// The JSON envelope an applied import answers.
pub fn apply_report_json(report: &ApplyReport) -> Value {
    json!({
        "ok": true,
        "backupPath": report.backup.as_ref().map(|path| path.display().to_string()),
        "settingsImported": report.settings_imported,
        "snapshot": report.snapshot,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let unique = format!(
            "np-i24-apply-{}-{tag}-{}",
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

    fn source() -> SourceInfo {
        SourceInfo {
            path: "/tmp/legacy/settings.ini".to_owned(),
            kind: "ini",
            origin: "test",
        }
    }

    #[test]
    fn the_offered_flag_is_not_a_schema_key() {
        assert!(!schema::is_known("legacy_import_offered"));
    }

    #[test]
    fn apply_backs_up_the_current_settings_before_writing() {
        let dir = temp_dir("backup");
        std::fs::write(dir.join(SETTINGS_FILE), "{\"playlist/grid_rows\": 6}\n").expect("seed");

        let report = apply_import(
            &dir,
            &json!({"playlist/grid_rows": 2}),
            Some(&json!({"playback.playPause": ["mod+space"]})),
            Some(&source()),
        )
        .expect("applied");

        let backup = report.backup.expect("a backup");
        assert_eq!(
            std::fs::read_to_string(&backup).expect("backup"),
            "{\"playlist/grid_rows\": 6}\n"
        );
        assert_eq!(report.settings_imported, 2);

        let state = offered_state(&dir);
        assert!(state.offered);
        assert_eq!(state.decision.as_deref(), Some("imported"));
        assert_eq!(state.source.as_deref(), Some("/tmp/legacy/settings.ini"));

        let written: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join(SETTINGS_FILE)).expect("settings"))
                .expect("json");
        assert_eq!(written["playlist/grid_rows"], json!(2));
        assert_eq!(written["player/keymap"]["playback.playPause"], json!(["mod+space"]));

        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn a_first_launch_import_has_no_backup_and_creates_the_settings_file() {
        let dir = temp_dir("first-launch");
        assert!(!settings_exists(&dir));

        let report = apply_import(&dir, &json!({"playlist/grid_rows": 3}), None, Some(&source()))
            .expect("applied");

        assert!(report.backup.is_none());
        assert!(settings_exists(&dir));

        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn a_failed_offered_flag_write_reports_that_the_settings_were_applied() {
        // Only the last step can fail after the settings write: make
        // `legacy-import.json` a directory so its atomic replace cannot work.
        let dir = temp_dir("flag-fails");
        let original = "{\"playlist/grid_rows\": 6}\n";
        std::fs::write(dir.join(SETTINGS_FILE), original).expect("seed");
        std::fs::create_dir_all(dir.join(OFFERED_FILE).join("busy")).expect("blocking dir");

        let error = apply_import(
            &dir,
            &json!({"playlist/grid_rows": 2}),
            None,
            Some(&source()),
        )
        .expect_err("the flag write must fail");

        assert!(error.applied, "the settings write succeeded, so this is not 'nothing changed'");
        assert!(error.message.contains("were imported"));
        assert_eq!(
            error.backup.as_deref(),
            Some(dir.join(BACKUP_FILE).as_path())
        );
        // The changed settings and the backup of the old ones are both there.
        let written: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join(SETTINGS_FILE)).expect("settings"))
                .expect("json");
        assert_eq!(written["playlist/grid_rows"], json!(2));
        assert_eq!(
            std::fs::read_to_string(dir.join(BACKUP_FILE)).expect("backup"),
            original
        );
        assert!(!offered_state(&dir).offered);

        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn an_invalid_patch_writes_nothing_at_all() {
        let dir = temp_dir("invalid");
        let original = "{\"playlist/grid_rows\": 6}\n";
        std::fs::write(dir.join(SETTINGS_FILE), original).expect("seed");

        for patch in [
            json!({"playlist/grid_rows": 99}),
            json!({"playlist/not_a_key": 1}),
            json!({"player/keymap": {"a": "not a list"}}),
        ] {
            let error = apply_import(&dir, &patch, None, Some(&source())).expect_err("refused");
            assert!(!error.applied, "a refused patch changes nothing");
            assert!(error.backup.is_none());
        }

        assert_eq!(
            std::fs::read_to_string(dir.join(SETTINGS_FILE)).expect("settings"),
            original
        );
        assert!(!dir.join(BACKUP_FILE).exists());
        assert!(!offered_state(&dir).offered);

        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_write_leaves_the_settings_and_the_backup_intact() {
        use std::os::unix::fs::PermissionsExt;

        let dir = temp_dir("read-only");
        let original = "{\"playlist/grid_rows\": 6}\n";
        std::fs::write(dir.join(SETTINGS_FILE), original).expect("seed");

        // A read-only directory: the backup write and the settings rename both
        // fail, so neither the settings nor the backup may appear/change.
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).expect("chmod");

        let result = apply_import(
            &dir,
            &json!({"playlist/grid_rows": 2}),
            None,
            Some(&source()),
        );

        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).expect("restore");

        assert!(result.is_err());
        let error = result.expect_err("a read-only directory refuses both writes");
        assert!(!error.applied, "nothing was written, so nothing was applied");
        assert_eq!(
            std::fs::read_to_string(dir.join(SETTINGS_FILE)).expect("settings"),
            original
        );
        assert!(!offered_state(&dir).offered);

        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn marking_offered_refuses_an_unknown_decision_and_persists_a_known_one() {
        let dir = temp_dir("offered");

        assert!(mark_offered(&dir, "maybe", None).is_err());
        assert!(!offered_state(&dir).offered);

        let state = mark_offered(&dir, "start_fresh", None).expect("persisted");
        assert!(state.offered);
        // A second read from disk agrees (the prompt will not show again).
        assert_eq!(offered_state(&dir), state);

        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn a_corrupt_offered_file_counts_as_not_offered() {
        let dir = temp_dir("corrupt-offered");
        std::fs::write(dir.join(OFFERED_FILE), "not json").expect("seed");
        assert!(!offered_state(&dir).offered);
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }
}
