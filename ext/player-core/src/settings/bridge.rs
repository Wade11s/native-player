//! The two nshm modules TSX imports from `player-core` for settings (issue
//! #15).
//!
//! - **`SettingsStore`** — a handle per data directory, so tests can open their
//!   own temporary store and never touch the user's real one: `create(dataDir)`
//!   → `"settings-1"`, then `snapshot(handle)`, `set(handle, key, valueJson)`,
//!   `setMany`, `reset`, `recent`, `addRecent`, `removeRecent`,
//!   `keymapOverrides`, `languageTag`, `destroy`. Answers are JSON envelopes
//!   (`{"ok": true, …}` / `{"ok": false, "error": …}`), never thrown
//!   exceptions, so the shell can show an error Toast and keep going.
//! - **`PlaylistSettings`** — the document side, stateless: `open(path,
//!   globalsJson)` answers the settings/videos/report a `.gpls` holds,
//!   `save(path, sessionJson, globalsJson)` writes it with relative paths
//!   recomputed against the target folder, and the three-tier helpers
//!   (`effectiveGet`, `kept`, `playlistKwargs`, `isKeepingAll`,
//!   `gridStateForDump`) are pure.
//!
//! State lives in module scope behind a mutex, exactly like `GridEngine`, so a
//! TSX hot reload keeps it and nothing here touches a signal or a foreign
//! thread. Every handle is destroyed by its owner (`destroy`), and `count()` is
//! there for the leak test.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use nsh_core::prelude::*;
use serde_json::{Value, json};

use super::document;
use super::playlist_settings::{self, PlaylistSettingsSession};
use super::recent::{RecentEntry, RecentKind};
use super::schema::AppSettings;
use super::store::{self, Store};

/// The stores by handle.
struct Stores {
    next: u64,
    by_handle: BTreeMap<String, Store>,
}

fn stores() -> &'static Mutex<Stores> {
    static STORES: OnceLock<Mutex<Stores>> = OnceLock::new();
    STORES.get_or_init(|| {
        Mutex::new(Stores {
            next: 1,
            by_handle: BTreeMap::new(),
        })
    })
}

/// A failure envelope: never an exception across the bridge.
fn failure(error: impl Into<String>) -> String {
    json!({ "ok": false, "error": error.into() }).to_string()
}

/// Run `with` on a handle's store, or answer "no such handle".
fn with_store<T>(handle: &str, with: impl FnOnce(&mut Store) -> T) -> Result<T, String> {
    let mut stores = stores()
        .lock()
        .map_err(|_| "the settings store lock is poisoned".to_owned())?;
    let store = stores
        .by_handle
        .get_mut(handle)
        .ok_or_else(|| format!("no settings store for handle {handle}"))?;
    Ok(with(store))
}

/// Parse a JSON argument, refusing rather than panicking.
fn parse_json(text: &str, what: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|error| format!("{what} is not JSON: {error}"))
}

/// A map of setting key → value from JSON (an empty map for `null`).
fn json_object(value: &Value, what: &str) -> Result<BTreeMap<String, Value>, String> {
    if value.is_null() {
        return Ok(BTreeMap::new());
    }

    let Value::Object(map) = value else {
        return Err(format!("{what} must be an object"));
    };

    Ok(map
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect())
}

/// The settings store's TSX-facing module.
#[module]
pub struct SettingsStore;

#[module]
impl SettingsStore {
    /// Open the store in `data_dir` (created if missing) and return its handle.
    /// The store loads `settings.json`, moving a corrupt one aside with a
    /// warning; it never fails, so the app always starts.
    pub fn create(data_dir: String) -> String {
        let store = Store::open(data_dir);

        let mut stores = match stores().lock() {
            Ok(stores) => stores,
            Err(_) => return failure("the settings store lock is poisoned"),
        };

        let handle = format!("settings-{}", stores.next);
        stores.next += 1;
        stores.by_handle.insert(handle.clone(), store);

        handle
    }

    /// Re-read `settings.json` from disk into this handle's store (used after
    /// an external writer such as `LegacyImport.applyImport`).
    pub fn reload(handle: String) -> String {
        let mut stores = match stores().lock() {
            Ok(stores) => stores,
            Err(_) => return failure("the settings store lock is poisoned"),
        };
        let Some(existing) = stores.by_handle.get(&handle) else {
            return failure(format!("unknown settings handle: {handle}"));
        };
        let dir = existing.directory().to_path_buf();
        let reloaded = Store::open(dir);
        let answer = store::snapshot_json(&reloaded).to_string();
        stores.by_handle.insert(handle, reloaded);
        answer
    }

