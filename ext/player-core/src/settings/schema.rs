//! The app's settings schema: one static registry of every key the store
//! accepts, its type, its range or its enum values, and its upstream default.
//!
//! # Canonical representation
//!
//! `settings.json` is a **flat JSON object keyed by upstream GridPlayer's own
//! `QSettings` paths** — `{"playlist/save_position": true,
//! "video_defaults/rate": 1.5, "player/language": "zh_CN"}` — and holds only
//! the keys the user changed from their default (sparse). Reading resolves the
//! defaults table under the stored values. That gives exactly one spelling of
//! every setting in the codebase: the same strings `params/settings_bindings.py`
//! uses for the playlist overrides, so `settings.json`, the three-tier
//! precedence and a `.gpls` `settings` object never disagree about a key.
//!
//! # Why a registry and not 200 struct fields
//!
//! Upstream has 217 settings; P1 exposes the local-playback subset and later
//! phases extend it. A typed registry — key, [`Kind`], default — keeps every
//! key validated and additive in one place, while [`AppSettings`] still reads
//! the P1 keys through typed accessors ([`AppSettings::rate`],
//! [`AppSettings::unsaved_changes`], [`AppSettings::grid_mode`], …). A struct
//! with one field per key would either need a 200-arm `match` in front of it
//! anyway (because `settings_set(key, value_json)` is keyed by upstream string)
//! or lose the unknown-key tolerance the JSON file needs. The ADR `0012`
//! records the decision and the full key/default table.
//!
//! # Defaults
//!
//! Every `playlist/…` and `video_defaults/…` default is read from
//! [`crate::playlist::Defaults::global`], the table already pinned to upstream's
//! `_default_settings` by `tests/fixtures/parity/settings_defaults_table.json`.
//! The app-scoped keys (`player/…`, `misc/…`, `screenshots/…`, the two recent
//! lists) are declared here with the same upstream values.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde_json::{Value, json};

use crate::playlist::enums::{
    AddMode, DropAction, GridMode, ListUpdate, ListView, OverlayShow, UnsavedChangesMode,
    VideoCellViewMode, VideoEndAction, VideoInitialState,
};
use crate::playlist::model::{PLAYLIST_ATTRS, VIDEO_DEFAULT_ATTRS};

/// The most recent entries a persisted recent list holds (issue #15: 20).
pub const RECENT_LIMIT: usize = 20;

/// `playlist/save_all_settings`, the key `_PlaylistSettings::is_keeping_all`
/// reads.
pub const SAVE_ALL_KEY: &str = "playlist/save_all_settings";

/// The kind of value a setting accepts.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// `true`/`false`.
    Bool,
    /// A whole number in `min..=max`.
    Int {
        /// The smallest accepted value (inclusive).
        min: i64,
        /// The largest accepted value (inclusive).
        max: i64,
    },
    /// A number in `min..=max`.
    Float {
        /// The smallest accepted value (inclusive).
        min: f64,
        /// The largest accepted value (inclusive).
        max: f64,
    },
    /// One of these exact strings.
    Enum(Vec<&'static str>),
    /// One of these whole numbers.
    IntChoice(Vec<i64>),
    /// Any string.
    Text,
    /// An array of strings.
    TextArray,
    /// Any JSON array (an upstream array of non-strings, such as `crop`).
    Array,
    /// Any JSON object.
    Object,
    /// A keymap overrides object: `action id → array of keystrokes`.
    Keymap,
    /// A recent list: an array of `{ "path": string, "opened_at": number }`.
    RecentList,
}

