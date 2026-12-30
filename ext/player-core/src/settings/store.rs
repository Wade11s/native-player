//! `SettingsStore`: the one writer of `settings.json`.
//!
//! # Durability
//!
//! A write goes to `settings.json.tmp` in the same directory, is `fsync`ed and
//! is then **renamed over** `settings.json` in one step, so a crash mid-write
//! can never leave a half-written settings file where a whole one was (the
//! same rule the playlist writer follows, SPEC §6.1).
//!
//! # Recovery
//!
//! - File missing: factory defaults, no warning (a first launch is not an
//!   error).
//! - File unreadable, not JSON, or not a JSON **object**: the bad file is moved
//!   aside to `settings.json.corrupt-<epoch_ms>` (a `-1`, `-2`… suffix when that
//!   name is taken, so no backup is ever overwritten), the app starts on the
//!   defaults and the snapshot carries `warning` + `recoveredFromCorrupt`, which
//!   the shell shows as a non-blocking notice. Never a panic, never a launch
//!   that refuses to start.
//! - One stored value that is out of range or of the wrong type: that key alone
//!   is ignored (with a warning), every other setting loads.
//!
//! # Write failure (the rollback rule)
//!
//! A failed write leaves **both** the disk and the in-memory snapshot as they
//! were: the new value is validated and serialized first, the atomic write runs
//! second, and only a successful write commits it to `self.settings`. So a
//! read-only data directory can never produce a UI that shows a value the file
//! does not hold. The caller gets `{"ok": false, "error": …}` and shows an error
//! Toast; there is no optimistic update to undo.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use super::recent::{RecentEntry, RecentList};
use super::schema::{AppSettings, RECENT_LIMIT, RejectedSetting, language_tag};

/// The settings file's name inside the data directory.
pub const SETTINGS_FILE: &str = "settings.json";

/// What `open` found.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadReport {
    /// A non-blocking notice for the user (a recovered corrupt file, an ignored
    /// bad value), `None` when everything loaded cleanly.
    pub warning: Option<String>,
    /// The bad file was moved aside and the defaults load.
    pub recovered_from_corrupt: bool,
    /// Where the bad file went, when it was moved aside.
    pub corrupt_backup: Option<PathBuf>,
}

impl LoadReport {
    /// A clean load.
    fn clean() -> Self {
        Self {
            warning: None,
            recovered_from_corrupt: false,
            corrupt_backup: None,
        }
    }
}

/// The settings store for one data directory.
#[derive(Debug, Clone)]
pub struct Store {
    directory: PathBuf,
    settings: AppSettings,
    report: LoadReport,
}