    /// The snapshot: resolved settings, the file path, and any warning or
    /// corrupt-file recovery from the load.
    pub fn snapshot(handle: String) -> String {
        match with_store(&handle, |store| store::snapshot_json(store)) {
            Ok(snapshot) => snapshot.to_string(),
            Err(error) => failure(error),
        }
    }

    /// One setting's value in effect.
    pub fn get(handle: String, key: String) -> String {
        match with_store(&handle, |store| store.get(&key)) {
            Ok(value) => json!({ "ok": true, "value": value }).to_string(),
            Err(error) => failure(error),
        }
    }

    /// Set one setting. A rejected value or a failed write answers
    /// `{"ok": false, "error": …}` with the snapshot unchanged.
    pub fn set(handle: String, key: String, value_json: String) -> String {
        let value = match parse_json(&value_json, "a setting value") {
            Ok(value) => value,
            Err(error) => return failure(error),
        };

        match with_store(&handle, |store| {
            let result = store.set(&key, value);
            store::mutation_json(result, store)
        }) {
            Ok(answer) => answer.to_string(),
            Err(error) => failure(error),
        }
    }

    /// Set several settings with one atomic write.
    pub fn set_many(handle: String, patch_json: String) -> String {
        let patch = match parse_json(&patch_json, "a settings patch") {
            Ok(patch) => patch,
            Err(error) => return failure(error),
        };

        match with_store(&handle, |store| {
            let result = store.set_many(&patch);
            store::mutation_json(result, store)
        }) {
            Ok(answer) => answer.to_string(),
            Err(error) => failure(error),
        }
    }

    /// Drop one setting, so its default applies again.
    pub fn reset(handle: String, key: String) -> String {
        match with_store(&handle, |store| {
            let result = store.reset(&key);
            store::mutation_json(result, store)
        }) {
            Ok(answer) => answer.to_string(),
            Err(error) => failure(error),
        }
    }

    /// A recent list (`"videos"` or `"playlists"`), newest first.
    pub fn recent(handle: String, kind: String) -> String {
        let Some(kind) = parse_kind(&kind) else {
            return failure(format!("unknown recent list: {kind}"));
        };

        match with_store(&handle, |store| store.recent(kind).to_value()) {
            Ok(entries) => json!({ "ok": true, "entries": entries }).to_string(),
            Err(error) => failure(error),
        }
    }

    /// Add paths to a recent list, newest batch first (upstream's order), and
    /// persist it.
    pub fn add_recent(handle: String, kind: String, items_json: String) -> String {
        let Some(kind) = parse_kind(&kind) else {
            return failure(format!("unknown recent list: {kind}"));
        };

        let items = match parse_json(&items_json, "recent entries") {
            Ok(value) => value,
            Err(error) => return failure(error),
        };

        let entries: Vec<RecentEntry> = match serde_json::from_value(items) {
            Ok(entries) => entries,
            Err(error) => return failure(format!("recent entries: {error}")),
        };

        match with_store(&handle, |store| store.add_recent(kind, entries)) {
            Ok(Ok(list)) => json!({ "ok": true, "entries": list.to_value() }).to_string(),
            Ok(Err(error)) => failure(error),
            Err(error) => failure(error),
        }
    }

    /// Drop one path from a recent list.
    pub fn remove_recent(handle: String, kind: String, path: String) -> String {
        let Some(kind) = parse_kind(&kind) else {
            return failure(format!("unknown recent list: {kind}"));
        };

        match with_store(&handle, |store| store.remove_recent(kind, &path)) {
            Ok(Ok(list)) => json!({ "ok": true, "entries": list.to_value() }).to_string(),
            Ok(Err(error)) => failure(error),
            Err(error) => failure(error),
        }
    }

    /// The user's keymap overrides (`action id → keystrokes`) for P1.7's
    /// `effectiveBindings`.
    pub fn keymap_overrides(handle: String) -> String {
        match with_store(&handle, |store| store.settings().keymap_overrides()) {
            Ok(overrides) => json!({ "ok": true, "overrides": overrides }).to_string(),
            Err(error) => failure(error),
        }
    }