/// The app-scoped defaults, `(key, JSON value)`.
///
/// Values are upstream `_default_settings`' own, except `player/language`,
/// which our UI shows as a BCP 47 tag (`en-US`) while upstream stores an
/// underscore code (`en_US`): [`language_tag`]/[`language_setting`] convert at
/// that one boundary.
const APP_DEFAULTS: &[(&str, &str)] = &[
    ("last_playlist", "\"\""),
    ("misc/mouse_hide", "true"),
    ("misc/mouse_hide_timeout", "5"),
    ("player/ask_before_delete", "true"),
    ("player/color_scheme", "\"system\""),
    ("player/debug_logging", "false"),
    ("player/decode_mode", "\"auto\""),
    ("player/grid_templates", "[]"),
    ("player/delete_mode", "\"trash\""),
    ("player/inhibit_screensaver", "true"),
    ("player/keymap", "{}"),
    ("player/language", "\"en_US\""),
    ("player/recent_list_enabled", "true"),
    ("player/recent_list_max_size", "10"),
    ("player/update_check", "false"),
    ("player/update_check_dev", "false"),
    ("player/update_check_interval", "\"weekly\""),
    ("player/update_last_check", "0.0"),
    ("player/update_skipped", "\"\""),
    ("recent_list_playlists", "[]"),
    ("recent_list_videos", "[]"),
    ("screenshots/dir", "\"\""),
    ("screenshots/filename_template", "\"%F_%P\""),
    ("screenshots/format", "\"png\""),
    ("screenshots/jpg_quality", "90"),
];

/// The keys P1 validates beyond their default's own JSON type.
///
/// A key not listed here still validates against its default's type
/// ([`Kind::Bool`], [`Kind::Int`], …) through [`kind`], so every playlist and
/// video default is typed without being repeated.
fn constrained_kind(key: &str) -> Option<Kind> {
    let values = |list: &[&'static str]| Kind::Enum(list.to_vec());

    Some(match key {
        // Playback
        "video_defaults/rate" => Kind::Float {
            min: 0.2,
            max: 12.0,
        },
        "video_defaults/volume" => Kind::Float {
            min: 0.0,
            max: 2.0,
        },
        "video_defaults/volume_max" => Kind::IntChoice(vec![100, 150, 200]),
        "video_defaults/cell_view_mode" => {
            values(&[VideoCellViewMode::Fill.as_str(), VideoCellViewMode::Fit.as_str(), VideoCellViewMode::Stretch.as_str()])
        }
        "video_defaults/end_action" => values(VideoEndAction::ALL.iter().map(|v| v.as_str()).collect::<Vec<_>>().leak()),
        "video_defaults/initial_state" => values(
            VideoInitialState::ALL.iter().map(|v| v.as_str()).collect::<Vec<_>>().leak(),
        ),
        "video_defaults/picture_time" => Kind::Int { min: 0, max: 600 },
        "video_defaults/list_fail_wait" => Kind::Int { min: 0, max: 60 },

        // Overlay
        "playlist/overlay_show" => values(&[OverlayShow::Pointer.as_str(), OverlayShow::Always.as_str(), OverlayShow::Never.as_str()]),
        "playlist/overlay_delay" => Kind::Float { min: 0.0, max: 10.0 },
        "playlist/overlay_timeout" => Kind::Int { min: 0, max: 60 },
        "playlist/overlay_opacity" => Kind::Int { min: 0, max: 100 },

        // Interaction
        "playlist/seek_step_short" | "playlist/seek_step_medium" | "playlist/seek_step_long" => {
            Kind::Float { min: 0.0, max: 600.0 }
        }
        "playlist/zoom_step" => Kind::Int { min: 1, max: 100 },
        "playlist/disable_mouse_click_events" | "playlist/disable_mouse_wheel_events" => Kind::Bool,
        "playlist/drop_action_internal" => {
            values(&[DropAction::Insert.as_str(), DropAction::Replace.as_str()])
        }
        "playlist/drop_action_external" => {
            values(&[DropAction::Insert.as_str(), DropAction::Replace.as_str()])
        }
        "playlist/add_mode" => values(
            AddMode::ALL.iter().map(|v| v.as_str()).collect::<Vec<_>>().leak(),
        ),
        "playlist/list_view" => values(
            ListView::ALL.iter().map(|v| v.as_str()).collect::<Vec<_>>().leak(),
        ),
        "playlist/list_update" => values(
            ListUpdate::ALL.iter().map(|v| v.as_str()).collect::<Vec<_>>().leak(),
        ),
        "playlist/folder_max_entries" => Kind::Int { min: 0, max: 1_000_000 },

        // Grid
        "playlist/grid_mode" => values(
            GridMode::ALL.iter().map(|v| v.as_str()).collect::<Vec<_>>().leak(),
        ),
        "playlist/grid_size" => Kind::Int { min: 0, max: 50 },
        "playlist/grid_rows" | "playlist/grid_cols" => Kind::Int { min: 1, max: 20 },
        "playlist/grid_crop" | "playlist/tile_crop" | "playlist/single_mode_crop" => {
            Kind::Int { min: 0, max: 100 }
        }

        // Unsaved work
        "playlist/unsaved_changes" => values(
            UnsavedChangesMode::ALL.iter().map(|v| v.as_str()).collect::<Vec<_>>().leak(),
        ),

        // App
        "player/grid_templates" => Kind::Array,
        "player/language" => Kind::Text,
        "player/debug_logging" => Kind::Bool,
        "player/color_scheme" => values(&["system", "dark", "light"]),
        "player/decode_mode" => values(&["auto", "software"]),
        "player/ask_before_delete" => Kind::Bool,
        "player/delete_mode" => values(&["trash", "permanent"]),
        "player/keymap" => Kind::Keymap,
        "player/recent_list_max_size" => Kind::Int { min: 1, max: 100 },
        "player/update_check" => Kind::Bool,
        "player/update_check_dev" => Kind::Bool,
        "player/update_check_interval" => values(&["daily", "weekly", "monthly"]),
        "player/update_last_check" => Kind::Float { min: 0.0, max: 1e12 },
        "player/update_skipped" => Kind::Text,
        "misc/mouse_hide_timeout" => Kind::Int { min: 0, max: 60 },
        "screenshots/format" => values(&["png", "jpg"]),
        "screenshots/jpg_quality" => Kind::Int { min: 1, max: 100 },
        "recent_list_videos" | "recent_list_playlists" => Kind::RecentList,

        _ => return None,
    })
}

/// Every key, its kind.
fn kinds() -> &'static BTreeMap<String, Kind> {
    static KINDS: OnceLock<BTreeMap<String, Kind>> = OnceLock::new();

    KINDS.get_or_init(|| {
        let mut kinds = BTreeMap::new();

        for (key, value) in play_defaults().iter() {
            if let Some(kind) = constrained_kind(key) {
                kinds.insert((*key).to_owned(), kind);
            } else {
                kinds.insert((*key).to_owned(), kind_of_value(value));
            }
        }

        for (key, json) in APP_DEFAULTS {
            let default: Value =
                serde_json::from_str(json).expect("an app default is JSON");
            let kind = constrained_kind(key).unwrap_or_else(|| kind_of_value(&default));
            kinds.insert((*key).to_owned(), kind);
        }

        kinds
    })
}

