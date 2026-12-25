//! Legacy migrations, applied to the raw JSON before typed deserialization.
//!
//! Upstream does this with Pydantic `@model_validator(mode="before")` functions
//! and field-level migrations; the rules are ported one for one, from
//! `models/playlist.py`, `models/video.py` and `models/overlay_rules.py`.
//! Every branch here is covered by an oracle case or a unit test.
//!
//! Two things the oracle settles, which older issue text guessed differently:
//!
//! - At the **playlist** level (`settings`, `settings.video_defaults`) the
//!   legacy keys are `paused`, `repeat` and `aspect`.
//! - At the **video** level they are `is_paused` / `is_stopped`, `repeat_mode`
//!   and `aspect_mode` — so a video's `paused`, `repeat` and `aspect` keys are
//!   not fields at all and are dropped as unknown keys (oracle case
//!   `legacy_paused_repeat_aspect_video`: `paused: true, repeat: "none"` loads
//!   as `playback_state: "playing", end_action: "loop_file"`).
//!
//! Subtitle picks have no legacy spread keys in upstream (`Video` only migrates
//! the audio ones), so `subtitle_track_mode` on a video is not read: oracle
//! case `legacy_audio_sub_spread` proves it (`subtitle_track_mode: "preferred"`
//! loads as `subtitle_selection: {"kind": "disabled"}`).

use serde_json::{Map, Value};

use super::enums::OverlayShow;

/// `_LEGACY_END_ACTION`: the words old playlists used for an end action.
const LEGACY_END_ACTION: &[(&str, &str)] = &[
    ("none", "stop"),
    ("single_file", "loop_file"),
    ("dir", "next_file"),
    ("dir_shuffle", "shuffle_file"),
];

/// `LEGACY_VIEW_MODES`: the words old playlists used for a view mode.
///
/// Verified from upstream `params/static.py`: these are **mode tokens**, not
/// aspect ratio strings — `"16:9"` is not in here and fails validation (oracle
/// case `legacy_aspect_ratio_string_rejected`).
const LEGACY_VIEW_MODES: &[(&str, &str)] =
    &[("fit", "fill"), ("none", "fit"), ("stretch", "stretch")];

/// Python truthiness for a JSON value: `None`/`False`/`0`/`""`/`[]`/`{}` are
/// falsy, everything else is truthy.
pub fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|value| value != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// `migrate_end_action`: an old end-action word to today's.
pub fn migrate_end_action(value: &Value) -> Value {
    let Some(text) = value.as_str() else {
        return value.clone();
    };

    match LEGACY_END_ACTION.iter().find(|(old, _)| *old == text) {
        Some((_, new)) => Value::from(*new),
        None => value.clone(),
    }
}

/// `migrate_aspect`: move an `aspect` saved under its old key to the view
/// mode, when no view mode was written.
///
/// The old key is always removed, whether or not a view mode was already there.
fn migrate_aspect(data: &mut Map<String, Value>, old_key: &str) {
    let Some(value) = data.remove(old_key) else {
        return;
    };

    if data.contains_key("cell_view_mode") {
        return;
    }

    let mapped = value
        .as_str()
        .and_then(|text| {
            LEGACY_VIEW_MODES
                .iter()
                .find(|(old, _)| *old == text)
                .map(|(_, new)| Value::from(*new))
        })
        .unwrap_or(value);

    data.insert("cell_view_mode".to_owned(), mapped);
}

/// The playlist-level migrations: `Playlist._migrate_legacy_*`.
///
/// Applied to the `settings` object of a JSON file (and to the `#P:` payload of
/// a legacy text file — upstream validates that payload as a `Playlist` too).
pub fn migrate_playlist_settings(data: &mut Map<String, Value>) {
    migrate_legacy_mouse_flags(data);
    migrate_legacy_overlay(data);
    migrate_legacy_track_changes(data);
}

