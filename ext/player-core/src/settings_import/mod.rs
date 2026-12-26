//! Legacy GridPlayer settings import (P2.9, issue #24).
//!
//! GridPlayer keeps its settings in Qt `QSettings` storage. Upstream opens
//! `get_app_data_dir() / "settings.ini"` explicitly with `IniFormat`
//! (`gridplayer/settings.py:423-427`), even on macOS, so the primary legacy
//! file is an INI one under `~/Library/Application Support/GridPlayer/`,
//! `~/.config/GridPlayer/`, or a `--user-data-dir` / `GP_USER_DATA_DIR`
//! directory. The macOS plist candidates
//! (`~/Library/Preferences/vzhd1701.GridPlayer.plist` and its reverse-DNS
//! variant) are also read, because a Qt app that leaves the format to
//! `NativeFormat` — and the older GridPlayer releases the issue names — stores
//! its settings there.
//!
//! The module is a pure reader and mapper with one small writer:
//!
//! - [`ini`] parses Qt's INI dialect (`[group]` sections, `%XX`/`%UXXXX` key
//!   escapes, `\` for a key's `/`, quoted values, comma lists,
//!   `@ByteArray(...)`/`@Variant(...)` wrappers) and re-renders it for the
//!   round-trip tests.
//! - [`plist_read`] reads XML **and** binary plists with the pure-Rust
//!   `plist` crate, flattening Qt's dotted group keys and nested dictionaries
//!   into `group/key` entries.
//! - [`migrate`] is upstream's `_migrate_legacy_keys` plus its six migrations,
//!   ported statement for statement so all 214 golden-oracle cases match.
//! - [`map`] turns the migrated `QSettings` map into a **validated** sparse
//!   settings patch (`crate::settings::schema::{is_known, validate}`), the raw
//!   legacy keymap (converted to NSH keystrokes in TypeScript, where the one
//!   `toNshKeystroke` implementation lives), and a report of everything
//!   ignored or unmapped.
//! - [`store_io`] writes `<dataDir>/settings.json.pre-import-backup` and
//!   applies the patch through the one writer of `settings.json`
//!   (`crate::settings::store`), and keeps the "already offered" flag in
//!   `<dataDir>/legacy-import.json` (never inside `settings.json`: the flag is
//!   not a schema key).
//! - [`locate`] computes the candidate legacy paths from injected inputs, so a
//!   test never reads the user's real home directory.
//! - [`bridge`] is the `LegacyImport` nshm module the shell calls.
//!
//! Nothing here reads the user's legacy file for writing, calls `defaults`, or
//! spawns a process. Reading a legacy file never changes it (one-way snapshot,
//! SPEC §6.8).

pub mod bridge;
pub mod ini;
pub mod locate;
pub mod map;
pub mod migrate;
pub mod plist_read;
pub mod qt;
pub mod store_io;

use std::collections::BTreeMap;

use serde_json::Value;

/// The legacy settings keys whose value upstream serializes as a JSON string
/// (`BaseModel.model_dump_json()` in `_get_storage_value`).
///
/// `player/keymap` is the one the import consumes; the others are decoded so
/// the report and the ignored/unmapped lists see their real shape rather than
/// a string blob. A key not listed here is left exactly as stored.
pub const JSON_STRING_KEYS: &[&str] = &[
    "player/keymap",
    "player/grid_templates",
    "cookies/browser_source",
    "streaming/resolver_patterns",
];

/// Decode the JSON strings upstream stores for model-valued settings.
///
/// A value that is not a JSON object/array is left untouched (a corrupt legacy
/// value must never be replaced by an empty model here); the caller reports
/// what it could not use.
pub fn decode_json_settings(entries: &mut BTreeMap<String, Value>) {
    for key in JSON_STRING_KEYS {
        let Some(Value::String(text)) = entries.get(*key) else {
            continue;
        };

        let Ok(decoded) = serde_json::from_str::<Value>(text) else {
            continue;
        };

        if decoded.is_object() || decoded.is_array() {
            entries.insert((*key).to_owned(), decoded);
        }
    }
}

/// `KeymapOverrides` as the legacy file stores it: an action id → list of Qt
/// shortcut strings.
///
/// Upstream's `KeymapOverrides` is a Pydantic `RootModel`, so `.model_dump_json()`
/// writes the bare object. An older build may have wrapped it in `{"root": …}`;
/// both shapes are accepted. Non-string entries are kept as they are for the
/// report (the TypeScript converter counts and drops them), never silently
/// coerced.
pub fn keymap_overrides(value: &Value) -> Option<BTreeMap<String, Value>> {
    let Value::Object(map) = value else {
        return None;
    };

    if map.len() == 1 && map.contains_key("root") {
        if let Some(Value::Object(inner)) = map.get("root") {
            return Some(inner.iter().map(|(k, v)| (k.clone(), v.clone())).collect());
        }
    }

    Some(map.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn decodes_a_json_string_key_and_leaves_corrupt_ones() {
        let mut entries = BTreeMap::from([
            ("player/keymap".to_owned(), json!(r#"{"Play / Pause": ["Ctrl+Space"]}"#)),
            ("player/grid_templates".to_owned(), json!("not json")),
        ]);

        decode_json_settings(&mut entries);

        assert_eq!(
            entries["player/keymap"],
            json!({"Play / Pause": ["Ctrl+Space"]})
        );
        assert_eq!(entries["player/grid_templates"], json!("not json"));
    }

    #[test]
    fn accepts_both_keymap_override_shapes() {
        assert_eq!(
            keymap_overrides(&json!({"A": ["B"]})).expect("flat"),
            BTreeMap::from([("A".to_owned(), json!(["B"]))])
        );
        assert_eq!(
            keymap_overrides(&json!({"root": {"A": ["B"]}})).expect("rooted"),
            BTreeMap::from([("A".to_owned(), json!(["B"]))])
        );
        assert!(keymap_overrides(&json!(["A"])).is_none());
    }
}
