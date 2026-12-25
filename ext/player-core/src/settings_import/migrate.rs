//! Upstream GridPlayer's legacy settings migrations, ported statement for
//! statement from `gridplayer/settings.py:433-646` (commit `0d39520`).
//!
//! These run on the **flat `QSettings` map** (`group/key`), before anything is
//! mapped to a NativePlayer setting, so the 214-case golden oracle
//! (`tests/fixtures/settings/legacy_settings_oracle.json`) can compare the
//! migrated map directly. The six migrations are:
//!
//! 1. the one-time `renames` table (18 keys) plus the removed opaque overlay;
//! 2. Disable overlay / Hide overlay after timeout → Show overlay;
//! 3. `track_changes` → the `unsaved_changes` enum;
//! 4. `video_defaults/paused` → `initial_state`;
//! 5. `video_defaults/repeat` → `end_action` (and normalizing its old aliases);
//! 6. the mouse drag triggers → keymap gesture entries, then
//!    `video_defaults/aspect` → `cell_view_mode` plus its renamed shortcuts.
//!
//! Upstream's seventh migration, `_migrate_resolver_patterns`, is streaming-only
//! and outside NativePlayer's local scope (SPEC §6.8): the keys are left as
//! they are and the mapping layer reports them as ignored under "streaming".
//!
//! # Deviations, both documented in ADR `0017`
//!
//! - A `player/keymap` value that is not a JSON object is left untouched (with
//!   a warning) instead of being replaced by `{}`: destroying the user's
//!   unreadable shortcuts would lose data the import cannot restore.
//! - The overlay migration reads booleans with the golden oracle's Qt-bool rule
//!   (see [`super::qt::qt_bool`]).

use std::collections::BTreeMap;

use serde_json::Value;

use super::qt::{python_str_lower, qt_bool};
use crate::playlist::migrate::overlay_from_legacy;

/// `_migrate_legacy_keys`'s `renames` table, in upstream's order.
pub const RENAMES: &[(&str, &str)] = &[
    ("playlist/disable_click_pause", "playlist/disable_mouse_click_events"),
    ("playlist/disable_wheel_seek", "playlist/disable_mouse_wheel_events"),
    ("player/pause_background_videos", "playlist/pause_background_videos"),
    ("player/pause_minimized", "playlist/pause_minimized"),
    ("player/show_overlay_border", "playlist/show_overlay_border"),
    ("misc/overlay_hide", "playlist/overlay_hide_on_timeout"),
    ("misc/overlay_timeout", "playlist/overlay_timeout"),
    ("subtitles/font", "video_defaults/subtitle_font"),
    ("subtitles/size_scale", "video_defaults/subtitle_size"),
    ("subtitles/color", "video_defaults/subtitle_color"),
    ("subtitles/bold", "video_defaults/subtitle_bold"),
    ("subtitles/margin", "video_defaults/subtitle_margin"),
    ("subtitles/outline", "video_defaults/subtitle_outline"),
    ("subtitles/outline_color", "video_defaults/subtitle_outline_color"),
    ("subtitles/shadow", "video_defaults/subtitle_shadow"),
    ("subtitles/shadow_color", "video_defaults/subtitle_shadow_color"),
    ("subtitles/background", "video_defaults/subtitle_background"),
    ("subtitles/background_color", "video_defaults/subtitle_background_color"),
];

/// `LEGACY_VIEW_MODES` (`params/static.py`): old Aspect words → view modes.
const LEGACY_VIEW_MODES: &[(&str, &str)] =
    &[("fit", "fill"), ("none", "fit"), ("stretch", "stretch")];

/// `_migrate_repeat_to_end_action`'s aliases.
const REPEAT_ALIASES: &[(&str, &str)] = &[
    ("none", "stop"),
    ("single_file", "loop_file"),
    ("dir", "next_file"),
    ("dir_shuffle", "shuffle_file"),
];

/// The drag buttons each mouse-trigger value becomes.
const DRAGS: &[(&str, &str)] = &[
    ("middle", "Middle-Drag"),
    ("ctrl", "Ctrl+Drag"),
    ("shift", "Shift+Drag"),
    ("alt", "Alt+Drag"),
];

/// The held key each drop-modifier value becomes.
const HOLDS: &[(&str, &str)] = &[
    ("shift", "Hold Shift"),
    ("ctrl", "Hold Ctrl"),
    ("alt", "Hold Alt"),
];

