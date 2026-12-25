//! What Paste and Apply to All give of a video's View & Playback settings.
//!
//! Upstream `gridplayer/dialogs/video_parameters_copy.py` at commit `0d39520`
//! defines the groups (`COPY_GROUPS`, `DEFAULT_COPY_GROUPS`) and
//! `player/managers/video_parameters.py` maps each group to the video fields
//! it carries (`PICTURE_GROUP_FIELDS`, `VIEW_GROUP_FIELDS`,
//! `PLAY_GROUP_FIELDS`). This module is that mapping for the groups the View &
//! Playback tabs own:
//!
//! | group | fields |
//! |---|---|
//! | `adjust` | brightness, contrast, saturation, hue, gamma |
//! | `effects` | invert, grayscale, sepia, posterize, sharpen, grain + the four amounts |
//! | `view_mode` | cell_view_mode |
//! | `aspect` | aspect_ratio |
//! | `turn` | transform |
//! | `crop` | crop_ratio, crop |
//! | `zoom` | scale, anchor, shift, is_shift_past_edges, is_zoom_to_cursor |
//! | `deinterlace` | deinterlace, deinterlace_mode |
//! | `speed` | rate |
//! | `finished` | end_action, is_dir_recursive |
//! | `random_start` | is_start_random |
//! | `list` | list_end_action, list_fail_action, list_fail_wait_sec |
//!
//! Upstream's default set is every group but `deinterlace`, `volume`,
//! `delay`, `device`, `speed` and `subtitle_delay`; of the groups above that
//! is all but `deinterlace` and `speed` ([`default_groups`]). The Audio and
//! Subtitles halves keep #17's own Copy buttons, which carry exactly the audio
//! and subtitle groups in that default set.

use serde_json::{Map, Value};

use super::state::ViewPlaybackState;

/// Every group the View & Playback tabs offer, in upstream's order.
pub const GROUPS: [&str; 12] = [
    "adjust",
    "effects",
    "view_mode",
    "aspect",
    "turn",
    "crop",
    "zoom",
    "deinterlace",
    "speed",
    "finished",
    "random_start",
    "list",
];

/// What each group carries (upstream's field tables, verbatim).
pub fn fields_for(group: &str) -> Option<&'static [&'static str]> {
    Some(match group {
        "adjust" => &["brightness", "contrast", "saturation", "hue", "gamma"],
        "effects" => &[
            "invert",
            "grayscale",
            "sepia",
            "posterize",
            "sharpen",
            "grain",
            "sepia_amount",
            "posterize_levels",
            "sharpen_amount",
            "grain_amount",
        ],
        "view_mode" => &["cell_view_mode"],
        "aspect" => &["aspect_ratio"],
        "turn" => &["transform"],
        "crop" => &["crop_ratio", "crop"],
        "zoom" => &[
            "scale",
            "anchor",
            "shift",
            "is_shift_past_edges",
            "is_zoom_to_cursor",
        ],
        "deinterlace" => &["deinterlace", "deinterlace_mode"],
        "speed" => &["rate"],
        "finished" => &["end_action", "is_dir_recursive"],
        "random_start" => &["is_start_random"],
        "list" => &["list_end_action", "list_fail_action", "list_fail_wait_sec"],
        _ => return None,
    })
}

/// Upstream's `DEFAULT_COPY_GROUPS`, restricted to these: every group but
/// `deinterlace` and `speed`.
pub fn default_groups() -> Vec<&'static str> {
    GROUPS
        .iter()
        .copied()
        .filter(|group| !matches!(*group, "deinterlace" | "speed"))
        .collect()
}

/// The state section a field lives in.
///
/// A field name is upstream's, and each appears once in the state, so this is
/// the whole path table copy/paste needs.
pub fn section_of(field: &str) -> Option<&'static str> {
    match field {
        "brightness" | "contrast" | "saturation" | "hue" | "gamma" | "invert" | "grayscale"
        | "sepia" | "posterize" | "sharpen" | "grain" | "sepia_amount" | "posterize_levels"
        | "sharpen_amount" | "grain_amount" => Some("picture"),
        "cell_view_mode" | "aspect_ratio" | "picture_scaling" | "crop" | "crop_ratio"
        | "anchor" | "shift" | "is_shift_past_edges" | "scale" | "is_zoom_to_cursor"
        | "transform" => Some("view"),
        "deinterlace" | "deinterlace_mode" => Some("deinterlace"),
        "rate" | "playback_state" | "end_action" | "loop_start" | "loop_end"
        | "is_start_random" | "is_dir_recursive" | "folder_kinds" | "list_end_action"
        | "list_fail_action" | "list_fail_wait_sec" => Some("playback"),
        _ => None,
    }
}