/// The global settings view the playlist codec already pins to upstream.
fn play_defaults() -> &'static BTreeMap<String, Value> {
    static DEFAULTS: OnceLock<BTreeMap<String, Value>> = OnceLock::new();
    DEFAULTS.get_or_init(|| {
        crate::playlist::Defaults::global()
            .iter()
            .map(|(key, value)| (key.to_owned(), value.clone()))
            .collect()
    })
}

/// The kind a default's own JSON type implies.
fn kind_of_value(value: &Value) -> Kind {
    match value {
        Value::Bool(_) => Kind::Bool,
        Value::Number(number) if number.is_i64() || number.is_u64() => {
            Kind::Int { min: i64::MIN, max: i64::MAX }
        }
        Value::Number(_) => Kind::Float { min: f64::MIN, max: f64::MAX },
        Value::String(_) => Kind::Text,
        Value::Array(items) if items.iter().all(Value::is_string) => Kind::TextArray,
        Value::Array(_) => Kind::Array,
        Value::Object(_) => Kind::Object,
        Value::Null => Kind::Text,
    }
}

/// Whether `key` is a setting this build knows.
pub fn is_known(key: &str) -> bool {
    kinds().contains_key(key)
}

/// The keys this build knows, sorted.
pub fn keys() -> impl Iterator<Item = &'static str> {
    kinds().keys().map(String::as_str)
}

/// A known key's default, resolved from the table it comes from.
pub fn default_value(key: &str) -> Option<Value> {
    if let Some(value) = play_defaults().get(key) {
        return Some(value.clone());
    }

    APP_DEFAULTS
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, json)| serde_json::from_str(json).expect("app default is JSON"))
}

/// A known key's kind.
pub fn kind(key: &str) -> Option<&'static Kind> {
    kinds().get(key)
}

