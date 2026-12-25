//! The global settings table the `.gpls` codec resolves defaults from.
//!
//! Upstream `Video` fields declare `session_field("video_defaults/<key>")`,
//! which is a click-through to `Settings().get(...)` — the global defaults in
//! `gridplayer/settings.py` `_default_settings` unless the user changed one.
//! `Playlist.parse` builds its videos **before** the playlist's own
//! `video_defaults` are installed into `PlaylistSettings` (SPEC §6.4, oracle
//! case `video_defaults_inheritance`), so at parse time every default is a
//! global one. That is why this table alone answers "what is a video's `rate`
//! when the entry omits it" — `1.0`, never the playlist's `1.75`.
//!
//! Values are the exact `_default_settings` values, verified against
//! `tests/fixtures/parity/settings_defaults_table.json` (217 keys, exported
//! from real upstream `Settings().get_all()`); the test below walks this table
//! and fails on any drift. Enum values are their `.value` strings.
//!
//! The keys are upstream's own setting names, not Rust field names: that is
//! what the app's settings store (P2.x, #24) and the `.gpls` override maps
//! share, so there is exactly one spelling of `video_defaults/picture_time` in
//! the codebase.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde_json::Value;

/// Every `video_defaults/...` and `playlist/...` default, `(key, JSON value)`.
///
/// Player-, resolver- and keymap-scoped keys are not here: the playlist codec
/// never reads them.
const DEFAULTS: &[(&str, &str)] = &[
    ("playlist/add_mode", "\"cell_each\""),
    ("playlist/background", "\"theme\""),
    ("playlist/background_color", "\"#000000\""),
    ("playlist/background_title_bar_theme", "false"),
    ("playlist/bookmarks_shared", "true"),
    ("playlist/disable_mouse_click_events", "false"),
    ("playlist/disable_mouse_wheel_events", "false"),
    ("playlist/drop_action_external", "\"insert\""),
    ("playlist/drop_action_internal", "\"insert\""),
    ("playlist/folder_max_entries", "50000"),
    ("playlist/folder_skip_hidden", "true"),
    ("playlist/grid_cols", "3"),
    ("playlist/grid_crop", "0"),
    ("playlist/grid_fit", "true"),
    ("playlist/grid_line_snap", "true"),
    ("playlist/grid_link", "true"),
    ("playlist/grid_match_shapes", "true"),
    ("playlist/grid_mode", "\"auto_rows\""),
    ("playlist/grid_preallocate", "false"),
    ("playlist/grid_reorder", "false"),
    ("playlist/grid_rows", "3"),
    ("playlist/grid_size", "0"),
    ("playlist/list_get_info", "false"),
    ("playlist/list_thumbnails", "true"),
    ("playlist/list_update", "\"on_load\""),
    ("playlist/list_view", "\"titles\""),
    ("playlist/overlay_delay", "0.3"),
    ("playlist/overlay_delayed", "true"),
    ("playlist/overlay_fade", "true"),
    ("playlist/overlay_keep_pointed", "true"),
    ("playlist/overlay_line", "false"),
    ("playlist/overlay_marks", "false"),
    (
        "playlist/overlay_marks_shown",
        "[\"paused\",\"sound_on\",\"loud\",\"zoomed\",\"sync_offset\"]",
    ),
    ("playlist/overlay_on_keys", "true"),
    ("playlist/overlay_on_load", "false"),
    ("playlist/overlay_opacity", "70"),
    (
        "playlist/overlay_parts",
        "[\"title\",\"list_place\",\"size\",\"parameters\",\"close\",\"play_pause\",\"previous_next\",\"time\",\"seek_bar\",\"volume\"]",
    ),
    ("playlist/overlay_show", "\"pointer\""),
    ("playlist/overlay_timeout", "3"),
    ("playlist/pause_background_videos", "true"),
    ("playlist/pause_minimized", "true"),
    ("playlist/pause_sync", "false"),
    ("playlist/rate_sync", "false"),
    ("playlist/save_all_settings", "false"),
    ("playlist/save_paths_relative", "false"),
    ("playlist/save_position", "false"),
    ("playlist/save_state", "false"),
    ("playlist/save_window", "false"),
    ("playlist/seek_step_long", "30.0"),
    ("playlist/seek_step_medium", "15.0"),
    ("playlist/seek_step_short", "5.0"),
    ("playlist/seek_sync_mode", "\"disabled\""),
    ("playlist/show_grid_lines", "true"),
    ("playlist/show_overlay_border", "true"),
    ("playlist/shuffle_avoid_open", "false"),
    ("playlist/shuffle_on_load", "false"),
    ("playlist/single_mode_crop", "20"),
    ("playlist/single_mode_strip", "\"off\""),
    ("playlist/single_mode_strip_side", "\"auto\""),
    ("playlist/tile_animate", "true"),
    ("playlist/tile_ask_arrange", "true"),
    ("playlist/tile_auto_lock", "false"),
    ("playlist/tile_crop", "20"),
    ("playlist/tile_overlap", "\"off\""),
    ("playlist/tile_pull", "\"near\""),
    ("playlist/tile_resize", "\"fit\""),
    (
        "playlist/tile_snaps",
        "[\"tile_edges\",\"tile_middles\",\"window_edges\",\"window_middle\",\"old_place\",\"video_shape\"]",
    ),
    ("playlist/unsaved_changes", "\"ask\""),
    ("playlist/view_sync", "false"),
    ("playlist/warn_many_cells", "true"),
    ("playlist/zoom_proportional", "false"),
    ("playlist/zoom_step", "10"),
    ("video_defaults/anchor", "\"center\""),
    ("video_defaults/aspect_ratio", "\"\""),
    ("video_defaults/audio_languages", "\"\""),
    ("video_defaults/audio_levelling", "\"off\""),
    ("video_defaults/audio_mode", "\"unset\""),
    ("video_defaults/audio_track_mode", "\"default\""),
    ("video_defaults/auto_reload_timer", "0"),
    ("video_defaults/cell_view_mode", "\"fill\""),
    ("video_defaults/color", "\"#ffffff\""),
    ("video_defaults/crop", "[0,0,0,0]"),
    ("video_defaults/crop_ratio", "\"\""),
    ("video_defaults/deinterlace", "\"auto\""),
    ("video_defaults/deinterlace_mode", "\"auto\""),
    ("video_defaults/dir_recursive", "false"),
    ("video_defaults/end_action", "\"loop_file\""),
    ("video_defaults/equalizer", "\"off\""),
    ("video_defaults/external_audio_autodiscover", "false"),
    ("video_defaults/external_subtitle_autodiscover", "false"),
    ("video_defaults/folder_kinds", "\"same\""),
    ("video_defaults/initial_state", "\"playing\""),
    ("video_defaults/list_end_action", "\"start_over\""),
    ("video_defaults/list_fail_action", "\"play_next\""),
    ("video_defaults/list_fail_wait", "2"),
    ("video_defaults/muted", "true"),
    ("video_defaults/network_retry_mode", "\"times\""),
    ("video_defaults/network_retry_times", "3"),
    ("video_defaults/night_mode", "false"),
    ("video_defaults/picture_scaling", "\"smooth\""),
    ("video_defaults/picture_time", "5"),
    ("video_defaults/quality_adapt_delay", "15"),
    ("video_defaults/random_loop", "false"),
    ("video_defaults/rate", "1.0"),
    ("video_defaults/scale", "1.0"),
    ("video_defaults/shift_past_edges", "false"),
    ("video_defaults/stream_quality", "\"best\""),
    ("video_defaults/subtitle_background", "false"),
    ("video_defaults/subtitle_background_color", "\"#000000\""),
    ("video_defaults/subtitle_bold", "false"),
    ("video_defaults/subtitle_color", "\"#ffffff\""),
    ("video_defaults/subtitle_encoding", "\"\""),
    ("video_defaults/subtitle_font", "\"\""),
    ("video_defaults/subtitle_languages", "\"\""),
    ("video_defaults/subtitle_margin", "0"),
    ("video_defaults/subtitle_outline", "\"normal\""),
    ("video_defaults/subtitle_outline_color", "\"#000000\""),
    ("video_defaults/subtitle_shadow", "true"),
    ("video_defaults/subtitle_shadow_color", "\"#000000\""),
    ("video_defaults/subtitle_size", "100"),
    ("video_defaults/subtitle_track_mode", "\"disabled\""),
    ("video_defaults/transform", "\"none\""),
    ("video_defaults/volume", "1.0"),
    ("video_defaults/volume_max", "100"),
    ("video_defaults/zoom_to_cursor", "false"),
];