impl Store {
    /// Open the store in `directory`, creating it, and load `settings.json`.
    ///
    /// Never fails: a directory that cannot be created or a file that cannot be
    /// read is a warning and a defaults snapshot. Only an explicit write can
    /// then fail, answering the error instead of panicking.
    pub fn open(directory: impl Into<PathBuf>) -> Self {
        let directory = directory.into();
        let mut report = LoadReport::clean();

        if let Err(error) = std::fs::create_dir_all(&directory) {
            report.warning = Some(format!(
                "could not create the settings directory {}: {error}",
                directory.display()
            ));
            return Self {
                directory,
                settings: AppSettings::new(),
                report,
            };
        }

        let path = directory.join(SETTINGS_FILE);

        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Self {
                    directory,
                    settings: AppSettings::new(),
                    report,
                };
            }
            Err(error) => {
                report.warning = Some(format!(
                    "could not read {}: {error}; starting with the defaults",
                    path.display()
                ));
                return Self {
                    directory,
                    settings: AppSettings::new(),
                    report,
                };
            }
        };

        let value: Value = match serde_json::from_str(&text) {
            Ok(value) => value,
            Err(error) => {
                return Self::recover(directory, report, format!("settings.json is not JSON ({error})"));
            }
        };

        let (settings, rejected) = match AppSettings::from_stored(&value) {
            Ok(read) => read,
            Err(reason) => return Self::recover(directory, report, reason),
        };

        if !rejected.is_empty() {
            report.warning = Some(describe_rejected(&rejected));
        }

        Self {
            directory,
            settings,
            report,
        }
    }

    /// Move the unusable file aside and start on the defaults.
    fn recover(directory: PathBuf, mut report: LoadReport, reason: String) -> Self {
        let path = directory.join(SETTINGS_FILE);
        let backup = free_backup_path(&directory);

        let moved = match std::fs::rename(&path, &backup) {
            Ok(()) => Ok(()),
            Err(_) => std::fs::copy(&path, &backup).map(|_| ()),
        };

        report.recovered_from_corrupt = true;

        match moved {
            Ok(()) => {
                report.corrupt_backup = Some(backup.clone());
                report.warning = Some(format!(
                    "{reason}; the old file was kept as {} and the defaults are in use",
                    backup.display()
                ));
            }
            Err(error) => {
                report.warning = Some(format!(
                    "{reason}; the old file could not be set aside ({error}) and the defaults are in use"
                ));
            }
        }

        Self {
            directory,
            settings: AppSettings::new(),
            report,
        }
    }

    /// The data directory this store writes to.
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// The settings file's path.
    pub fn path(&self) -> PathBuf {
        self.directory.join(SETTINGS_FILE)
    }

    /// What `open` found.
    pub fn report(&self) -> &LoadReport {
        &self.report
    }

    /// The settings in effect.
    pub fn settings(&self) -> &AppSettings {
        &self.settings
    }

    /// The value in effect for `key`.
    pub fn get(&self, key: &str) -> Value {
        self.settings.get(key)
    }

    /// Set one key: validate, write atomically, then commit in memory.
    ///
    /// A rejected value changes nothing (the error says why); a failed write
    /// changes nothing either (the old file and the old snapshot stay).
    pub fn set(&mut self, key: &str, value: Value) -> Result<(), String> {
        let mut next = self.settings.clone();
        next.set(key, value)?;
        self.write_settings(&next)?;
        self.settings = next;
        Ok(())
    }

    /// Set several keys at once with one atomic write (`{key: value}`).
    pub fn set_many(&mut self, patch: &Value) -> Result<(), String> {
        let Value::Object(patch) = patch else {
            return Err("a settings patch must be a JSON object".to_owned());
        };

        let mut next = self.settings.clone();
        for (key, value) in patch {
            next.set(key, value.clone())?;
        }

        self.write_settings(&next)?;
        self.settings = next;
        Ok(())
    }

    /// Drop a key, so its default applies again.
    pub fn reset(&mut self, key: &str) -> Result<(), String> {
        let mut next = self.settings.clone();
        next.reset(key);
        self.write_settings(&next)?;
        self.settings = next;
        Ok(())
    }

    /// A recent list, read from the settings.
    pub fn recent(&self, kind: super::recent::RecentKind) -> RecentList {
        RecentList::from_value(&self.get(kind.setting_key())).unwrap_or_default()
    }

    /// Put a path at the front of a recent list and persist it.
    ///
    /// `items` is a batch in the order the user opened them (upstream
    /// `RecentList.add` keeps that order at the front); one open is one item.
    pub fn add_recent(
        &mut self,
        kind: super::recent::RecentKind,
        items: Vec<RecentEntry>,
    ) -> Result<RecentList, String> {
        let mut list = self.recent(kind);
        list.truncate(RECENT_LIMIT);
        list.add(items);
        self.set(kind.setting_key(), list.to_value())?;
        Ok(list)
    }

    /// Drop one path from a recent list, answering the new list.
    pub fn remove_recent(
        &mut self,
        kind: super::recent::RecentKind,
        path: &str,
    ) -> Result<RecentList, String> {
        let mut list = self.recent(kind);
        list.remove(path);
        self.set(kind.setting_key(), list.to_value())?;
        Ok(list)
    }

    /// The canonical data directory for this launch.
    ///
    /// Precedence (issue #15): the explicit `--user-data-dir` value, else the
    /// `NATIVEPLAYER_DATA_DIR` test hook, else the host's own app data directory
    /// the shell passes in. An empty string counts as unset.
    pub fn resolve_data_dir(
        explicit: Option<&str>,
        env_dir: Option<&str>,
        host_dir: Option<&str>,
    ) -> Option<PathBuf> {
        [explicit, env_dir, host_dir]
            .into_iter()
            .flatten()
            .map(str::trim)
            .find(|value| !value.is_empty())
            .map(PathBuf::from)
    }

    /// The value `player/language` becomes for `nsh/i18n` (`en_US` → `en-US`).
    pub fn language_tag(&self) -> Option<String> {
        language_tag(&self.get("player/language").as_str().unwrap_or_default().to_owned())
    }

    /// Write `settings` to disk atomically; nothing is committed here.
    fn write_settings(&self, settings: &AppSettings) -> Result<(), String> {
        let path = self.path();
        let text = format!(
            "{}\n",
            serde_json::to_string_pretty(&settings.to_stored_value())
                .map_err(|error| format!("could not serialize the settings: {error}"))?
        );

        std::fs::create_dir_all(&self.directory).map_err(|error| {
            format!(
                "could not create the settings directory {}: {error}",
                self.directory.display()
            )
        })?;

        write_text_atomically(&path, &text)
            .map_err(|error| format!("could not save {}: {error}", path.display()))
    }
}