    /// The BCP 47 tag of `player/language` (`""` when unset), for
    /// `nsh/i18n`'s `setLocale`.
    pub fn language_tag(handle: String) -> String {
        match with_store(&handle, |store| store.language_tag()) {
            Ok(tag) => json!({ "ok": true, "tag": tag }).to_string(),
            Err(error) => failure(error),
        }
    }

    /// The data directory for this launch: an explicit value, else
    /// `NATIVEPLAYER_DATA_DIR`, else the host's own (`""` when none is given).
    pub fn resolve_data_dir(
        explicit: Option<String>,
        env_dir: Option<String>,
        host_dir: Option<String>,
    ) -> String {
        Store::resolve_data_dir(
            explicit.as_deref(),
            env_dir.as_deref(),
            host_dir.as_deref(),
        )
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default()
    }

    /// Every known setting key, sorted (the Settings dialog builds its schema
    /// check from this).
    pub fn known_keys() -> String {
        json!({ "ok": true, "keys": super::schema::keys().collect::<Vec<_>>() }).to_string()
    }

    /// The defaults, resolved (the dialog's "changed from default" markers).
    pub fn defaults() -> String {
        json!({ "ok": true, "settings": AppSettings::new().resolved() }).to_string()
    }

    /// Close the store for `handle`.
    pub fn destroy(handle: String) -> bool {
        match stores().lock() {
            Ok(mut stores) => stores.by_handle.remove(&handle).is_some(),
            Err(_) => false,
        }
    }

    /// How many stores are open (the leak test).
    pub fn count() -> u32 {
        stores()
            .lock()
            .map(|stores| stores.by_handle.len() as u32)
            .unwrap_or_default()
    }
}

/// `"videos"`/`"playlists"` → [`RecentKind`].
fn parse_kind(kind: &str) -> Option<RecentKind> {
    match kind {
        "videos" => Some(RecentKind::Videos),
        "playlists" => Some(RecentKind::Playlists),
        _ => None,
    }
}

/// The playlist-document side: opening, saving and the three-tier helpers.
#[module]
pub struct PlaylistSettings;

#[module]
impl PlaylistSettings {
    /// Open a `.gpls` and answer the settings, videos, grid, report and save
    /// flags the shell needs (see [`super::document`]).
    pub fn open(path: String, globals_json: String) -> String {
        let globals = match parse_json(&globals_json, "the global settings") {
            Ok(value) => match json_object(&value, "the global settings") {
                Ok(globals) => globals,
                Err(error) => return failure(error),
            },
            Err(error) => return failure(error),
        };

        match document::open_playlist(std::path::Path::new(&path), &globals) {
            Ok(result) => result.to_string(),
            Err(error) => json!({ "ok": false, "error": error }).to_string(),
        }
    }

    /// Write a playlist from the session JSON (videos, overrides, grid, the
    /// preserved entries and the document's bookmarks/lists/window state).
    pub fn save(path: String, session_json: String, globals_json: String) -> String {
        let session = match parse_json(&session_json, "the playlist session") {
            Ok(session) => session,
            Err(error) => return failure(error),
        };
        let globals = match parse_json(&globals_json, "the global settings") {
            Ok(value) => match json_object(&value, "the global settings") {
                Ok(globals) => globals,
                Err(error) => return failure(error),
            },
            Err(error) => return failure(error),
        };

        match document::save_playlist(std::path::Path::new(&path), &session, &globals) {
            Ok(result) => result.to_string(),
            Err(error) => document::save_error(&error).to_string(),
        }
    }

    /// The value in effect for `key`: a video's own explicit value, else the
    /// playlist's override, else the global setting.
    pub fn effective_get(
        key: String,
        overrides_json: String,
        globals_json: String,
        video_json: Option<String>,
    ) -> String {
        let overrides = match parse_overrides(&overrides_json) {
            Ok(overrides) => overrides,
            Err(error) => return failure(error),
        };
        let globals = match parse_overrides(&globals_json) {
            Ok(globals) => globals,
            Err(error) => return failure(error),
        };

        // A video's own JSON holds the model's attribute (`rate`), while the
        // caller passes the setting key (`video_defaults/rate`): the
        // `VIDEO_DEFAULT_ATTRS` table is the one mapping between them.
        let video_field = crate::playlist::model::VIDEO_DEFAULT_ATTRS
            .iter()
            .find(|(setting, _)| *setting == key)
            .map(|(_, attr)| *attr)
            .or_else(|| {
                key.strip_prefix("playlist/")
                    .filter(|attr| !attr.contains('/'))
            });

        let video = match video_json.as_deref() {
            None => None,
            Some(text) => match parse_json(text, "a video's parameters") {
                Ok(value) => video_field
                    .and_then(|field| value.get(field).cloned())
                    .or_else(|| value.get(key.as_str()).cloned()),
                Err(error) => return failure(error),
            },
        };

        let tier = playlist_settings::effective_tier(&key, video.as_ref(), &overrides);
        let value = playlist_settings::effective_value(&key, video.as_ref(), &overrides, &globals);

        json!({
            "ok": true,
            "value": value,
            "tier": match tier {
                playlist_settings::Tier::Video => "video",
                playlist_settings::Tier::Playlist => "playlist",
                playlist_settings::Tier::Global => "global",
            },
        })
        .to_string()
    }

