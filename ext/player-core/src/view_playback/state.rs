//! One cell's View & Playback parameters, as the panel's bridge holds them.
//!
//! The `.gpls` field names and value spellings are upstream's, so the same
//! object can be written back into a `Video` record: `cell_view_mode`,
//! `aspect_ratio`, `crop` (`[left, top, right, bottom]`, **frame pixels**),
//! `crop_ratio`, `anchor`, `shift` (`[x, y]`, whole frame pixels),
//! `is_shift_past_edges`, `scale`, `is_zoom_to_cursor`, `transform`,
//! `picture`, `deinterlace`, `deinterlace_mode`, `rate`, `playback_state`,
//! `end_action`, `loop_start`/`loop_end` (ms), `is_start_random`,
//! `is_dir_recursive`, `folder_kinds`, `list_end_action`, `list_fail_action`
//! and `list_fail_wait_sec`.
//!
//! `auto_reload_timer_min` is deliberately absent: issue #18 omits the stream
//! card, and the field is preserved through the model's `extra` passthrough
//! (ADR `0014`, tested by a `.gpls` round-trip).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::playlist::enums::{
    FolderKinds, ListEndAction, ListFailAction, PictureScaling, VideoAnchor, VideoCellViewMode,
    VideoDeinterlace, VideoDeinterlaceMode, VideoEndAction, VideoInitialState, VideoTransform,
};
use crate::playlist::model::{VideoCrop, VideoPicture, VideoShift};

use super::playback::SeekPrecision;

/// The view half: placement is #11's geometry, the panel persists its inputs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewState {
    /// How the video is fitted into its cell.
    pub cell_view_mode: VideoCellViewMode,
    /// The shape shown, `""` for the video's own.
    pub aspect_ratio: String,
    /// How a still picture is scaled up.
    pub picture_scaling: PictureScaling,
    /// Crop margins, frame pixels per side.
    pub crop: VideoCrop,
    /// The shape the picture is cut to, `""` for the margins.
    pub crop_ratio: String,
    /// What a zoomed or cropped picture is anchored to.
    pub anchor: VideoAnchor,
    /// Whole frame pixels from the anchor's place.
    pub shift: VideoShift,
    /// Whether the picture may move past the cell's edges.
    pub is_shift_past_edges: bool,
    /// Zoom scale, 1 at the fit.
    pub scale: f64,
    /// Whether a zoom goes about the pointer.
    pub is_zoom_to_cursor: bool,
    /// A turn or mirror of the picture.
    pub transform: VideoTransform,
}

impl Default for ViewState {
    fn default() -> Self {
        let defaults = super::view::default_view();
        Self {
            cell_view_mode: defaults.cell_view_mode,
            aspect_ratio: defaults.aspect_ratio,
            picture_scaling: defaults.picture_scaling,
            crop: defaults.crop,
            crop_ratio: defaults.crop_ratio,
            anchor: defaults.anchor,
            shift: defaults.shift,
            is_shift_past_edges: defaults.is_shift_past_edges,
            scale: defaults.scale,
            is_zoom_to_cursor: defaults.is_zoom_to_cursor,
            transform: defaults.transform,
        }
    }
}

/// The deinterlace half.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeinterlaceState {
    /// Whether deinterlacing is used.
    pub deinterlace: VideoDeinterlace,
    /// Which filter.
    pub deinterlace_mode: VideoDeinterlaceMode,
    /// Whether this libmpv offers mpv's own `auto` deinterlacer.
    pub has_auto: bool,
    /// Whether the current frame is interlaced (what `auto` goes by).
    pub is_interlaced: bool,
    /// Whether mpv's own deinterlacer is at work; `None` until mpv says.
    pub own_active: Option<bool>,
}

impl Default for DeinterlaceState {
    fn default() -> Self {
        Self {
            deinterlace: VideoDeinterlace::Auto,
            deinterlace_mode: VideoDeinterlaceMode::Auto,
            has_auto: false,
            is_interlaced: false,
            own_active: None,
        }
    }
}