/// The first free `settings.json.corrupt-<epoch_ms>[-n]` path.
fn free_backup_path(directory: &Path) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or_default();

    let mut candidate = directory.join(format!("{SETTINGS_FILE}.corrupt-{stamp}"));
    let mut suffix = 1;

    while candidate.exists() {
        candidate = directory.join(format!("{SETTINGS_FILE}.corrupt-{stamp}-{suffix}"));
        suffix += 1;
    }

    candidate
}

/// The one-line warning for stored values that were refused.
fn describe_rejected(rejected: &[RejectedSetting]) -> String {
    let described: Vec<String> = rejected
        .iter()
        .map(|setting| format!("{} ({})", setting.key, setting.reason))
        .collect();

    format!(
        "{} invalid setting {} ignored: {}",
        rejected.len(),
        if rejected.len() == 1 { "was" } else { "values were" },
        described.join("; ")
    )
}

/// Write `contents` to `path` through a temporary file in the same directory,
/// `fsync` it, then rename it over the destination.
///
/// A rename within one directory is atomic: either the old file is still there
/// or the whole new one is. A failed write removes its temporary file.
pub fn write_text_atomically(path: &Path, contents: &str) -> std::io::Result<()> {
    let directory = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| SETTINGS_FILE.to_owned());
    static TEMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = TEMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let temporary = directory.join(format!(".{file_name}.tmp-{}-{seq}", std::process::id()));

    let write = || -> std::io::Result<()> {
        let mut file = std::fs::File::create(&temporary)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&temporary, path)
    };

    match write() {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = std::fs::remove_file(&temporary);
            Err(error)
        }
    }
}

/// The snapshot JSON the shell reads (`SettingsStore.snapshot`).
pub fn snapshot_json(store: &Store) -> Value {
    json!({
        "ok": true,
        "dataDir": store.directory().to_string_lossy(),
        "path": store.path().to_string_lossy(),
        "settings": store.settings().resolved(),
        "warning": store.report().warning,
        "recoveredFromCorrupt": store.report().recovered_from_corrupt,
        "corruptBackup": store.report().corrupt_backup.as_ref().map(|path| path.to_string_lossy().into_owned()),
    })
}