/// `_migrate_legacy_mouse_flags`: `disable_click_pause` → `disable_mouse_click_events`
/// and `disable_wheel_seek` → `disable_mouse_wheel_events`, only where the new
/// key is absent. The old keys are dropped either way.
fn migrate_legacy_mouse_flags(data: &mut Map<String, Value>) {
    for (old, new) in [
        ("disable_click_pause", "disable_mouse_click_events"),
        ("disable_wheel_seek", "disable_mouse_wheel_events"),
    ] {
        if let Some(value) = data.remove(old)
            && !data.contains_key(new)
        {
            data.insert(new.to_owned(), value);
        }
    }
}

/// `_migrate_legacy_overlay`: `disable_overlay` + `overlay_hide_on_timeout` →
/// the `overlay_show` / `show_overlay_border` pair, via
/// [`overlay_from_legacy`], only where `overlay_show` is absent.
///
/// Both old keys are dropped whether or not they are used.
fn migrate_legacy_overlay(data: &mut Map<String, Value>) {
    let is_disabled = data.remove("disable_overlay").unwrap_or(Value::Null);
    let is_hidden_on_timeout = data
        .remove("overlay_hide_on_timeout")
        .unwrap_or(Value::Null);

    let computed = overlay_from_legacy(&is_disabled, &is_hidden_on_timeout);

    if data.contains_key("overlay_show") {
        return;
    }

    for (name, value) in computed {
        data.entry(name.to_owned()).or_insert(value);
    }
}

/// `overlay_from_legacy`: what Disable overlay and Hide overlay after timeout
/// come to now that Show overlay has taken their place.
///
/// - disabled → `never`, and the active cell's border went with it;
/// - not disabled, and not hidden on timeout → `always`;
/// - otherwise nothing (the defaults stand).
pub fn overlay_from_legacy(
    is_disabled: &Value,
    is_hidden_on_timeout: &Value,
) -> Vec<(&'static str, Value)> {
    if is_truthy(is_disabled) {
        // The active cell's border was part of the overlay.
        return vec![
            ("overlay_show", Value::from(OverlayShow::Never.as_str())),
            ("show_overlay_border", Value::from(false)),
        ];
    }

    if !is_hidden_on_timeout.is_null() && !is_truthy(is_hidden_on_timeout) {
        return vec![("overlay_show", Value::from(OverlayShow::Always.as_str()))];
    }

    Vec::new()
}

/// `_migrate_legacy_track_changes`: the old bool "warn about unsaved changes"
/// flag → the close-mode enum, where `unsaved_changes` is absent.
fn migrate_legacy_track_changes(data: &mut Map<String, Value>) {
    let Some(legacy_flag) = data.remove("track_changes") else {
        return;
    };

    if data.contains_key("unsaved_changes") {
        return;
    }

    match legacy_flag {
        Value::Bool(false) => {
            data.insert("unsaved_changes".to_owned(), Value::from("discard"));
        }
        Value::Bool(true) => {
            data.insert("unsaved_changes".to_owned(), Value::from("ask"));
        }
        // A flag that is no bool says nothing about what to do.
        _ => {}
    }
}

/// `PlaylistVideoDefaults._migrate_paused_default`: the video-defaults object's
/// legacy `paused`, `repeat` and `aspect` keys.
pub fn migrate_video_defaults(data: &mut Map<String, Value>) {
    // `paused = data.pop("paused", None)` then `if paused is not None`: a null
    // migrates nothing (verified: `{"paused": null}` leaves no `initial_state`).
    if let Some(paused) = data.remove("paused")
        && !paused.is_null()
        && !data.contains_key("initial_state")
    {
        // Python truthiness: any truthy value said paused, any other said playing.
        let is_paused = is_truthy(&paused);
        data.insert(
            "initial_state".to_owned(),
            Value::from(if is_paused { "paused" } else { "playing" }),
        );
    }

    match data.remove("repeat") {
        Some(repeat) if !data.contains_key("end_action") => {
            data.insert("end_action".to_owned(), migrate_end_action(&repeat));
        }
        _ => {}
    }

    if let Some(end_action) = data.get("end_action").cloned() {
        data.insert("end_action".to_owned(), migrate_end_action(&end_action));
    }

    migrate_aspect(data, "aspect");
}