/// The playback half.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaybackState {
    /// Playback rate.
    pub rate: f64,
    /// How the video starts.
    pub playback_state: VideoInitialState,
    /// What the video does when it ends.
    pub end_action: VideoEndAction,
    /// The loop's start, in milliseconds (`None` for the video's own).
    pub loop_start: Option<i64>,
    /// The loop's end, in milliseconds (`None` for the video's own).
    pub loop_end: Option<i64>,
    /// Whether the first file played is picked at random.
    pub is_start_random: bool,
    /// Whether folders under the video's own are stepped through too.
    pub is_dir_recursive: bool,
    /// Which files a folder action steps through.
    pub folder_kinds: FolderKinds,
    /// What is done once the list has been played through.
    pub list_end_action: ListEndAction,
    /// What is done when an item of the list will not play.
    pub list_fail_action: ListFailAction,
    /// How many seconds an item's error shows before the next one.
    pub list_fail_wait_sec: i64,
}

impl Default for PlaybackState {
    fn default() -> Self {
        Self {
            rate: 1.0,
            playback_state: VideoInitialState::Playing,
            end_action: VideoEndAction::LoopFile,
            loop_start: None,
            loop_end: None,
            is_start_random: false,
            is_dir_recursive: false,
            folder_kinds: FolderKinds::Same,
            list_end_action: ListEndAction::StartOver,
            list_fail_action: ListFailAction::PlayNext,
            list_fail_wait_sec: 2,
        }
    }
}

/// The settings the tab edits (global, injected — ADR `0014` wires them to
/// `#15`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SettingsState {
    /// `playlist/zoom_step`, a percentage of the whole picture.
    pub zoom_step: f64,
    /// `playlist/zoom_proportional`.
    pub zoom_proportional: bool,
    /// `player/mpv_seek_precision`.
    pub seek_precision: SeekPrecision,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            zoom_step: 10.0,
            zoom_proportional: false,
            seek_precision: SeekPrecision::Exact,
        }
    }
}

/// One cell's whole View & Playback parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewPlaybackState {
    /// The picture's fitting, shape, crop, zoom and turn.
    pub view: ViewState,
    /// The colour adjustments and effects.
    pub picture: VideoPicture,
    /// Deinterlacing.
    pub deinterlace: DeinterlaceState,
    /// Speed, loop, end behaviour and list rules.
    pub playback: PlaybackState,
    /// The playlist-level settings the tab exposes.
    pub settings: SettingsState,
}

impl Default for ViewPlaybackState {
    fn default() -> Self {
        Self {
            view: ViewState::default(),
            picture: VideoPicture::default(),
            deinterlace: DeinterlaceState::default(),
            playback: PlaybackState::default(),
            settings: SettingsState::default(),
        }
    }
}