/// Whether `value` is acceptable for `key`, with the reason it is not.
pub fn validate(key: &str, value: &Value) -> Result<(), String> {
    let Some(kind) = kind(key) else {
        return Err(format!("unknown setting: {key}"));
    };

    let is_accepted = match kind {
        Kind::Bool => value.is_boolean(),
        Kind::Int { min, max } => value
            .as_i64()
            .is_some_and(|number| number >= *min && number <= *max),
        Kind::Float { min, max } => value
            .as_f64()
            .is_some_and(|number| number.is_finite() && number >= *min && number <= *max),
        Kind::Enum(values) => value
            .as_str()
            .is_some_and(|text| values.iter().any(|value| *value == text)),
        Kind::IntChoice(values) => value
            .as_i64()
            .is_some_and(|number| values.contains(&number)),
        Kind::Text => value.is_string(),
        Kind::TextArray => value
            .as_array()
            .is_some_and(|items| items.iter().all(Value::is_string)),
        Kind::Array => value.is_array(),
        Kind::Object => value.is_object(),
        Kind::Keymap => value.as_object().is_some_and(|map| {
            map.values()
                .all(|bindings| bindings.as_array().is_some_and(|keys| keys.iter().all(Value::is_string)))
        }),
        Kind::RecentList => validate_recent_list(value).is_ok(),
    };

    if is_accepted {
        return Ok(());
    }

    Err(match kind {
        Kind::Bool => format!("{key} must be true or false"),
        Kind::Int { min, max } => format!("{key} must be a whole number between {min} and {max}"),
        Kind::Float { min, max } => format!("{key} must be a number between {min} and {max}"),
        Kind::Enum(values) => format!("{key} must be one of {}", values.join(", ")),
        Kind::IntChoice(values) => {
            let values: Vec<String> = values.iter().map(ToString::to_string).collect();
            format!("{key} must be one of {}", values.join(", "))
        }
        Kind::Text => format!("{key} must be text"),
        Kind::TextArray => format!("{key} must be an array of strings"),
        Kind::Array => format!("{key} must be an array"),
        Kind::Object => format!("{key} must be an object"),
        Kind::Keymap => format!("{key} must map an action id to an array of keystrokes"),
        Kind::RecentList => format!("{key} must be an array of {{path, opened_at}} entries"),
    })
}

/// A recent list's stored shape: `[{"path": "…", "opened_at": 1}]`, capped.
pub fn validate_recent_list(value: &Value) -> Result<(), String> {
    let Value::Array(items) = value else {
        return Err("a recent list must be an array".to_owned());
    };

    if items.len() > RECENT_LIMIT {
        return Err(format!("a recent list holds at most {RECENT_LIMIT} entries"));
    }

    for item in items {
        let Value::Object(entry) = item else {
            return Err("a recent entry must be an object".to_owned());
        };

        if !entry.get("path").is_some_and(Value::is_string) {
            return Err("a recent entry needs a string \"path\"".to_owned());
        }

        if !entry
            .get("opened_at")
            .is_some_and(|opened| opened.as_f64().is_some())
        {
            return Err("a recent entry needs a numeric \"opened_at\"".to_owned());
        }
    }

    Ok(())
}

/// A stored settings object: only the keys the user changed, validated.
///
/// Reading resolves [`default_value`] under every stored key, so a getter never
/// has to care whether a value is the user's or the table's. Dropping an
/// invalid stored value (with a warning) is deliberate: one hand-edited line in
/// `settings.json` must not cost the user every other setting.
#[derive(Debug, Clone, PartialEq)]
pub struct AppSettings {
    values: BTreeMap<String, Value>,
}

/// A value that was stored but refused, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RejectedSetting {
    /// The setting key.
    pub key: String,
    /// The reason [`validate`] gave.
    pub reason: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self::new()
    }
}

impl AppSettings {
    /// No user changes: every getter answers its upstream default.
    pub fn new() -> Self {
        Self {
            values: BTreeMap::new(),
        }
    }

    /// The stored keys only (the sparse map `settings.json` holds).
    pub fn stored(&self) -> &BTreeMap<String, Value> {
        &self.values
    }