/// The `.gpls` codec's view of the global settings: one lookup table, with
/// optional app-level overrides layered on top.
///
/// `#15` (settings store) can hand over the user's current global values via
/// [`Defaults::with_overrides`] so `parse_playlist` fills fields exactly as a
/// live GridPlayer would; without overrides it uses the factory defaults above.
#[derive(Debug, Clone, PartialEq)]
pub struct Defaults {
    values: BTreeMap<String, Value>,
}

impl Defaults {
    /// The factory defaults (no user changes).
    pub fn global() -> &'static Self {
        static GLOBAL: OnceLock<Defaults> = OnceLock::new();

        GLOBAL.get_or_init(|| {
            let mut values = BTreeMap::new();

            for (key, json) in DEFAULTS {
                let value = serde_json::from_str(json).unwrap_or_else(|error| {
                    panic!("default {key} is not JSON ({error}); the table above is generated from the verified fixture")
                });
                values.insert((*key).to_owned(), value);
            }

            Self { values }
        })
    }

    /// These defaults with the given setting keys overridden (`#15`'s seam).
    ///
    /// Keys the table does not know are added as well: a newer GridPlayer may
    /// store a default this build has no code for, and a video field reading it
    /// should still see the value.
    pub fn with_overrides(&self, overrides: &BTreeMap<String, Value>) -> Self {
        let mut values = self.values.clone();
        values.extend(
            overrides
                .iter()
                .map(|(key, value)| (key.clone(), value.clone())),
        );

        Self { values }
    }

    /// The raw default for a setting key.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }

    /// Every key and value this table holds.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.values.iter().map(|(key, value)| (key.as_str(), value))
    }

    /// A default as a `f64` (`video_defaults/rate`, `video_defaults/volume`).
    pub fn f64(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(Value::as_f64)
    }

    /// A default as an `i64` (`video_defaults/volume_max`).
    pub fn i64(&self, key: &str) -> Option<i64> {
        self.get(key).and_then(Value::as_i64)
    }

    /// A default as a `bool` (`video_defaults/muted`).
    pub fn bool(&self, key: &str) -> Option<bool> {
        self.get(key).and_then(Value::as_bool)
    }

    /// A default as a `&str` (`video_defaults/end_action`).
    pub fn str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Value::as_str)
    }

    /// The default for a `Video` field, by the session key the model declares.
    ///
    /// Panics only for a key that is not in the table at all: that is a bug in
    /// this crate's own field table, not bad input.
    pub fn video_default(&self, setting_key: &str) -> Value {
        self.get(setting_key)
            .cloned()
            .unwrap_or_else(|| panic!("no default for {setting_key}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The committed parity table, exported from real upstream
    /// `Settings().get_all()`. Included in the test binary only.
    const PARITY_TABLE: &str =
        include_str!("../../../../tests/fixtures/parity/settings_defaults_table.json");

    fn parity() -> BTreeMap<String, Value> {
        serde_json::from_str(PARITY_TABLE).expect("parity table is valid JSON")
    }

    #[test]
    fn every_entry_matches_the_verified_parity_table() {
        let parity = parity();

        for (key, value) in Defaults::global().iter() {
            let expected = parity
                .get(key)
                .unwrap_or_else(|| panic!("{key} is not in the parity table"));
            assert_eq!(value, expected, "{key} drifted from upstream");
        }
    }

    #[test]
    fn the_table_covers_every_playlist_scoped_key() {
        let parity = parity();
        let expected: Vec<&String> = parity
            .keys()
            .filter(|key| key.starts_with("video_defaults/") || key.starts_with("playlist/"))
            .collect();

        for key in expected {
            assert!(
                Defaults::global().get(key).is_some(),
                "{key} is missing from the codec's defaults table",
            );
        }
    }

    #[test]
    fn the_defaults_the_playlist_semantics_depend_on() {
        // SPEC §6.4's "global defaults of note", and the three save flags
        // default to false — which is why dumps() drops current_position,
        // playback_state and window_state unless the playlist opts in.
        let defaults = Defaults::global();
        assert_eq!(defaults.bool("video_defaults/muted"), Some(true));
        assert_eq!(defaults.f64("video_defaults/volume"), Some(1.0));
        assert_eq!(defaults.i64("video_defaults/volume_max"), Some(100));
        assert_eq!(defaults.f64("video_defaults/rate"), Some(1.0));
        assert_eq!(defaults.str("video_defaults/end_action"), Some("loop_file"));
        assert_eq!(defaults.str("video_defaults/cell_view_mode"), Some("fill"));
        assert_eq!(
            defaults.str("video_defaults/subtitle_track_mode"),
            Some("disabled")
        );
        assert_eq!(defaults.i64("video_defaults/picture_time"), Some(5));
        assert_eq!(defaults.i64("video_defaults/list_fail_wait"), Some(2));
        assert_eq!(
            defaults.str("video_defaults/list_end_action"),
            Some("start_over")
        );
        assert_eq!(defaults.bool("playlist/save_position"), Some(false));
        assert_eq!(defaults.bool("playlist/save_state"), Some(false));
        assert_eq!(defaults.bool("playlist/save_window"), Some(false));
        assert_eq!(defaults.bool("playlist/save_paths_relative"), Some(false));
        assert_eq!(
            defaults.video_default("video_defaults/crop"),
            serde_json::json!([0, 0, 0, 0]),
            "crop holds four integers: upstream's VideoCrop named tuple",
        );
    }

    #[test]
    fn overrides_win_over_the_factory_defaults() {
        let mut overrides = BTreeMap::new();
        overrides.insert("video_defaults/rate".to_owned(), serde_json::json!(1.75));
        overrides.insert("some/future/key".to_owned(), serde_json::json!("kept"));

        let changed = Defaults::global().with_overrides(&overrides);
        assert_eq!(changed.f64("video_defaults/rate"), Some(1.75));
        assert_eq!(changed.str("some/future/key"), Some("kept"));
        assert_eq!(
            changed.f64("video_defaults/scale"),
            Some(1.0),
            "everything not overridden is unchanged",
        );
        assert_eq!(
            Defaults::global().f64("video_defaults/rate"),
            Some(1.0),
            "with_overrides does not mutate the global table",
        );
    }

    #[test]
    fn grid_defaults_are_all_there() {
        for attr_key in crate::playlist::defaults::GRID_SETTING_KEYS {
            assert!(
                Defaults::global().get(attr_key).is_some(),
                "grid default {attr_key} is missing",
            );
        }
    }
}

/// The `playlist/...` setting keys behind `GridState`'s setting attributes, in
/// `params/settings_bindings.py` `GRID_STATE_ATTR` order.
///
/// `grid_state` in a `.gpls` is nested JSON; the same values live as flat
/// `playlist/grid_*` keys in global settings. `#15`'s settings store converts
/// between the two with this list — never by string-munging `grid_state` field
/// names (SPEC §6.8).
pub const GRID_SETTING_KEYS: &[&str] = &[
    "playlist/grid_mode",
    "playlist/grid_size",
    "playlist/grid_fit",
    "playlist/grid_match_shapes",
    "playlist/grid_crop",
    "playlist/grid_reorder",
    "playlist/grid_link",
    "playlist/grid_rows",
    "playlist/grid_cols",
    "playlist/grid_preallocate",
    "playlist/tile_resize",
    "playlist/tile_crop",
];