impl ViewPlaybackState {
    /// Read a `.gpls` `Video` object (or the wire state) into the value.
    ///
    /// The shell hands the panel a `Video` record, whose fields are flat and
    /// upstream-named; the wire state nests them under `view` / `picture` /
    /// `deinterlace` / `playback` / `settings`. Both are accepted: a flat
    /// record's panel fields are gathered into the sections, and the stream
    /// card's fields (which this tab does not edit) are left on the record.
    /// Missing fields keep the app's defaults, as a hand-edited file does.
    pub fn from_fields(value: &Value) -> Self {
        let Some(record) = value.as_object() else {
            return Self::default();
        };

        let mut nested = serde_json::Map::new();
        if record.contains_key("view") {
            // Already the wire shape.
            nested = record.clone();
        } else {
            let sections: [(&str, &[&str]); 4] = [
                (
                    "view",
                    &[
                        "cell_view_mode",
                        "aspect_ratio",
                        "picture_scaling",
                        "crop",
                        "crop_ratio",
                        "anchor",
                        "shift",
                        "is_shift_past_edges",
                        "scale",
                        "is_zoom_to_cursor",
                        "transform",
                    ],
                ),
                (
                    "picture",
                    &[
                        "brightness",
                        "contrast",
                        "saturation",
                        "hue",
                        "gamma",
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
                ),
                (
                    "deinterlace",
                    &["deinterlace", "deinterlace_mode"],
                ),
                (
                    "playback",
                    &[
                        "rate",
                        "playback_state",
                        "end_action",
                        "loop_start",
                        "loop_end",
                        "is_start_random",
                        "is_dir_recursive",
                        "folder_kinds",
                        "list_end_action",
                        "list_fail_action",
                        "list_fail_wait_sec",
                    ],
                ),
            ];
            for (section, keys) in sections {
                let mut fields = serde_json::Map::new();
                for key in keys {
                    if let Some(field) = record.get(*key) {
                        fields.insert((*key).to_owned(), field.clone());
                    }
                }
                nested.insert(section.to_owned(), Value::Object(fields));
            }
        }

        let mut state: Self =
            serde_json::from_value(Value::Object(nested)).unwrap_or_default();
        state.normalize();
        state
    }

    /// The value as the wire JSON the TSX controller reads.
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// Apply the model's normalization, exactly as `Video::normalize` does for
    /// the fields this panel owns: a crop ratio and custom margins are
    /// mutually exclusive, the shapes are checked, the volume cap is skipped
    /// (the Audio tab's).
    pub fn normalize(&mut self) {
        if !super::view::is_known_aspect_ratio(&self.view.aspect_ratio) {
            self.view.aspect_ratio = String::new();
        }
        if !super::view::is_known_crop_ratio(&self.view.crop_ratio) {
            self.view.crop_ratio = String::new();
        }
        if !self.view.crop_ratio.is_empty() {
            self.view.crop = VideoCrop::default();
        }
        self.view.scale = self.view.scale.clamp(super::playback::MIN_SCALE, super::playback::MAX_SCALE);
        self.playback.rate = super::playback::clamp_rate(self.playback.rate);
        self.playback.list_fail_wait_sec =
            super::playback::clamp_list_fail_wait(self.playback.list_fail_wait_sec);
        if self.picture.posterize_levels < super::picture::LEVELS_MIN
            || self.picture.posterize_levels > super::picture::LEVELS_MAX
        {
            self.picture.posterize_levels =
                super::picture::clamp_levels(self.picture.posterize_levels);
        }
        for value in [
            &mut self.picture.sepia_amount,
            &mut self.picture.sharpen_amount,
            &mut self.picture.grain_amount,
        ] {
            *value = super::picture::clamp_amount(*value);
        }
        for value in [
            &mut self.picture.brightness,
            &mut self.picture.contrast,
            &mut self.picture.saturation,
            &mut self.picture.hue,
            &mut self.picture.gamma,
        ] {
            *value = super::picture::clamp_adjust(*value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ratio_and_margins_are_never_both_set() {
        let mut state = ViewPlaybackState::default();
        state.view.crop = VideoCrop([10, 20, 30, 40]);
        state.view.crop_ratio = "2.35:1".to_owned();
        state.normalize();
        assert_eq!(state.view.crop, VideoCrop::default());
        assert_eq!(state.view.crop_ratio, "2.35:1");
    }

    #[test]
    fn a_malformed_ratio_is_cleared() {
        let mut state = ViewPlaybackState::default();
        state.view.aspect_ratio = "wide".to_owned();
        state.normalize();
        assert_eq!(state.view.aspect_ratio, "");
    }

    #[test]
    fn the_unknown_fields_are_left_to_the_video_record() {
        let value = serde_json::json!({"uri": "/a.mkv", "auto_reload_timer_min": 60});
        let state = ViewPlaybackState::from_fields(&value);
        assert_eq!(state, ViewPlaybackState::default());
    }
}
