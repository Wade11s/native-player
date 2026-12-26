//! Mapping the migrated legacy `QSettings` map to NativePlayer's settings.
//!
//! Two rules govern everything here:
//!
//! 1. **Never emit a setting the store would refuse.** Every candidate goes
//!    through [`crate::settings::schema::is_known`] and
//!    [`crate::settings::schema::validate`]; a key that is unknown, or a value
//!    that does not fit its kind, lands in the report as unmapped instead.
//! 2. **Never set an mpv option.** Only the sparse schema is written. The
//!    legacy video driver, GL output and display-server keys are ignored and
//!    counted, so an import can never feed libmpv a driver setting from another
//!    platform (SPEC §6.8).
//!
//! The keymap is not mapped here: it is handed over as the raw legacy shape for
//! `src/features/settingsImport/qtKeymap.ts`, which owns the one
//! `toNshKeystroke` implementation (Qt portable text → NSH keystrokes) and the
//! action-name validation.
//!
//! Categories of ignored keys (counted in the summary):
//!
//! - video driver, GL/mpv output and display server (macOS has neither);
//! - VLC, streaming (yt-dlp/streamlink), network/proxy and browser cookies
//!   (deferred scope, SPEC §1);
//! - SponsorBlock (feature absent);
//! - tray, taskbar and other Windows/Linux-only flags;
//! - update checks, caches, logs and `internal/*` state.
//!
//! Settings that are paths into the GridPlayer world (`last_playlist`,
//! `screenshots/dir`, `player/grid_templates`) are reported unmapped: importing
//! a GridPlayer path into NativePlayer would point at a file this app never
//! opened. The legacy **recent lists** are a category of their own rather than
//! unmapped: upstream's `_save_list` (`gridplayer/settings.py:744-753`) writes
//! them as a group of indexed child keys (`[recent_list_playlists]` `0=…`,
//! `1=…`, which the readers flatten to `recent_list_playlists/0`), and that is
//! the short list NativePlayer keeps for itself — nothing is lost by not
//! importing another app's, so the count says so instead of "no setting for
//! this key".

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::keymap_overrides;
use crate::settings::schema::{self, Kind};

/// The language settings this build ships (`locales/`, `src/features/settings/i18n.ts`).
///
/// Upstream stores a language code such as `en_US` or `zh_CN`. A code with no
/// bundled translation is imported as `en_US`, and the plan warns about it; no
/// locale file is added here (that is issue #28).
pub const SUPPORTED_LANGUAGES: &[&str] = &["system", "en_US", "zh_CN"];

/// Where the legacy settings came from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceInfo {
    /// The file the user chose (or the discovered candidate).
    pub path: String,
    /// `ini` or `plist`.
    pub kind: &'static str,
    /// The discovery origin, or `"chosen file"` for a manual pick.
    pub origin: &'static str,
}

/// One group of ignored keys, by category.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgnoredCategory {
    /// The English category name the summary shows.
    pub category: String,
    /// Its keys, sorted.
    pub keys: Vec<String>,
}

/// One legacy key that has no place in this build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnmappedKey {
    /// The legacy `group/key`.
    pub key: String,
    /// Why it was not imported (English, shown in the expandable list).
    pub reason: String,
}

/// Everything the import would do, computed before anything is written.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImportPlan {
    /// Where it came from.
    pub source: SourceInfo,
    /// How many `group/key` entries the file held.
    pub parsed_entries: usize,
    /// How many were left after the legacy migrations.
    pub migrated_entries: usize,
    /// The validated sparse settings patch.
    pub settings: BTreeMap<String, Value>,
    /// The raw legacy keymap overrides (`action name → Qt shortcuts`).
    pub legacy_keymap: BTreeMap<String, Value>,
    /// The ignored keys, grouped by category, categories sorted.
    pub ignored: Vec<IgnoredCategory>,
    /// The unmapped keys, sorted.
    pub unmapped: Vec<UnmappedKey>,
    /// Values the readers could not decode (`key=reason`).
    pub skipped_values: Vec<String>,
    /// Migration and mapping warnings.
    pub warnings: Vec<String>,
}