    /// Read a `settings.json` object. `Err` only for a top level that is not an
    /// object (a corrupt file); individual bad values are dropped and returned
    /// so the caller can warn.
    pub fn from_stored(value: &Value) -> Result<(Self, Vec<RejectedSetting>), String> {
        let Value::Object(map) = value else {
            return Err("settings.json must hold a JSON object".to_owned());
        };

        let mut settings = Self::new();
        let mut rejected = Vec::new();

        for (key, value) in map {
            match validate(key, value) {
                Ok(()) => {
                    if value != &default_value(key).unwrap_or(Value::Null) {
                        settings.values.insert(key.clone(), value.clone());
                    }
                }
                Err(reason) => rejected.push(RejectedSetting {
                    key: key.clone(),
                    reason,
                }),
            }
        }

        Ok((settings, rejected))
    }

    /// The file's JSON: only the changed keys, sorted, pretty-printed.
    pub fn to_stored_value(&self) -> Value {
        serde_json::to_value(&self.values).unwrap_or_else(|_| json!({}))
    }

    /// The value in effect: the user's, else the upstream default, else `null`.
    pub fn get(&self, key: &str) -> Value {
        if let Some(value) = self.values.get(key) {
            return value.clone();
        }

        default_value(key).unwrap_or(Value::Null)
    }

    /// Whether the user changed this key from its default.
    pub fn is_set(&self, key: &str) -> bool {
        self.values.contains_key(key)
    }

    /// Set a key after validating it. Storing the default removes the key, so
    /// the file stays sparse and a later change of a default reaches the user.
    ///
    /// Nothing changes on a rejected value: the caller answers the error and the
    /// last known good value stays in memory and on disk.
    pub fn set(&mut self, key: &str, value: Value) -> Result<(), String> {
        validate(key, &value)?;

        if default_value(key).is_some_and(|default| default == value) {
            self.values.remove(key);
        } else {
            self.values.insert(key.to_owned(), value);
        }

        Ok(())
    }

    /// Drop a key, so its default applies again.
    pub fn reset(&mut self, key: &str) {
        self.values.remove(key);
    }

    /// Every setting in effect (defaults resolved under the stored values).
    pub fn resolved(&self) -> BTreeMap<String, Value> {
        let mut resolved = BTreeMap::new();

        for key in keys() {
            resolved.insert(key.to_owned(), self.get(key));
        }

        // A key the table does not know cannot be stored (validate refuses it),
        // so there is nothing else to merge.
        resolved
    }

    /// The keymap overrides: `action id → keystrokes` for P1.7's
    /// `effectiveBindings`.
    pub fn keymap_overrides(&self) -> BTreeMap<String, Vec<String>> {
        let Value::Object(map) = self.get("player/keymap") else {
            return BTreeMap::new();
        };

        map.iter()
            .filter_map(|(key, bindings)| {
                let bindings: Vec<String> = bindings
                    .as_array()?
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect();
                Some((key.clone(), bindings))
            })
            .collect()
    }

    /// Global values for the playlist codec: the settings a `.gpls` parse fills
    /// omitted fields from (`Defaults::with_overrides`).
    pub fn playlist_defaults(&self) -> BTreeMap<String, Value> {
        self.resolved()
    }

    /// Playback rate (`video_defaults/rate`).
    pub fn rate(&self) -> f64 {
        self.get("video_defaults/rate")
            .as_f64()
            .unwrap_or(1.0)
    }

    /// Requested volume, as a multiplier (`video_defaults/volume`).
    pub fn volume(&self) -> f64 {
        self.get("video_defaults/volume").as_f64().unwrap_or(1.0)
    }

    /// The volume cap in percent (`video_defaults/volume_max`).
    pub fn volume_max(&self) -> i64 {
        self.get("video_defaults/volume_max")
            .as_i64()
            .unwrap_or(100)
    }

    /// What closing a playlist with unsaved changes does.
    pub fn unsaved_changes(&self) -> UnsavedChangesMode {
        self.get("playlist/unsaved_changes")
            .as_str()
            .and_then(UnsavedChangesMode::parse)
            .unwrap_or(UnsavedChangesMode::Ask)
    }