    /// What the playlist keeps (`_PlaylistSettings::kept`).
    pub fn kept(overrides_json: String, globals_json: String) -> String {
        let overrides = match parse_overrides(&overrides_json) {
            Ok(overrides) => overrides,
            Err(error) => return failure(error),
        };
        let globals = match parse_overrides(&globals_json) {
            Ok(globals) => globals,
            Err(error) => return failure(error),
        };

        let session = PlaylistSettingsSession::with_overrides(overrides);
        json!({
            "ok": true,
            "kept": session.kept(&globals),
            "isKeepingAll": session.is_keeping_all(&globals),
        })
        .to_string()
    }

    /// The `.gpls` `settings` object (`playlist_kwargs`).
    pub fn playlist_kwargs(overrides_json: String, globals_json: String) -> String {
        let overrides = match parse_overrides(&overrides_json) {
            Ok(overrides) => overrides,
            Err(error) => return failure(error),
        };
        let globals = match parse_overrides(&globals_json) {
            Ok(globals) => globals,
            Err(error) => return failure(error),
        };

        let session = PlaylistSettingsSession::with_overrides(overrides);
        let kwargs = session.playlist_kwargs(&globals);
        json!({ "ok": true, "settings": kwargs }).to_string()
    }

    /// Whether the playlist keeps every setting
    /// (`playlist/save_all_settings`).
    pub fn is_keeping_all(overrides_json: String, globals_json: String) -> bool {
        let Ok(overrides) = parse_overrides(&overrides_json) else {
            return false;
        };
        let Ok(globals) = parse_overrides(&globals_json) else {
            return false;
        };

        PlaylistSettingsSession::with_overrides(overrides).is_keeping_all(&globals)
    }

    /// The `grid_state` a save writes: only the session's overridden attributes
    /// are explicit (all twelve while keeping all).
    pub fn grid_state_for_dump(
        live_grid_json: String,
        overrides_json: String,
        is_keeping_all: bool,
    ) -> String {
        let live = match parse_json(&live_grid_json, "the live grid state") {
            Ok(value) => match crate::playlist::GridState::from_value(&value) {
                Ok(state) => state,
                Err(error) => return failure(error),
            },
            Err(error) => return failure(error),
        };
        let overrides = match parse_overrides(&overrides_json) {
            Ok(overrides) => overrides,
            Err(error) => return failure(error),
        };

        let session = PlaylistSettingsSession::with_overrides(overrides);
        let dumped = playlist_settings::grid_state_for_dump(&live, &session, is_keeping_all);

        match serde_json::to_value(&dumped) {
            Ok(value) => json!({ "ok": true, "gridState": value }).to_string(),
            Err(error) => failure(format!("could not serialize the grid: {error}")),
        }
    }

    /// The setting keys a `.gpls` `settings` object may hold, in upstream's
    /// order (the dialog marks these as playlist-scoped).
    pub fn playlist_scoped_keys() -> String {
        json!({
            "ok": true,
            "keys": AppSettings::playlist_scoped_keys().collect::<Vec<_>>(),
        })
        .to_string()
    }
}