impl ImportPlan {
    /// The plan as the JSON envelope the bridge answers.
    pub fn to_json(&self) -> Value {
        json!({
            "ok": true,
            "source": {
                "path": self.source.path,
                "kind": self.source.kind,
                "origin": self.source.origin,
            },
            "parsedEntries": self.parsed_entries,
            "migratedEntries": self.migrated_entries,
            "settings": self.settings,
            "settingsImported": self.settings.len(),
            "legacyKeymap": self.legacy_keymap,
            "keymapNames": self.legacy_keymap.keys().collect::<Vec<_>>(),
            "ignored": self.ignored.iter().map(|group| json!({
                "category": group.category,
                "count": group.keys.len(),
                "keys": group.keys,
            })).collect::<Vec<_>>(),
            "ignoredCount": self.ignored.iter().map(|group| group.keys.len()).sum::<usize>(),
            "unmapped": self.unmapped.iter().map(|entry| json!({
                "key": entry.key,
                "reason": entry.reason,
            })).collect::<Vec<_>>(),
            "unmappedCount": self.unmapped.len(),
            "skippedValues": self.skipped_values,
            "warnings": self.warnings,
        })
    }
}

/// Build the plan from a migrated legacy map.
pub fn build_plan(
    entries: &BTreeMap<String, Value>,
    source: SourceInfo,
    parsed_entries: usize,
    skipped_values: Vec<String>,
    warnings: Vec<String>,
) -> ImportPlan {
    let mut plan = ImportPlan {
        source,
        parsed_entries,
        migrated_entries: entries.len(),
        skipped_values,
        warnings,
        ..ImportPlan::default()
    };

    let mut ignored: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();

    for (key, value) in entries {
        if key == "player/keymap" {
            match keymap_overrides(value) {
                Some(overrides) => plan.legacy_keymap = overrides,
                None => plan.unmapped.push(UnmappedKey {
                    key: key.clone(),
                    reason: "the keymap overrides are not a JSON object".to_owned(),
                }),
            }
            continue;
        }

        if let Some(category) = ignore_category(key) {
            ignored.entry(category).or_default().push(key.clone());
            continue;
        }

        if let Some(reason) = not_portable(key) {
            plan.unmapped.push(UnmappedKey {
                key: key.clone(),
                reason: reason.to_owned(),
            });
            continue;
        }

        let Some(kind) = schema::kind(key) else {
            plan.unmapped.push(UnmappedKey {
                key: key.clone(),
                reason: "no NativePlayer setting for this GridPlayer key".to_owned(),
            });
            continue;
        };

        let mapped = if key == "player/language" {
            map_language(value, &mut plan.warnings)
        } else {
            coerce(key, kind, value)
        };

        match mapped {
            Ok(mapped_value) => match schema::validate(key, &mapped_value) {
                Ok(()) => {
                    plan.settings.insert(key.clone(), mapped_value);
                }
                Err(reason) => plan.unmapped.push(UnmappedKey {
                    key: key.clone(),
                    reason,
                }),
            },
            Err(reason) => plan.unmapped.push(UnmappedKey {
                key: key.clone(),
                reason,
            }),
        }
    }

    plan.ignored = ignored
        .into_iter()
        .map(|(category, mut keys)| {
            keys.sort();
            IgnoredCategory {
                category: category.to_owned(),
                keys,
            }
        })
        .collect();
    plan.unmapped.sort_by(|left, right| left.key.cmp(&right.key));
    plan.warnings.sort();
    plan.warnings.dedup();

    plan
}

/// The category a legacy key is deliberately ignored under, if any.
fn ignore_category(key: &str) -> Option<&'static str> {
    let specific = [
        ("player/video_driver", "video driver and GL/mpv output"),
        ("player/video_driver_players", "video driver and GL/mpv output"),
        ("player/mpv_", "video driver and GL/mpv output"),
        ("player/display_server", "display server (Wayland/X11)"),
        ("player/vlc_options", "VLC"),
        ("misc/vlc_options", "VLC"),
        ("player/tray_icon", "tray and taskbar (Windows/Linux)"),
        ("player/minimize_to_tray", "tray and taskbar (Windows/Linux)"),
        ("player/close_to_tray", "tray and taskbar (Windows/Linux)"),
        ("player/hide_taskbar", "tray and taskbar (Windows/Linux)"),
        ("player/tray_stop_video", "tray and taskbar (Windows/Linux)"),
        ("player/tray_note_shown", "tray and taskbar (Windows/Linux)"),
        ("player/one_instance", "tray and taskbar (Windows/Linux)"),
        ("player/media_keys_background", "unsupported platform feature"),
        ("player/update_check", "update checks"),
        ("player/update_last_check", "update checks"),
        ("player/update_skipped", "update checks"),
        ("player/update_check_dev", "update checks"),
        ("player/update_check_interval", "update checks"),
        ("video_defaults/stream_quality", "streaming (yt-dlp/streamlink)"),
        ("video_defaults/quality_adapt_delay", "streaming (yt-dlp/streamlink)"),
        ("video_defaults/network_retry_mode", "network and proxy"),
        ("video_defaults/network_retry_times", "network and proxy"),
    ];

    if let Some((_, category)) = specific.iter().find(|(prefix, _)| key.starts_with(prefix)) {
        return Some(category);
    }

    for (prefix, category) in [
        ("network/", "network and proxy"),
        ("cookies/", "browser cookies"),
        ("streaming/", "streaming (yt-dlp/streamlink)"),
        ("sponsorblock/", "SponsorBlock"),
        ("internal/", "internal state"),
        ("logging/", "logging"),
        ("cache/", "caches"),
        // Both the section itself and its indexed children
        // (`recent_list_playlists/0`, `recent_list_videos/3`).
        ("recent_list_", "recent lists (NativePlayer keeps its own)"),
    ] {
        if key.starts_with(prefix) {
            return Some(category);
        }
    }

    None
}