/// The envelope a mutation answers: `{ok, snapshot, error}`.
pub fn mutation_json(result: Result<(), String>, store: &Store) -> Value {
    match result {
        Ok(()) => json!({
            "ok": true,
            "snapshot": snapshot_json(store),
            "error": Value::Null,
        }),
        Err(error) => json!({
            "ok": false,
            "snapshot": snapshot_json(store),
            "error": error,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::recent::RecentKind;

    fn temp_dir(tag: &str) -> PathBuf {
        let unique = format!(
            "np-i15-test-{}-{tag}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default(),
        );
        let path = std::env::temp_dir().join(unique);
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("temp dir");
        path
    }

    fn leftovers(directory: &Path) -> Vec<String> {
        std::fs::read_dir(directory)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".tmp-"))
            .collect()
    }

    #[test]
    fn a_change_round_trips_through_the_store_and_the_file() {
        let directory = temp_dir("round-trip");

        let mut store = Store::open(&directory);
        assert_eq!(store.get("video_defaults/rate"), json!(1.0));
        assert!(store.report().warning.is_none());

        store
            .set("video_defaults/rate", json!(1.5))
            .expect("rate is in range");
        store
            .set("playlist/unsaved_changes", json!("auto_save_ask"))
            .expect("a known mode");

        let text = std::fs::read_to_string(directory.join(SETTINGS_FILE)).unwrap();
        let stored: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(stored["video_defaults/rate"], json!(1.5));
        assert_eq!(stored["playlist/unsaved_changes"], json!("auto_save_ask"));
        assert!(
            stored.get("playlist/save_position").is_none(),
            "unchanged keys are not stored"
        );

        let reopened = Store::open(&directory);
        assert_eq!(reopened.get("video_defaults/rate"), json!(1.5));
        assert_eq!(
            reopened.get("playlist/unsaved_changes"),
            json!("auto_save_ask")
        );
        assert!(leftovers(&directory).is_empty(), "no temporary file is left");

        std::fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn a_corrupt_file_is_set_aside_and_the_next_save_writes_a_valid_one() {
        let directory = temp_dir("corrupt");
        std::fs::write(directory.join(SETTINGS_FILE), "{ not json at all").unwrap();

        let mut store = Store::open(&directory);

        assert!(store.report().recovered_from_corrupt);
        assert_eq!(store.get("video_defaults/rate"), json!(1.0));
        let warning = store.report().warning.clone().expect("a warning");
        assert!(warning.contains("not JSON"), "{warning}");

        let backup = store.report().corrupt_backup.clone().expect("a backup path");
        assert!(backup.exists(), "the bad file is kept");
        assert!(
            backup
                .file_name()
                .unwrap()
                .to_string_lossy()
                .contains(".corrupt-"),
            "the backup is named .corrupt-*: {}",
            backup.display(),
        );
        assert!(
            !directory.join(SETTINGS_FILE).exists(),
            "the unusable file is no longer the settings file"
        );
        assert_eq!(
            std::fs::read_to_string(&backup).unwrap(),
            "{ not json at all",
            "the backup holds the original bytes",
        );

        store
            .set("video_defaults/rate", json!(1.25))
            .expect("a valid write after recovery");

        let stored: Value = serde_json::from_str(
            &std::fs::read_to_string(directory.join(SETTINGS_FILE)).unwrap(),
        )
        .unwrap();
        assert_eq!(stored["video_defaults/rate"], json!(1.25));
        assert_eq!(
            Store::open(&directory).get("video_defaults/rate"),
            json!(1.25),
        );

        std::fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn a_second_corrupt_file_never_overwrites_the_first_backup() {
        let directory = temp_dir("two-corrupts");

        for text in ["{ first", "[1, 2]"] {
            std::fs::write(directory.join(SETTINGS_FILE), text).unwrap();
            let store = Store::open(&directory);
            assert!(store.report().recovered_from_corrupt);
        }

        let backups: Vec<String> = std::fs::read_dir(&directory)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".corrupt-"))
            .collect();
        assert_eq!(backups.len(), 2, "two bad files, two backups: {backups:?}");

        std::fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn a_wrong_top_level_type_is_corrupt_not_a_crash() {
        let directory = temp_dir("array");
        std::fs::write(directory.join(SETTINGS_FILE), "[]").unwrap();

        let store = Store::open(&directory);
        assert!(store.report().recovered_from_corrupt);
        assert!(store.report().corrupt_backup.is_some());
        assert_eq!(store.get("video_defaults/rate"), json!(1.0));

        std::fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn one_bad_value_warns_and_the_rest_of_the_file_loads() {
        let directory = temp_dir("bad-value");
        std::fs::write(
            directory.join(SETTINGS_FILE),
            r#"{"video_defaults/rate": 1.5, "video_defaults/volume": 9.0}"#,
        )
        .unwrap();

        let store = Store::open(&directory);

        assert!(!store.report().recovered_from_corrupt);
        assert_eq!(store.get("video_defaults/rate"), json!(1.5));
        assert_eq!(store.get("video_defaults/volume"), json!(1.0));
        let warning = store.report().warning.clone().expect("a warning");
        assert!(warning.contains("video_defaults/volume"), "{warning}");

        std::fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn a_rejected_value_changes_neither_memory_nor_disk() {
        let directory = temp_dir("reject");
        let mut store = Store::open(&directory);
        store.set("video_defaults/rate", json!(1.5)).unwrap();
        let before = std::fs::read_to_string(directory.join(SETTINGS_FILE)).unwrap();

        let error = store.set("video_defaults/rate", json!(50.0)).unwrap_err();
        assert!(error.contains("between 0.2 and 12"), "{error}");

        assert_eq!(store.get("video_defaults/rate"), json!(1.5));
        assert_eq!(
            std::fs::read_to_string(directory.join(SETTINGS_FILE)).unwrap(),
            before,
            "the disk still holds the last good value",
        );

        std::fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn a_failed_write_rolls_back_memory_and_leaves_the_last_good_file() {
        let directory = temp_dir("write-failure");
        let mut store = Store::open(&directory);
        store.set("video_defaults/rate", json!(1.5)).unwrap();

        // The settings path is a directory now: every write must fail without
        // touching the last good file's content elsewhere.
        let path = store.path();
        let good = std::fs::read_to_string(&path).unwrap();

        // Simulate the failure by making the data directory read-only so any
        // uniquely-named temporary file fails to create.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let orig_mode = std::fs::metadata(&directory).unwrap().permissions().mode();
            let mut ro = std::fs::metadata(&directory).unwrap().permissions();
            ro.set_mode(0o555);
            std::fs::set_permissions(&directory, ro).unwrap();

            let error = store.set("video_defaults/rate", json!(2.0)).unwrap_err();
            assert!(error.contains("could not save"), "{error}");
            assert_eq!(
                store.get("video_defaults/rate"),
                json!(1.5),
                "the in-memory snapshot is the last known good one",
            );
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                good,
                "the file on disk is untouched",
            );

            let mut rw = std::fs::metadata(&directory).unwrap().permissions();
            rw.set_mode(orig_mode);
            std::fs::set_permissions(&directory, rw).unwrap();
        }

        // And the store works again once the obstacle is gone.
        store.set("video_defaults/rate", json!(2.0)).unwrap();
        assert_eq!(
            Store::open(&directory).get("video_defaults/rate"),
            json!(2.0),
        );

        std::fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn a_batch_write_is_one_atomic_step_and_rejects_as_a_whole() {
        let directory = temp_dir("batch");
        let mut store = Store::open(&directory);

        store
            .set_many(&json!({
                "video_defaults/rate": 1.5,
                "playlist/save_position": true,
            }))
            .unwrap();
        assert_eq!(store.get("video_defaults/rate"), json!(1.5));
        assert_eq!(store.get("playlist/save_position"), json!(true));

        let error = store
            .set_many(&json!({
                "video_defaults/volume": 0.5,
                "video_defaults/rate": 40.0,
            }))
            .unwrap_err();
        assert!(error.contains("rate"), "{error}");
        assert_eq!(
            store.get("video_defaults/volume"),
            json!(1.0),
            "the good key of the refused batch is not applied either",
        );

        std::fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn recent_lists_persist_in_order_and_deduplicate() {
        let directory = temp_dir("recent");
        let mut store = Store::open(&directory);

        store
            .add_recent(
                RecentKind::Playlists,
                vec![
                    RecentEntry::new("/lists/a.gpls", 100),
                    RecentEntry::new("/lists/b.gpls", 101),
                ],
            )
            .unwrap();
        store
            .add_recent(RecentKind::Videos, vec![RecentEntry::new("/media/a.mp4", 102)])
            .unwrap();

        let reopened = Store::open(&directory);
        assert_eq!(
            reopened.recent(RecentKind::Playlists).paths(),
            ["/lists/a.gpls", "/lists/b.gpls"],
        );
        assert_eq!(
            reopened.recent(RecentKind::Videos).paths(),
            ["/media/a.mp4"],
        );

        let mut store = reopened;
        let list = store
            .add_recent(RecentKind::Playlists, vec![RecentEntry::new("/lists/b.gpls", 103)])
            .unwrap();
        assert_eq!(list.paths(), ["/lists/b.gpls", "/lists/a.gpls"]);

        let list = store
            .remove_recent(RecentKind::Playlists, "/lists/b.gpls")
            .unwrap();
        assert_eq!(list.paths(), ["/lists/a.gpls"]);

        std::fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn the_data_directory_precedence_is_explicit_then_env_then_host() {
        assert_eq!(
            Store::resolve_data_dir(Some("/explicit"), Some("/env"), Some("/host")),
            Some(PathBuf::from("/explicit")),
        );
        assert_eq!(
            Store::resolve_data_dir(None, Some("/env"), Some("/host")),
            Some(PathBuf::from("/env")),
        );
        assert_eq!(
            Store::resolve_data_dir(None, Some("  "), Some("/host")),
            Some(PathBuf::from("/host")),
        );
        assert_eq!(Store::resolve_data_dir(None, None, None), None);
    }

    #[test]
    fn the_snapshot_reports_the_resolved_settings_and_the_warning() {
        let directory = temp_dir("snapshot");
        let mut store = Store::open(&directory);
        store.set("player/language", json!("zh_CN")).unwrap();

        let snapshot = snapshot_json(&store);
        assert_eq!(snapshot["ok"], json!(true));
        assert_eq!(snapshot["settings"]["player/language"], json!("zh_CN"));
        assert_eq!(snapshot["settings"]["video_defaults/rate"], json!(1.0));
        assert_eq!(snapshot["warning"], Value::Null);
        assert_eq!(snapshot["recoveredFromCorrupt"], json!(false));
        assert_eq!(store.language_tag().as_deref(), Some("zh-CN"));

        std::fs::remove_dir_all(&directory).ok();
    }
}