/// The values of `groups` from `state`, as the copy payload: `{group: {field:
/// value}}` in upstream's own shape (a group with no field never appears).
pub fn copy_payload(state: &ViewPlaybackState, groups: &[String]) -> Value {
    let all = state.to_json();
    let mut payload = Map::new();

    for group in groups {
        let Some(fields) = fields_for(group) else {
            continue;
        };
        let mut values = Map::new();
        for field in fields {
            let Some(section) = section_of(field) else {
                continue;
            };
            if let Some(value) = all.get(section).and_then(|at| at.get(*field)) {
                values.insert((*field).to_owned(), value.clone());
            }
        }
        if !values.is_empty() {
            payload.insert(group.clone(), Value::Object(values));
        }
    }

    Value::Object(payload)
}

/// Write a copy payload's values into `state`, only for the groups asked for.
///
/// Values are re-normalized afterwards (`normalize`), so a pasted crop ratio
/// clears the margins it came with, exactly as setting one does. Returns the
/// fields that changed, in group order.
pub fn paste_payload(
    state: &mut ViewPlaybackState,
    payload: &Value,
    groups: &[String],
) -> Result<Vec<String>, String> {
    let mut value = state.to_json();
    let object = value
        .as_object_mut()
        .ok_or_else(|| "the state is not an object".to_owned())?;
    let mut changed: Vec<String> = Vec::new();

    for group in groups {
        let Some(fields) = fields_for(group) else {
            return Err(format!("unknown copy group: {group}"));
        };
        let Some(values) = payload.get(group).and_then(Value::as_object) else {
            continue;
        };
        for field in fields {
            let Some(section) = section_of(field) else {
                continue;
            };
            let Some(incoming) = values.get(*field) else {
                continue;
            };
            let at = object
                .entry((*section).to_owned())
                .or_insert_with(|| Value::Object(Map::new()));
            let Some(section_object) = at.as_object_mut() else {
                return Err(format!("the state's {section} is not an object"));
            };
            if section_object.get(*field) != Some(incoming) {
                section_object.insert((*field).to_owned(), incoming.clone());
                changed.push((*field).to_owned());
            }
        }
    }

    let mut next: ViewPlaybackState = serde_json::from_value(value)
        .map_err(|error| format!("the pasted values do not fit the state: {error}"))?;
    next.normalize();
    *state = next;

    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playlist::enums::VideoCellViewMode;

    #[test]
    fn the_default_set_leaves_out_deinterlace_and_speed() {
        let defaults = default_groups();
        assert_eq!(defaults.len(), 10);
        assert!(!defaults.contains(&"deinterlace"));
        assert!(!defaults.contains(&"speed"));
        assert!(defaults.contains(&"crop"));
        assert!(defaults.contains(&"list"));
    }

    #[test]
    fn a_paste_carries_only_the_chosen_groups() {
        let mut source = ViewPlaybackState::default();
        source.view.cell_view_mode = VideoCellViewMode::Fit;
        source.playback.rate = 2.0;

        let payload = copy_payload(&source, &["view_mode".to_owned()]);
        let mut target = ViewPlaybackState::default();
        let changed = paste_payload(&mut target, &payload, &["view_mode".to_owned()]).unwrap();

        assert_eq!(target.view.cell_view_mode, VideoCellViewMode::Fit);
        assert_eq!(target.playback.rate, 1.0);
        assert_eq!(changed, vec!["cell_view_mode".to_owned()]);
    }

    #[test]
    fn a_pasted_ratio_clears_the_margins_it_came_with() {
        let mut source = ViewPlaybackState::default();
        source.view.crop_ratio = "2.35:1".to_owned();
        source.view.crop = crate::playlist::model::VideoCrop([1, 2, 3, 4]);

        let payload = copy_payload(&source, &["crop".to_owned()]);
        let mut target = ViewPlaybackState::default();
        paste_payload(&mut target, &payload, &["crop".to_owned()]).unwrap();

        assert_eq!(target.view.crop, crate::playlist::model::VideoCrop::default());
        assert_eq!(target.view.crop_ratio, "2.35:1");
    }

    #[test]
    fn an_unknown_group_is_an_error() {
        let mut state = ViewPlaybackState::default();
        let error = paste_payload(&mut state, &Value::Null, &["nonsense".to_owned()]).unwrap_err();
        assert!(error.contains("unknown copy group"));
    }
}