/// A setting that is a path into the GridPlayer world, or a structure this
/// build does not import. The recent lists are **not** here: they are reported
/// as an ignored category (`ignore_category`), because their indexed child keys
/// (`recent_list_playlists/0`) would otherwise each land in the unmapped list
/// with a misleading "no setting for this key" reason (review L3).
fn not_portable(key: &str) -> Option<&'static str> {
    Some(match key {
        "last_playlist" => "a GridPlayer playlist path",
        "screenshots/dir" => "a folder path from GridPlayer",
        "player/grid_templates" => "GridPlayer grid templates are not imported",
        _ => return None,
    })
}

/// One value in the shape its schema kind needs, or why it cannot be.
fn coerce(key: &str, kind: &Kind, value: &Value) -> Result<Value, String> {
    match kind {
        Kind::Bool => coerce_bool(value),
        Kind::Int { .. } => {
            if key == "video_defaults/subtitle_size"
                && let Ok(scale) = coerce_float(value)
                && (0.0..10.0).contains(&scale)
            {
                // Upstream 0.6.0 stored the subtitle size as a scale (1.2);
                // today it is a percentage (120). Only a value below 10 can be
                // that old scale (the default is 100).
                return Ok(Value::from((scale * 100.0).round() as i64));
            }

            coerce_int(value).map(Value::from)
        }
        Kind::Float { .. } => coerce_float(value).map(Value::from),
        Kind::Enum(_) => match value {
            Value::String(text) => Ok(Value::from(text.clone())),
            _ => Err("not one of the accepted words".to_owned()),
        },
        Kind::IntChoice(_) => coerce_int(value).map(Value::from),
        Kind::Text => match value {
            Value::String(_) => Ok(value.clone()),
            _ => Err("not text".to_owned()),
        },
        Kind::TextArray => coerce_text_array(value),
        Kind::Array => coerce_array(value),
        Kind::Object | Kind::Keymap => coerce_object(value),
        // Only reachable if a future mapping stops ignoring the recent-list
        // keys first; the category above is what the summary shows today.
        Kind::RecentList => Err("NativePlayer keeps its own recent lists".to_owned()),
    }
}

fn coerce_bool(value: &Value) -> Result<Value, String> {
    match value {
        Value::Bool(_) => Ok(value.clone()),
        Value::Number(number) => match number.as_i64() {
            Some(0) => Ok(Value::from(false)),
            Some(1) => Ok(Value::from(true)),
            _ => Err("not a true/false value".to_owned()),
        },
        Value::String(text) => match text.trim() {
            "true" | "1" => Ok(Value::from(true)),
            "false" | "0" | "" => Ok(Value::from(false)),
            _ => Err("not a true/false value".to_owned()),
        },
        _ => Err("not a true/false value".to_owned()),
    }
}

fn coerce_int(value: &Value) -> Result<i64, String> {
    let number = match value {
        Value::Number(number) => number.as_f64().ok_or_else(|| "not a number".to_owned())?,
        Value::String(text) => text
            .trim()
            .parse::<f64>()
            .map_err(|_| "not a whole number".to_owned())?,
        _ => return Err("not a whole number".to_owned()),
    };

    if number.fract() != 0.0 || !number.is_finite() {
        return Err(format!("{number} is not a whole number"));
    }

    if number < i64::MIN as f64 || number > i64::MAX as f64 {
        return Err(format!("{number} is out of range"));
    }

    Ok(number as i64)
}