/// `(old key, gesture id, old default, table)` for the three moved triggers.
const MOUSE_TRIGGERS: &[(&str, &str, &str, &[(&str, &str)])] = &[
    ("player/pan_trigger", "gesture:pan", "middle", DRAGS),
    ("player/zoom_select_trigger", "gesture:zoom_select", "none", DRAGS),
    ("playlist/drop_modifier", "gesture:drop_switch", "shift", HOLDS),
];

/// Where the keymap overrides came from, so they are written back in the same
/// storage form (Qt stores them as one JSON string; an already-decoded map is
/// an object).
#[derive(Debug, Clone, Copy, PartialEq)]
enum KeymapForm {
    Absent,
    Object,
    JsonString,
}

/// Run every upstream legacy migration on `entries`, answering warnings.
///
/// The function is idempotent, like upstream's: a second run changes nothing
/// (all 214 oracle cases assert it).
pub fn migrate(entries: &mut BTreeMap<String, Value>) -> Vec<String> {
    let mut warnings = Vec::new();

    migrate_renames(entries);
    migrate_overlay_show(entries);
    migrate_track_changes(entries);
    migrate_paused_to_initial_state(entries);
    migrate_repeat_to_end_action(entries);
    migrate_mouse_triggers(entries, &mut warnings);
    migrate_aspect_to_cell_view_mode(entries, &mut warnings);

    warnings
}

/// The `renames` table and the opaque overlay, which has no successor.
fn migrate_renames(entries: &mut BTreeMap<String, Value>) {
    for (old_key, new_key) in RENAMES {
        if !entries.contains_key(*old_key) {
            continue;
        }

        if !entries.contains_key(*new_key) {
            let value = entries.get(*old_key).cloned().unwrap_or(Value::Null);
            entries.insert((*new_key).to_owned(), value);
        }

        entries.remove(*old_key);
    }

    entries.remove("internal/opaque_hw_overlay");
}

/// `_migrate_overlay_show`: `disable_overlay` + `overlay_hide_on_timeout` →
/// `overlay_show` (and `show_overlay_border` when it was disabled).
fn migrate_overlay_show(entries: &mut BTreeMap<String, Value>) {
    let is_disabled = qt_bool(entries.get("playlist/disable_overlay"));
    let is_hidden_on_timeout = qt_bool(entries.get("playlist/overlay_hide_on_timeout"));

    if !entries.contains_key("playlist/overlay_show") {
        let disabled = is_disabled.map_or(Value::Null, Value::Bool);
        let hidden = is_hidden_on_timeout.map_or(Value::Null, Value::Bool);

        for (name, value) in overlay_from_legacy(&disabled, &hidden) {
            entries
                .entry(format!("playlist/{name}"))
                .or_insert(value);
        }
    }

    entries.remove("playlist/disable_overlay");
    entries.remove("playlist/overlay_hide_on_timeout");
}

/// `_migrate_track_changes_flag`.
fn migrate_track_changes(entries: &mut BTreeMap<String, Value>) {
    let Some(legacy) = entries.get("playlist/track_changes") else {
        return;
    };

    // `str(value).lower() == "false"` → discard, anything else → ask.
    let mode = match python_str_lower(legacy) {
        Some(text) if text == "false" => "discard",
        _ => "ask",
    };

    if !entries.contains_key("playlist/unsaved_changes") {
        entries.insert("playlist/unsaved_changes".to_owned(), Value::from(mode));
    }

    entries.remove("playlist/track_changes");
}

/// `_migrate_paused_to_initial_state`.
fn migrate_paused_to_initial_state(entries: &mut BTreeMap<String, Value>) {
    let Some(legacy) = entries.get("video_defaults/paused") else {
        return;
    };

    let state = match python_str_lower(legacy).as_deref() {
        Some("true") | Some("1") => "paused",
        _ => "playing",
    };

    if !entries.contains_key("video_defaults/initial_state") {
        entries.insert("video_defaults/initial_state".to_owned(), Value::from(state));
    }

    entries.remove("video_defaults/paused");
}

/// `_migrate_repeat_to_end_action`, including its normalization of an end
/// action that already holds an old alias.
fn migrate_repeat_to_end_action(entries: &mut BTreeMap<String, Value>) {
    if let Some(repeat) = entries.get("video_defaults/repeat") {
        if !entries.contains_key("video_defaults/end_action") {
            let mapped = repeat
                .as_str()
                .and_then(|text| REPEAT_ALIASES.iter().find(|(old, _)| *old == text))
                .map_or_else(|| repeat.clone(), |(_, new)| Value::from(*new));

            entries.insert("video_defaults/end_action".to_owned(), mapped);
        }

        entries.remove("video_defaults/repeat");
    }

    let Some(current) = entries.get("video_defaults/end_action").and_then(Value::as_str) else {
        return;
    };

    if let Some((_, new)) = REPEAT_ALIASES.iter().find(|(old, _)| *old == current) {
        entries.insert("video_defaults/end_action".to_owned(), Value::from(*new));
    }
}