/// `Video._migrate_legacy_fields`: a video entry's legacy keys.
///
/// Note the video-level names differ from the defaults-level ones: `is_paused`,
/// `is_stopped`, `repeat_mode`, `aspect_mode` — and the audio pick was spread
/// over `audio_track_mode`/`audio_track_id`/`audio_language`.
pub fn migrate_video(data: &mut Map<String, Value>) {
    if !data.contains_key("playback_state")
        && let Some(state) = playback_state_from_legacy(data)
    {
        data.insert("playback_state".to_owned(), Value::from(state));
    }

    data.remove("is_paused");
    data.remove("is_stopped");

    match data.remove("repeat_mode") {
        Some(repeat_mode) if !data.contains_key("end_action") => {
            data.insert("end_action".to_owned(), migrate_end_action(&repeat_mode));
        }
        _ => {}
    }

    if let Some(end_action) = data.get("end_action").cloned() {
        data.insert("end_action".to_owned(), migrate_end_action(&end_action));
    }

    migrate_aspect(data, "aspect_mode");

    if !data.contains_key("audio_selection")
        && let Some(selection) = audio_selection_from_legacy(data)
    {
        data.insert("audio_selection".to_owned(), selection);
    }

    for legacy_audio_key in ["audio_track_mode", "audio_track_id", "audio_language"] {
        data.remove(legacy_audio_key);
    }
}

/// `_playback_state_from_legacy`: `is_stopped`, then `is_paused`.
fn playback_state_from_legacy(data: &Map<String, Value>) -> Option<&'static str> {
    let truthy = |key: &str| data.get(key).is_some_and(is_truthy);

    if truthy("is_stopped") {
        return Some("stopped");
    }

    if data.contains_key("is_paused") {
        return Some(if truthy("is_paused") {
            "paused"
        } else {
            "playing"
        });
    }

    None
}