fn coerce_float(value: &Value) -> Result<f64, String> {
    let number = match value {
        Value::Number(number) => number.as_f64().ok_or_else(|| "not a number".to_owned())?,
        Value::String(text) => text
            .trim()
            .parse::<f64>()
            .map_err(|_| "not a number".to_owned())?,
        _ => return Err("not a number".to_owned()),
    };

    if !number.is_finite() {
        return Err("not a finite number".to_owned());
    }

    Ok(number)
}

fn coerce_text_array(value: &Value) -> Result<Value, String> {
    match value {
        Value::Array(items) if items.iter().all(Value::is_string) => Ok(value.clone()),
        Value::String(text) => {
            if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(text)
                && items.iter().all(Value::is_string)
            {
                return Ok(Value::Array(items));
            }

            Ok(Value::Array(
                text.split(',')
                    .map(|item| Value::from(item.trim().to_owned()))
                    .filter(|item| item.as_str() != Some(""))
                    .collect(),
            ))
        }
        _ => Err("not a list of strings".to_owned()),
    }
}

fn coerce_array(value: &Value) -> Result<Value, String> {
    match value {
        Value::Array(_) => Ok(value.clone()),
        Value::String(text) => serde_json::from_str::<Value>(text)
            .ok()
            .filter(Value::is_array)
            .ok_or_else(|| "not an array".to_owned()),
        _ => Err("not an array".to_owned()),
    }
}

fn coerce_object(value: &Value) -> Result<Value, String> {
    match value {
        Value::Object(_) => Ok(value.clone()),
        Value::String(text) => serde_json::from_str::<Value>(text)
            .ok()
            .filter(Value::is_object)
            .ok_or_else(|| "not a JSON object".to_owned()),
        _ => Err("not a JSON object".to_owned()),
    }
}