/// The current keymap overrides and their storage form.
fn read_keymap(entries: &BTreeMap<String, Value>) -> (Option<BTreeMap<String, Value>>, KeymapForm) {
    match entries.get("player/keymap") {
        None => (Some(BTreeMap::new()), KeymapForm::Absent),
        Some(Value::Object(_)) => (super::keymap_overrides(&entries["player/keymap"]), KeymapForm::Object),
        Some(Value::String(text)) => {
            match serde_json::from_str::<Value>(text).ok().as_ref().and_then(super::keymap_overrides) {
                Some(map) => (Some(map), KeymapForm::JsonString),
                None => (None, KeymapForm::JsonString),
            }
        }
        Some(_) => (None, KeymapForm::Object),
    }
}

/// Write the overrides back in the form they were stored in.
fn write_keymap(
    entries: &mut BTreeMap<String, Value>,
    overrides: &BTreeMap<String, Value>,
    form: KeymapForm,
) {
    let object = Value::Object(overrides.iter().map(|(k, v)| (k.clone(), v.clone())).collect());

    let stored = match form {
        KeymapForm::JsonString => Value::String(object.to_string()),
        KeymapForm::Absent | KeymapForm::Object => object,
    };

    entries.insert("player/keymap".to_owned(), stored);
}

/// `_migrate_mouse_triggers`: the three old trigger lists become keymap
/// gestures. Upstream writes the keymap back even when no override is added
/// (`pan_trigger=middle` leaves `{}`), which the oracle pins.
fn migrate_mouse_triggers(entries: &mut BTreeMap<String, Value>, warnings: &mut Vec<String>) {
    if !MOUSE_TRIGGERS.iter().any(|(key, ..)| entries.contains_key(*key)) {
        return;
    }

    let (overrides, form) = read_keymap(entries);
    let Some(mut overrides) = overrides else {
        warnings.push(
            "player/keymap is not readable JSON; the old mouse triggers were removed and no gesture was added"
                .to_owned(),
        );
        for (key, ..) in MOUSE_TRIGGERS {
            entries.remove(*key);
        }
        return;
    };

    for (old_key, gesture_id, old_default, table) in MOUSE_TRIGGERS {
        let Some(value) = entries.get(*old_key) else {
            continue;
        };

        let text = python_str_lower(value).unwrap_or_default();
        if text != *old_default && !overrides.contains_key(*gesture_id) {
            let gestures = table
                .iter()
                .find(|(old, _)| *old == text)
                .map(|(_, new)| vec![Value::from(*new)])
                .unwrap_or_default();

            overrides.insert((*gesture_id).to_owned(), Value::Array(gestures));
        }

        entries.remove(*old_key);
    }

    write_keymap(entries, &overrides, form);
}