/// A JSON object of setting values (the overrides or the globals).
fn parse_overrides(text: &str) -> Result<BTreeMap<String, Value>, String> {
    json_object(&parse_json(text, "a settings object")?, "a settings object")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let unique = format!(
            "np-i15-bridge-{}-{tag}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default(),
        );
        let path = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&path).expect("temp dir");
        path
    }

    #[test]
    fn a_store_handle_lives_until_it_is_destroyed() {
        let directory = temp_dir("handle");

        let handle = SettingsStore::create(directory.to_string_lossy().into_owned());
        assert!(handle.starts_with("settings-"));

        let snapshot: Value =
            serde_json::from_str(&SettingsStore::snapshot(handle.clone())).unwrap();
        assert_eq!(snapshot["ok"], json!(true));
        assert_eq!(snapshot["settings"]["video_defaults/rate"], json!(1.0));

        let set: Value = serde_json::from_str(&SettingsStore::set(
            handle.clone(),
            "video_defaults/rate".to_owned(),
            "1.5".to_owned(),
        ))
        .unwrap();
        assert_eq!(set["ok"], json!(true));
        assert_eq!(set["snapshot"]["settings"]["video_defaults/rate"], json!(1.5));

        assert!(SettingsStore::destroy(handle.clone()));
        assert!(!SettingsStore::destroy(handle.clone()));

        let missing: Value =
            serde_json::from_str(&SettingsStore::snapshot(handle)).unwrap();
        assert_eq!(missing["ok"], json!(false));

        std::fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn a_refused_set_answers_an_error_and_keeps_the_value() {
        let directory = temp_dir("refused");
        let handle = SettingsStore::create(directory.to_string_lossy().into_owned());

        let answer: Value = serde_json::from_str(&SettingsStore::set(
            handle.clone(),
            "video_defaults/volume_max".to_owned(),
            "125".to_owned(),
        ))
        .unwrap();

        assert_eq!(answer["ok"], json!(false));
        assert!(
            answer["error"].as_str().unwrap().contains("100, 150, 200"),
            "{answer}",
        );
        assert_eq!(
            answer["snapshot"]["settings"]["video_defaults/volume_max"],
            json!(100),
        );

        SettingsStore::destroy(handle);
        std::fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn recent_lists_go_through_the_bridge_in_order() {
        let directory = temp_dir("bridge-recent");
        let handle = SettingsStore::create(directory.to_string_lossy().into_owned());

        let added: Value = serde_json::from_str(&SettingsStore::add_recent(
            handle.clone(),
            "playlists".to_owned(),
            r#"[{"path": "/l/a.gpls", "opened_at": 1}, {"path": "/l/b.gpls", "opened_at": 2}]"#
                .to_owned(),
        ))
        .unwrap();
        assert_eq!(added["ok"], json!(true));
        assert_eq!(added["entries"][0]["path"], json!("/l/a.gpls"));
        assert_eq!(added["entries"][1]["path"], json!("/l/b.gpls"));

        let removed: Value = serde_json::from_str(&SettingsStore::remove_recent(
            handle.clone(),
            "playlists".to_owned(),
            "/l/a.gpls".to_owned(),
        ))
        .unwrap();
        assert_eq!(removed["entries"].as_array().unwrap().len(), 1);

        let unknown: Value = serde_json::from_str(&SettingsStore::recent(
            handle.clone(),
            "nonsense".to_owned(),
        ))
        .unwrap();
        assert_eq!(unknown["ok"], json!(false));

        SettingsStore::destroy(handle);
        std::fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn the_pure_playlist_helpers_answer_three_tiers() {
        let globals = json!({"video_defaults/rate": 1.0}).to_string();
        let overrides = json!({"video_defaults/rate": 1.5}).to_string();

        let global: Value = serde_json::from_str(&PlaylistSettings::effective_get(
            "video_defaults/rate".to_owned(),
            "{}".to_owned(),
            globals.clone(),
            None,
        ))
        .unwrap();
        assert_eq!(global["value"], json!(1.0));
        assert_eq!(global["tier"], json!("global"));

        let playlist: Value = serde_json::from_str(&PlaylistSettings::effective_get(
            "video_defaults/rate".to_owned(),
            overrides.clone(),
            globals.clone(),
            None,
        ))
        .unwrap();
        assert_eq!(playlist["value"], json!(1.5));
        assert_eq!(playlist["tier"], json!("playlist"));

        let video: Value = serde_json::from_str(&PlaylistSettings::effective_get(
            "video_defaults/rate".to_owned(),
            overrides.clone(),
            globals.clone(),
            Some(json!({"rate": 1.0}).to_string()),
        ))
        .unwrap();
        assert_eq!(video["value"], json!(1.0));
        assert_eq!(video["tier"], json!("video"));

        let kept: Value =
            serde_json::from_str(&PlaylistSettings::kept(overrides.clone(), globals.clone()))
                .unwrap();
        assert_eq!(kept["kept"]["video_defaults/rate"], json!(1.5));
        assert_eq!(kept["isKeepingAll"], json!(false));

        let kwargs: Value = serde_json::from_str(&PlaylistSettings::playlist_kwargs(
            overrides.clone(),
            globals.clone(),
        ))
        .unwrap();
        assert_eq!(kwargs["settings"]["video_defaults"]["rate"], json!(1.5));

        assert!(!PlaylistSettings::is_keeping_all(overrides, globals));
    }

    #[test]
    fn the_grid_dump_helper_keeps_only_the_override_attributes() {
        let live = json!({
            "mode": "fixed",
            "rows": 2,
            "cols": 3,
            "is_fit": true,
            "col_weights": [1.0, 2.0],
        })
        .to_string();

        let dumped: Value = serde_json::from_str(&PlaylistSettings::grid_state_for_dump(
            live.clone(),
            json!({"playlist/grid_mode": "fixed"}).to_string(),
            false,
        ))
        .unwrap();

        assert_eq!(dumped["ok"], json!(true));
        assert_eq!(dumped["gridState"]["mode"], json!("fixed"));
        assert!(
            dumped["gridState"].get("rows").is_none(),
            "an inherited attribute is left to the defaults: {}",
            dumped["gridState"],
        );
        assert_eq!(dumped["gridState"]["col_weights"][1], json!(2.0));

        let all: Value = serde_json::from_str(&PlaylistSettings::grid_state_for_dump(
            live,
            "{}".to_owned(),
            true,
        ))
        .unwrap();
        assert_eq!(all["gridState"]["rows"], json!(2));
        assert_eq!(all["gridState"]["cols"], json!(3));
    }

    #[test]
    fn the_data_dir_and_known_keys_are_answers_not_exceptions() {
        assert_eq!(
            SettingsStore::resolve_data_dir(
                None,
                Some("/env".to_owned()),
                Some("/host".to_owned())
            ),
            "/env",
        );
        assert_eq!(
            SettingsStore::resolve_data_dir(None, None, None),
            String::new(),
        );

        let keys: Value = serde_json::from_str(&SettingsStore::known_keys()).unwrap();
        assert!(keys["keys"].as_array().unwrap().len() > 120);
        assert!(
            keys["keys"]
                .as_array()
                .unwrap()
                .contains(&json!("playlist/unsaved_changes"))
        );

        let scoped: Value =
            serde_json::from_str(&PlaylistSettings::playlist_scoped_keys()).unwrap();
        assert_eq!(scoped["keys"].as_array().unwrap().len(), 60 + 53);
    }

    #[test]
    fn reload_picks_up_external_settings_write_and_prevents_overwrite() {
        let dir = tempfile::tempdir().expect("temp dir");
        let handle = SettingsStore::create(dir.path().to_string_lossy().into_owned());
        let path = dir.path().join("settings.json");

        // Simulate LegacyImport writing through a separate Store instance.
        std::fs::write(
            &path,
            serde_json::json!({
                "player/language": "zh_CN",
                "misc/mouse_hide_timeout": 12
            })
            .to_string(),
        )
        .expect("write external settings.json");

        let reloaded: Value =
            serde_json::from_str(&SettingsStore::reload(handle.clone())).expect("reload json");
        assert_eq!(reloaded["settings"]["player/language"], json!("zh_CN"));
        assert_eq!(reloaded["settings"]["misc/mouse_hide_timeout"], json!(12));

        // A subsequent write must preserve the reloaded external values.
        let mutated: Value = serde_json::from_str(&SettingsStore::set(
            handle.clone(),
            "playlist/grid_fit".to_owned(),
            "false".to_owned(),
        ))
        .expect("set json");
        assert_eq!(mutated["ok"], json!(true));
        assert_eq!(
            mutated["snapshot"]["settings"]["player/language"],
            json!("zh_CN")
        );
        assert_eq!(
            mutated["snapshot"]["settings"]["misc/mouse_hide_timeout"],
            json!(12)
        );
        assert_eq!(
            mutated["snapshot"]["settings"]["playlist/grid_fit"],
            json!(false)
        );

        let disk: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).expect("read disk"))
                .expect("disk json");
        assert_eq!(disk["player/language"], json!("zh_CN"));
        assert_eq!(disk["misc/mouse_hide_timeout"], json!(12));
        SettingsStore::destroy(handle);
    }
}