/// Map the legacy language code to one this build ships, warning when it falls
/// back to English.
fn map_language(value: &Value, warnings: &mut Vec<String>) -> Result<Value, String> {
    let Value::String(text) = value else {
        return Err("not a language code".to_owned());
    };

    let code = text.trim();

    if code.is_empty() || code == "system" {
        return Ok(Value::from("system"));
    }

    if SUPPORTED_LANGUAGES.contains(&code) {
        return Ok(Value::from(code));
    }

    let normalised = code.replace('-', "_");
    let mapped = if normalised.starts_with("en") {
        "en_US"
    } else if normalised == "zh" || normalised.starts_with("zh_CN") {
        "zh_CN"
    } else {
        warnings.push(format!(
            "the GridPlayer language `{code}` has no bundled translation; English is used"
        ));
        "en_US"
    };

    Ok(Value::from(mapped))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan_of(input: Value) -> ImportPlan {
        let entries: BTreeMap<String, Value> = serde_json::from_value(input).expect("an object");
        build_plan(
            &entries,
            SourceInfo {
                path: "/tmp/settings.ini".to_owned(),
                kind: "ini",
                origin: "test",
            },
            entries.len(),
            Vec::new(),
            Vec::new(),
        )
    }

    #[test]
    fn imports_valid_settings_and_reports_the_rest() {
        let plan = plan_of(json!({
            "playlist/grid_rows": "4",
            "playlist/overlay_show": "never",
            "playlist/overlay_marks_shown": ["paused", "loud"],
            "playlist/overlay_timeout": "5",
            "video_defaults/rate": "1.5",
            "video_defaults/volume_max": "150",
            "video_defaults/subtitle_bold": "true",
            "player/color_scheme": "dark",
            "network/proxy_mode": "system",
            "player/video_driver": "mpv_hw",
            "player/update_check": "true",
            "playlist/unknown_future_key": "x",
            "last_playlist": "/tmp/old.gpls",
        }));

        assert_eq!(
            plan.settings,
            BTreeMap::from([
                ("playlist/grid_rows".to_owned(), json!(4)),
                ("playlist/overlay_show".to_owned(), json!("never")),
                ("playlist/overlay_marks_shown".to_owned(), json!(["paused", "loud"])),
                ("playlist/overlay_timeout".to_owned(), json!(5)),
                ("video_defaults/rate".to_owned(), json!(1.5)),
                ("video_defaults/volume_max".to_owned(), json!(150)),
                ("video_defaults/subtitle_bold".to_owned(), json!(true)),
                ("player/color_scheme".to_owned(), json!("dark")),
            ])
        );

        let categories: Vec<&str> = plan.ignored.iter().map(|group| group.category.as_str()).collect();
        assert!(categories.contains(&"network and proxy"));
        assert!(categories.contains(&"video driver and GL/mpv output"));
        assert!(categories.contains(&"update checks"));
        assert!(!plan.settings.contains_key("network/proxy_mode"));

        let unmapped: Vec<&str> = plan.unmapped.iter().map(|entry| entry.key.as_str()).collect();
        assert_eq!(unmapped, vec!["last_playlist", "playlist/unknown_future_key"]);
    }

    #[test]
    fn out_of_range_values_are_unmapped_not_written() {
        let plan = plan_of(json!({
            "playlist/grid_rows": "99",
            "video_defaults/volume_max": "125",
            "playlist/overlay_show": "sometimes",
        }));

        assert!(plan.settings.is_empty());
        assert_eq!(plan.unmapped.len(), 3);
        assert!(plan.unmapped.iter().all(|entry| entry.reason.contains("must be")));
    }

    #[test]
    fn the_old_subtitle_scale_becomes_a_percentage() {
        let plan = plan_of(json!({"video_defaults/subtitle_size": "1.2"}));
        assert_eq!(plan.settings["video_defaults/subtitle_size"], json!(120));

        let plan = plan_of(json!({"video_defaults/subtitle_size": "120"}));
        assert_eq!(plan.settings["video_defaults/subtitle_size"], json!(120));
    }

    #[test]
    fn the_legacy_keymap_is_handed_over_raw() {
        let plan = plan_of(json!({
            "player/keymap": {"Play / Pause": ["Ctrl+Space"], "Unknown": "x"},
        }));

        assert!(plan.settings.is_empty());
        assert_eq!(
            plan.legacy_keymap,
            BTreeMap::from([
                ("Play / Pause".to_owned(), json!(["Ctrl+Space"])),
                ("Unknown".to_owned(), json!("x")),
            ])
        );
    }

    #[test]
    fn languages_map_to_a_shipped_locale_with_a_warning() {
        let plan = plan_of(json!({"player/language": "fr_FR"}));
        assert_eq!(plan.settings["player/language"], json!("en_US"));
        assert!(plan.warnings[0].contains("fr_FR"));

        let plan = plan_of(json!({"player/language": "zh_CN"}));
        assert_eq!(plan.settings["player/language"], json!("zh_CN"));

        let plan = plan_of(json!({"player/language": "en_GB"}));
        assert_eq!(plan.settings["player/language"], json!("en_US"));
        assert!(plan.warnings.is_empty());
    }

    #[test]
    fn recent_list_child_keys_are_kept_locally_not_unmapped() {
        // Upstream `_save_list` writes `[recent_list_playlists]` with indexed
        // children, so the reader yields `recent_list_playlists/0` (L3).
        let plan = plan_of(json!({
            "recent_list_playlists/0": "/tmp/a.gpls",
            "recent_list_playlists/1": "/tmp/b.gpls",
            "recent_list_videos/0": "/tmp/a.mkv",
            "recent_list_videos": "[]",
            "playlist/grid_rows": "2",
        }));

        assert_eq!(plan.settings.len(), 1);
        assert!(plan.unmapped.is_empty(), "{:?}", plan.unmapped);
        assert_eq!(plan.ignored.len(), 1);
        assert_eq!(plan.ignored[0].category, "recent lists (NativePlayer keeps its own)");
        assert_eq!(
            plan.ignored[0].keys,
            vec![
                "recent_list_playlists/0",
                "recent_list_playlists/1",
                "recent_list_videos",
                "recent_list_videos/0",
            ]
        );
    }

    #[test]
    fn the_plan_json_counts_every_bucket() {
        let plan = plan_of(json!({
            "playlist/grid_rows": "2",
            "network/timeout": "5",
            "last_playlist": "/tmp/a.gpls",
            "player/keymap": {"Play / Pause": ["Ctrl+Space"]},
        }));
        let json = plan.to_json();

        assert_eq!(json["settingsImported"], json!(1));
        assert_eq!(json["ignoredCount"], json!(1));
        assert_eq!(json["unmappedCount"], json!(1));
        assert_eq!(json["keymapNames"], json!(["Play / Pause"]));
        assert_eq!(json["source"]["kind"], json!("ini"));
        assert_eq!(json["ok"], json!(true));
    }
}