    /// Whether a save flag is on (`playlist/save_position` and friends).
    pub fn save_flag(&self, flag: crate::playlist::model::SaveFlag) -> bool {
        let key = match flag {
            crate::playlist::model::SaveFlag::Position => "playlist/save_position",
            crate::playlist::model::SaveFlag::State => "playlist/save_state",
            crate::playlist::model::SaveFlag::Window => "playlist/save_window",
            crate::playlist::model::SaveFlag::PathsRelative => "playlist/save_paths_relative",
        };

        self.get(key).as_bool().unwrap_or(false)
    }

    /// Every key a `.gpls` `settings` object may capture, in upstream's order
    /// (`PLAYLIST_ATTRS`, then `VIDEO_DEFAULT_ATTRS`).
    pub fn playlist_scoped_keys() -> impl Iterator<Item = &'static str> {
        PLAYLIST_ATTRS
            .iter()
            .chain(VIDEO_DEFAULT_ATTRS.iter())
            .map(|(key, _)| *key)
    }

    /// The grid's twelve setting keys (`params/settings_bindings.py`
    /// `GRID_STATE_ATTR`).
    pub fn grid_setting_keys() -> &'static [&'static str] {
        crate::playlist::defaults::GRID_SETTING_KEYS
    }
}

/// The `player/language` value as the BCP 47 tag `nsh/i18n` takes
/// (`en_US` → `en-US`); `None` for an empty setting **and** for the dialog's
/// `system` sentinel, since both mean "follow the user's own languages" (ADR
/// `0012` §10 — the TSX controller applies the same rule in `localeTagOf`).
pub fn language_tag(setting: &str) -> Option<String> {
    let trimmed = setting.trim();
    if trimmed.is_empty() || trimmed == "system" {
        return None;
    }

    Some(trimmed.replace('_', "-"))
}