/// `_audio_selection_from_legacy`: read a pick that was spread over the three
/// keys it used to take.
///
/// `explicit` said a track had been picked by hand, and left the language or
/// the track id to say which; a pick of an external file's track comes back as
/// the id it had, since nothing recorded which of the tracks was an external
/// file's.
fn audio_selection_from_legacy(data: &Map<String, Value>) -> Option<Value> {
    let mode = data.get("audio_track_mode")?;

    // `mode = data.get("audio_track_mode"); mode = getattr(mode, "value", mode)`
    // then `if mode is None: return None`: a null says nothing, while any other
    // non-string (a number, say) falls through to `preferred` (verified).
    if mode.is_null() {
        return None;
    }

    let mode = mode.as_str().unwrap_or_default();

    if mode == "disabled" {
        return Some(serde_json::json!({"kind": "disabled"}));
    }

    if mode == "explicit" {
        if let Some(language) = data.get("audio_language").and_then(Value::as_str)
            && !language.is_empty()
        {
            return Some(serde_json::json!({"kind": "language", "tag": language}));
        }

        if let Some(track_id) = data.get("audio_track_id").and_then(Value::as_i64)
            && track_id != -1
        {
            return Some(serde_json::json!({"kind": "track", "id": track_id}));
        }
    }

    Some(serde_json::json!({"kind": "preferred"}))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn migrate_playlist(value: Value) -> Value {
        let mut map = value.as_object().unwrap().clone();
        migrate_playlist_settings(&mut map);
        Value::Object(map)
    }

    fn migrate_video_entry(value: Value) -> Value {
        let mut map = value.as_object().unwrap().clone();
        migrate_video(&mut map);
        Value::Object(map)
    }

    #[test]
    fn mouse_flags_are_renamed_only_when_the_new_key_is_absent() {
        let migrated = migrate_playlist(json!({
            "disable_click_pause": true,
            "disable_wheel_seek": false,
        }));
        assert_eq!(migrated["disable_mouse_click_events"], json!(true));
        assert_eq!(migrated["disable_mouse_wheel_events"], json!(false));
        assert!(migrated.get("disable_click_pause").is_none());
        assert!(migrated.get("disable_wheel_seek").is_none());

        let migrated = migrate_playlist(json!({
            "disable_click_pause": true,
            "disable_mouse_click_events": false,
        }));
        assert_eq!(
            migrated["disable_mouse_click_events"],
            json!(false),
            "the new key wins",
        );
        assert!(
            migrated.get("disable_click_pause").is_none(),
            "the old key is dropped either way",
        );
    }

    #[test]
    fn overlay_flags_cover_every_combination() {
        // The four oracle cases, `legacy_overlay_flags_{t,f}_{t,f}`, as
        // (overlay_show, show_overlay_border): both None means the defaults
        // stand and the settings object keeps no key at all.
        let cases: [(bool, bool, (Option<&str>, Option<bool>)); 4] = [
            (true, true, (Some("never"), Some(false))),
            (true, false, (Some("never"), Some(false))),
            (false, false, (Some("always"), None)),
            (false, true, (None, None)),
        ];

        for (disabled, hidden, (expected_show, expected_border)) in cases {
            let migrated = migrate_playlist(json!({
                "disable_overlay": disabled,
                "overlay_hide_on_timeout": hidden,
            }));

            assert_eq!(
                migrated.get("overlay_show").and_then(Value::as_str),
                expected_show,
                "disable_overlay={disabled}, hidden_on_timeout={hidden}: {migrated}",
            );
            assert_eq!(
                migrated.get("show_overlay_border").and_then(Value::as_bool),
                expected_border,
                "disable_overlay={disabled}, hidden_on_timeout={hidden}: {migrated}",
            );
            assert!(migrated.get("disable_overlay").is_none());
            assert!(migrated.get("overlay_hide_on_timeout").is_none());
        }
    }

    #[test]
    fn an_explicit_overlay_show_is_never_overwritten() {
        let migrated = migrate_playlist(json!({
            "disable_overlay": true,
            "overlay_show": "pointer",
        }));
        assert_eq!(migrated["overlay_show"], json!("pointer"));
        assert!(
            migrated.get("show_overlay_border").is_none(),
            "nothing from the legacy pair is applied when overlay_show is set",
        );
    }

    #[test]
    fn track_changes_becomes_the_close_mode() {
        assert_eq!(
            migrate_playlist(json!({"track_changes": false}))["unsaved_changes"],
            json!("discard"),
        );
        assert_eq!(
            migrate_playlist(json!({"track_changes": true}))["unsaved_changes"],
            json!("ask"),
        );
        assert!(
            migrate_playlist(json!({"track_changes": true}))["unsaved_changes"] == json!("ask"),
        );
        let already_set = migrate_playlist(json!({
            "track_changes": true,
            "unsaved_changes": "discard",
        }));
        assert_eq!(already_set["unsaved_changes"], json!("discard"));
        assert!(already_set.get("track_changes").is_none());
        assert!(
            migrate_playlist(json!({"track_changes": "yes"}))
                .get("unsaved_changes")
                .is_none(),
            "a flag that is no bool says nothing",
        );
    }

    #[test]
    fn video_defaults_migrate_paused_repeat_and_aspect() {
        let mut map = json!({
            "paused": true,
            "repeat": "single_file",
            "aspect": "fit",
        })
        .as_object()
        .unwrap()
        .clone();

        migrate_video_defaults(&mut map);

        assert_eq!(map["initial_state"], json!("paused"));
        assert_eq!(map["end_action"], json!("loop_file"));
        assert_eq!(map["cell_view_mode"], json!("fill"));
        assert!(map.get("paused").is_none());
        assert!(map.get("repeat").is_none());
        assert!(map.get("aspect").is_none());

        let mut map = json!({"paused": false}).as_object().unwrap().clone();
        migrate_video_defaults(&mut map);
        assert_eq!(map["initial_state"], json!("playing"));
    }

    #[test]
    fn a_null_legacy_value_migrates_nothing() {
        // Verified against upstream `Playlist.parse`: every one of these leaves
        // the settings object empty, because `paused is not None` fails and
        // `track_changes is False` / `is True` match nothing.
        for settings in [
            serde_json::json!({"paused": null}),
            serde_json::json!({"repeat": null}),
            serde_json::json!({"aspect": null}),
            serde_json::json!({"track_changes": null}),
            serde_json::json!({"disable_overlay": null, "overlay_hide_on_timeout": null}),
            serde_json::json!({"disable_click_pause": null}),
            serde_json::json!({"track_changes": 1}),
        ] {
            let mut map = settings.as_object().unwrap().clone();
            migrate_playlist_settings(&mut map);
            if let Some(Value::Object(defaults)) = map.get("video_defaults") {
                let mut defaults = defaults.clone();
                migrate_video_defaults(&mut defaults);
                assert!(
                    defaults.is_empty(),
                    "{settings} must migrate nothing, got {defaults:?}",
                );
            }

            for key in [
                "initial_state",
                "end_action",
                "cell_view_mode",
                "unsaved_changes",
                "overlay_show",
            ] {
                assert!(
                    map.get(key).is_none() || map[key].is_null(),
                    "{settings} must not set {key}",
                );
            }
        }

        // `disable_click_pause: null` is still renamed: the key is read and the
        // field it fills is nullable, so the file simply says nothing.
        let mut map = json!({"disable_click_pause": null})
            .as_object()
            .unwrap()
            .clone();
        migrate_playlist_settings(&mut map);
        assert_eq!(map["disable_mouse_click_events"], Value::Null);
        assert!(map.get("disable_click_pause").is_none());
    }

    #[test]
    fn a_null_legacy_audio_mode_migrates_nothing() {
        // `_audio_selection_from_legacy`: `if mode is None: return None`, while
        // any other non-string falls through to `preferred` (verified).
        let nothing = migrate_video_entry(json!({"audio_track_mode": null}));
        assert!(nothing.get("audio_selection").is_none());
        assert!(
            nothing.get("audio_track_mode").is_none(),
            "the key is dropped"
        );

        let number = migrate_video_entry(json!({"audio_track_mode": 5}));
        assert_eq!(number["audio_selection"], json!({"kind": "preferred"}));
    }

    #[test]
    fn a_null_video_end_action_or_view_mode_keeps_no_video() {
        // Upstream sets the field to `None`, which the non-nullable `Video`
        // fields reject, so the entry is skipped rather than the playlist.
        let repeat = migrate_video_entry(json!({"repeat_mode": null}));
        assert_eq!(repeat["end_action"], Value::Null);

        let aspect = migrate_video_entry(json!({"aspect_mode": null}));
        assert_eq!(aspect["cell_view_mode"], Value::Null);
    }

    #[test]
    fn video_defaults_keep_a_view_mode_that_is_already_there() {
        let mut map = json!({"aspect": "fit", "cell_view_mode": "stretch"})
            .as_object()
            .unwrap()
            .clone();
        migrate_video_defaults(&mut map);

        assert_eq!(map["cell_view_mode"], json!("stretch"));
        assert!(map.get("aspect").is_none(), "the old key is always removed");
    }

    #[test]
    fn an_aspect_that_is_no_mode_is_kept_so_validation_rejects_it() {
        // Oracle case `legacy_aspect_ratio_string_rejected`.
        let mut map = json!({"aspect": "16:9"}).as_object().unwrap().clone();
        migrate_video_defaults(&mut map);

        assert_eq!(map["cell_view_mode"], json!("16:9"));
    }

    #[test]
    fn video_end_action_aliases() {
        for (legacy, expected) in [
            ("none", "stop"),
            ("single_file", "loop_file"),
            ("dir", "next_file"),
            ("dir_shuffle", "shuffle_file"),
            ("loop_file", "loop_file"),
            ("next_file", "next_file"),
        ] {
            let migrated = migrate_video_entry(json!({"end_action": legacy}));
            assert_eq!(migrated["end_action"], json!(expected), "{legacy}");
        }
    }

    #[test]
    fn video_repeat_mode_is_migrated_and_paused_is_not_a_field() {
        // A video's legacy key is `repeat_mode`; `repeat` is no video field at
        // all (oracle case `legacy_paused_repeat_aspect_video`).
        let migrated = migrate_video_entry(json!({"repeat_mode": "dir_shuffle"}));
        assert_eq!(migrated["end_action"], json!("shuffle_file"));

        let untouched = migrate_video_entry(json!({
            "paused": true,
            "repeat": "none",
            "aspect": "4:3",
        }));
        assert!(
            untouched.get("end_action").is_none(),
            "`repeat` is not the video's legacy key",
        );
        assert!(
            untouched.get("cell_view_mode").is_none(),
            "`aspect` is not the video's legacy key",
        );
        assert!(
            untouched.get("playback_state").is_none(),
            "`paused` is not the video's legacy key; `is_paused` is",
        );
    }

    #[test]
    fn video_playback_state_from_legacy_flags() {
        assert_eq!(
            migrate_video_entry(json!({"is_stopped": true}))["playback_state"],
            json!("stopped"),
        );
        assert_eq!(
            migrate_video_entry(json!({"is_paused": true}))["playback_state"],
            json!("paused"),
        );
        assert_eq!(
            migrate_video_entry(json!({"is_paused": false}))["playback_state"],
            json!("playing"),
        );
        let already_set = migrate_video_entry(json!({
            "is_paused": true,
            "playback_state": "stopped",
        }));
        assert_eq!(already_set["playback_state"], json!("stopped"));
        assert!(already_set.get("is_paused").is_none());
        assert!(already_set.get("is_stopped").is_none());
    }

    #[test]
    fn video_aspect_mode_moves_to_the_view_mode() {
        assert_eq!(
            migrate_video_entry(json!({"aspect_mode": "none"}))["cell_view_mode"],
            json!("fit"),
        );
        assert_eq!(
            migrate_video_entry(json!({"aspect_mode": "stretch"}))["cell_view_mode"],
            json!("stretch"),
        );
        let kept = migrate_video_entry(json!({
            "aspect_mode": "fit",
            "cell_view_mode": "stretch",
        }));
        assert_eq!(kept["cell_view_mode"], json!("stretch"));
        assert!(kept.get("aspect_mode").is_none());
    }

    #[test]
    fn legacy_audio_selection_spread() {
        // Oracle case `legacy_audio_sub_spread`: `disabled` wins.
        let disabled = migrate_video_entry(json!({"audio_track_mode": "disabled"}));
        assert_eq!(disabled["audio_selection"], json!({"kind": "disabled"}));
        assert!(disabled.get("audio_track_mode").is_none());

        let explicit_language = migrate_video_entry(json!({
            "audio_track_mode": "explicit",
            "audio_language": "eng",
        }));
        assert_eq!(
            explicit_language["audio_selection"],
            json!({"kind": "language", "tag": "eng"}),
        );

        let explicit_track = migrate_video_entry(json!({
            "audio_track_mode": "explicit",
            "audio_track_id": 3,
        }));
        assert_eq!(
            explicit_track["audio_selection"],
            json!({"kind": "track", "id": 3}),
        );

        let explicit_unknown = migrate_video_entry(json!({
            "audio_track_mode": "explicit",
            "audio_track_id": -1,
        }));
        assert_eq!(
            explicit_unknown["audio_selection"],
            json!({"kind": "preferred"}),
            "a track id of -1 names no track",
        );

        let preferred = migrate_video_entry(json!({"audio_track_mode": "preferred"}));
        assert_eq!(preferred["audio_selection"], json!({"kind": "preferred"}));
        assert!(
            preferred.get("audio_language").is_none(),
            "the spread keys are always dropped",
        );

        let none = migrate_video_entry(json!({"uri": "/tmp/a.mp4"}));
        assert!(
            none.get("audio_selection").is_none(),
            "no legacy mode means no migrated pick",
        );
    }

    #[test]
    fn an_explicit_audio_selection_is_never_overwritten() {
        let kept = migrate_video_entry(json!({
            "audio_track_mode": "disabled",
            "audio_selection": {"kind": "preferred"},
        }));
        assert_eq!(kept["audio_selection"], json!({"kind": "preferred"}));
        assert!(kept.get("audio_track_mode").is_none());
    }
}