/// `_migrate_aspect_to_cell_view_mode` and the matching shortcut renames.
fn migrate_aspect_to_cell_view_mode(entries: &mut BTreeMap<String, Value>, warnings: &mut Vec<String>) {
    let had_aspect = if let Some(aspect) = entries.get("video_defaults/aspect") {
        let text = python_str_lower(aspect).unwrap_or_default();

        if !entries.contains_key("video_defaults/cell_view_mode")
            && let Some((_, new)) = LEGACY_VIEW_MODES.iter().find(|(old, _)| *old == text)
        {
            entries.insert("video_defaults/cell_view_mode".to_owned(), Value::from(*new));
        }

        entries.remove("video_defaults/aspect");
        true
    } else {
        false
    };

    let actions = [
        ("Aspect Fit", "View Mode Fill"),
        ("Aspect None", "View Mode Fit"),
        ("Aspect Stretch", "View Mode Stretch"),
        ("Aspect Fit [ALL]", "View Mode Fill [ALL]"),
        ("Aspect None [ALL]", "View Mode Fit [ALL]"),
        ("Aspect Stretch [ALL]", "View Mode Stretch [ALL]"),
    ];

    let (overrides, form) = read_keymap(entries);
    let Some(mut overrides) = overrides else {
        if had_aspect {
            warnings.push(
                "player/keymap is not readable JSON; the old Aspect shortcuts were not renamed".to_owned(),
            );
        }
        return;
    };

    if !actions.iter().any(|(old, _)| overrides.contains_key(*old)) {
        return;
    }

    for (old_id, new_id) in actions {
        if let Some(shortcuts) = overrides.remove(old_id) {
            overrides.entry(new_id.to_owned()).or_insert(shortcuts);
        }
    }

    write_keymap(entries, &overrides, form);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn migrated(input: Value) -> Value {
        let mut entries: BTreeMap<String, Value> =
            serde_json::from_value(input).expect("an object");
        migrate(&mut entries);
        serde_json::to_value(entries).expect("an object")
    }

    #[test]
    fn renames_only_when_the_new_key_is_absent() {
        assert_eq!(
            migrated(json!({"playlist/disable_click_pause": "true"})),
            json!({"playlist/disable_mouse_click_events": "true"})
        );
        assert_eq!(
            migrated(json!({
                "subtitles/font": "old",
                "video_defaults/subtitle_font": "new"
            })),
            json!({"video_defaults/subtitle_font": "new"})
        );
    }

    #[test]
    fn overlay_migration_matches_upstream_rules() {
        assert_eq!(
            migrated(json!({"playlist/disable_overlay": true})),
            json!({"playlist/overlay_show": "never", "playlist/show_overlay_border": false})
        );
        assert_eq!(
            migrated(json!({"playlist/disable_overlay": false, "playlist/overlay_hide_on_timeout": false})),
            json!({"playlist/overlay_show": "always"})
        );
        assert_eq!(
            migrated(json!({"playlist/disable_overlay": false, "playlist/overlay_hide_on_timeout": true})),
            json!({})
        );
    }

    #[test]
    fn track_changes_and_paused_use_python_str_semantics() {
        assert_eq!(
            migrated(json!({"playlist/track_changes": 0})),
            json!({"playlist/unsaved_changes": "ask"})
        );
        assert_eq!(
            migrated(json!({"playlist/track_changes": false})),
            json!({"playlist/unsaved_changes": "discard"})
        );
        assert_eq!(
            migrated(json!({"video_defaults/paused": "0"})),
            json!({"video_defaults/initial_state": "playing"})
        );
        assert_eq!(
            migrated(json!({"video_defaults/paused": "1"})),
            json!({"video_defaults/initial_state": "paused"})
        );
    }

    #[test]
    fn repeat_aliases_are_normalized_even_when_the_new_key_existed() {
        assert_eq!(
            migrated(json!({"video_defaults/end_action": "single_file"})),
            json!({"video_defaults/end_action": "loop_file"})
        );
    }

    #[test]
    fn mouse_triggers_move_to_keymap_and_write_it_back() {
        assert_eq!(
            migrated(json!({"player/pan_trigger": "ctrl"})),
            json!({"player/keymap": {"gesture:pan": ["Ctrl+Drag"]}})
        );
        // The old default is left to the keymap's own, but `{}` is written.
        assert_eq!(
            migrated(json!({"player/pan_trigger": "middle"})),
            json!({"player/keymap": {}})
        );
        assert_eq!(
            migrated(json!({"playlist/drop_modifier": "none"})),
            json!({"player/keymap": {"gesture:drop_switch": []}})
        );
    }

    #[test]
    fn aspect_shortcut_renames_keep_the_new_entry_when_it_exists() {
        assert_eq!(
            migrated(json!({
                "video_defaults/aspect": "fit",
                "player/keymap": {
                    "Aspect Fit": ["Alt+F"],
                    "View Mode Fill": ["Ctrl+F"]
                }
            })),
            json!({
                "video_defaults/cell_view_mode": "fill",
                "player/keymap": {"View Mode Fill": ["Ctrl+F"]}
            })
        );
    }

    #[test]
    fn a_json_string_keymap_stays_a_json_string() {
        assert_eq!(
            migrated(json!({
                "player/pan_trigger": "shift",
                "player/keymap": "{\"Hold Shift\": [\"S\"]}"
            })),
            json!({
                "player/keymap": "{\"Hold Shift\":[\"S\"],\"gesture:pan\":[\"Shift+Drag\"]}"
            })
        );
    }

    #[test]
    fn a_corrupt_keymap_is_left_alone_with_a_warning() {
        let mut entries = BTreeMap::from([
            ("player/pan_trigger".to_owned(), json!("ctrl")),
            ("player/keymap".to_owned(), json!("not json")),
        ]);

        let warnings = migrate(&mut entries);

        assert_eq!(entries["player/keymap"], json!("not json"));
        assert!(!entries.contains_key("player/pan_trigger"));
        assert!(warnings.iter().any(|line| line.contains("not readable JSON")));
    }
}