/// The setting value for a BCP 47 tag (`zh-CN` → `zh_CN`), which is what
/// upstream's `player/language` stores.
pub fn language_setting(tag: &str) -> String {
    tag.trim().replace('-', "_")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_has_a_default_of_its_own_kind() {
        let mut count = 0;

        for key in keys() {
            let default = default_value(key)
                .unwrap_or_else(|| panic!("{key} has no default"));
            validate(key, &default).unwrap_or_else(|reason| {
                panic!("{key}'s own default is refused: {reason}");
            });
            count += 1;
        }

        assert!(
            count >= 130,
            "the registry covers the playlist and video defaults too: {count}"
        );
    }

    #[test]
    fn the_playlist_scoped_keys_are_the_codec_s_tables() {
        for (key, _) in PLAYLIST_ATTRS.iter().chain(VIDEO_DEFAULT_ATTRS.iter()) {
            assert!(is_known(key), "{key} is a playlist-scoped setting");
        }

        for key in crate::playlist::defaults::GRID_SETTING_KEYS {
            assert!(is_known(key), "grid setting {key} is known");
        }

        assert_eq!(
            AppSettings::playlist_scoped_keys().count(),
            PLAYLIST_ATTRS.len() + VIDEO_DEFAULT_ATTRS.len(),
        );
        assert_eq!(AppSettings::playlist_scoped_keys().count(), 60 + 53);
    }

    #[test]
    fn the_unsaved_changes_modes_are_the_four_upstream_values() {
        let Kind::Enum(values) = kind("playlist/unsaved_changes").unwrap() else {
            panic!("unsaved_changes is an enum");
        };
        assert_eq!(
            *values,
            vec!["ask", "discard", "auto_save_discard", "auto_save_ask"],
        );
        assert_eq!(values.len(), UnsavedChangesMode::ALL.len());
    }

    #[test]
    fn rate_and_volume_ranges_are_enforced() {
        assert!(validate("video_defaults/rate", &json!(0.2)).is_ok());
        assert!(validate("video_defaults/rate", &json!(12.0)).is_ok());
        assert!(validate("video_defaults/rate", &json!(0.1)).is_err());
        assert!(validate("video_defaults/rate", &json!(12.5)).is_err());
        assert!(validate("video_defaults/rate", &json!("1.5")).is_err());

        assert!(validate("video_defaults/volume", &json!(0.0)).is_ok());
        assert!(validate("video_defaults/volume", &json!(2.0)).is_ok());
        assert!(validate("video_defaults/volume", &json!(2.5)).is_err());

        assert!(validate("video_defaults/volume_max", &json!(150)).is_ok());
        assert!(validate("video_defaults/volume_max", &json!(125)).is_err());
    }

    #[test]
    fn a_rejected_value_leaves_the_prior_one_in_place() {
        let mut settings = AppSettings::new();
        settings.set("video_defaults/rate", json!(1.5)).unwrap();

        let error = settings
            .set("video_defaults/rate", json!(99.0))
            .expect_err("out of range");
        assert!(error.contains("between 0.2 and 12"), "{error}");
        assert_eq!(settings.rate(), 1.5);
        assert_eq!(settings.stored().len(), 1);
    }

    #[test]
    fn setting_the_default_removes_the_key_so_the_file_stays_sparse() {
        let mut settings = AppSettings::new();
        settings.set("video_defaults/rate", json!(1.5)).unwrap();
        assert!(settings.is_set("video_defaults/rate"));
        assert_eq!(settings.stored().len(), 1);

        settings.set("video_defaults/rate", json!(1.0)).unwrap();
        assert!(!settings.is_set("video_defaults/rate"));
        assert!(settings.stored().is_empty());
        assert_eq!(settings.rate(), 1.0, "the default is still answered");
    }

    #[test]
    fn a_stored_file_with_one_bad_line_keeps_the_rest() {
        let stored = json!({
            "video_defaults/rate": 1.5,
            "video_defaults/volume": "loud",
            "not/a/setting": true,
            "playlist/unsaved_changes": "ask",
        });

        let (settings, rejected) = AppSettings::from_stored(&stored).unwrap();

        assert_eq!(settings.rate(), 1.5);
        assert_eq!(settings.volume(), 1.0, "the refused value falls back");
        assert_eq!(rejected.len(), 2, "the bad value and the unknown key");
        assert_eq!(rejected[0].key, "not/a/setting");
        assert_eq!(rejected[1].key, "video_defaults/volume");
        assert!(
            !settings.is_set("playlist/unsaved_changes"),
            "an explicit default is not stored",
        );
    }

    #[test]
    fn a_keymap_override_must_map_to_string_arrays() {
        assert!(validate("player/keymap", &json!({"seek.forward": ["mod+right"]})).is_ok());
        assert!(validate("player/keymap", &json!({"seek.forward": "mod+right"})).is_err());
        assert!(validate("player/keymap", &json!({"seek.forward": [1]})).is_err());
        assert!(validate("player/keymap", &json!([])).is_err());
    }

    #[test]
    fn the_language_setting_and_the_locale_tag_convert_both_ways() {
        assert_eq!(language_tag("en_US").as_deref(), Some("en-US"));
        assert_eq!(language_tag("zh_CN").as_deref(), Some("zh-CN"));
        assert_eq!(language_tag("  ").as_deref(), None);
        // The dialog's `system` sentinel and an empty value are both "follow
        // the user's own languages" (ADR `0012` §10).
        assert_eq!(language_tag("system").as_deref(), None);
        assert_eq!(language_tag(" system ").as_deref(), None);
        assert_eq!(language_setting("zh-CN"), "zh_CN");
        assert_eq!(language_setting("en-US"), "en_US");
    }

    #[test]
    fn the_type_of_an_unconstrained_key_follows_its_default() {
        assert!(validate("playlist/grid_fit", &json!(true)).is_ok());
        assert!(validate("playlist/grid_fit", &json!("yes")).is_err());
        assert!(validate("playlist/tile_snaps", &json!(["tile_edges"])).is_ok());
        assert!(validate("playlist/tile_snaps", &json!(1)).is_err());
        assert!(validate("video_defaults/crop", &json!([0, 0, 0, 0])).is_ok());
        assert!(validate("video_defaults/subtitle_font", &json!("Menlo")).is_ok());
    }

    #[test]
    fn the_grid_defaults_match_the_codec_s_table() {
        for key in crate::playlist::defaults::GRID_SETTING_KEYS {
            assert_eq!(
                default_value(key),
                crate::playlist::Defaults::global().get(key).cloned(),
                "{key} comes from the codec's pinned table",
            );
        }
    }
}
