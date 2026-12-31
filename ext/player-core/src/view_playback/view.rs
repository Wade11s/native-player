//! The View tab's turns, flips and fitting choices.
//!
//! Port of the pure helpers at the top of upstream
//! `gridplayer/dialogs/video_parameters_view.py` at commit `0d39520`
//! (`FLIP_ACROSS`, `FLIP_UP_DOWN`, `TRANSFORM_PARTS`, `_TRANSFORMS`,
//! `transform_of`, `turned`, `flipped_parts`, `flipped`), plus the tab's own
//! value rules: which fields a card's reset puts back (upstream
//! `player/managers/video_parameters.py` `VIEW_CARDS`) and the shape strings'
//! validation through [`crate::geometry::shape::parse_aspect_ratio`].
//!
//! Placement itself (crop, anchor, shift, scale) stays with #11's geometry
//! engine and the renderer: the panel only validates and persists it (ADR
//! `0014`).

use crate::geometry::shape::parse_aspect_ratio;
use crate::playlist::enums::{
    PictureScaling, VideoAnchor, VideoCellViewMode, VideoTransform,
};
use crate::playlist::model::{VideoCrop, VideoShift};

/// Flips are named as upstream names them in the copy/undo payload.
pub const FLIP_ACROSS: &str = "across";
/// The other flip's name.
pub const FLIP_UP_DOWN: &str = "up_down";

/// Each transform as a turn, then a flip of the picture so turned (upstream
/// `TRANSFORM_PARTS`).
pub const TRANSFORM_PARTS: [(VideoTransform, u32, Option<&str>); 8] = [
    (VideoTransform::None, 0, None),
    (VideoTransform::Rotate90, 90, None),
    (VideoTransform::Rotate180, 180, None),
    (VideoTransform::Rotate270, 270, None),
    (VideoTransform::Hflip, 0, Some(FLIP_ACROSS)),
    (VideoTransform::Vflip, 0, Some(FLIP_UP_DOWN)),
    (VideoTransform::Transpose, 90, Some(FLIP_ACROSS)),
    (VideoTransform::Antitranspose, 90, Some(FLIP_UP_DOWN)),
];

/// The turn and flip a transform is made of.
pub fn parts_of(transform: VideoTransform) -> (u32, Option<&'static str>) {
    TRANSFORM_PARTS
        .iter()
        .find_map(|(at, turn, flip)| (*at == transform).then_some((*turn, *flip)))
        .unwrap_or((0, None))
}

/// The transform of a turn, then a flip of what is turned (upstream
/// `transform_of`).
pub fn transform_of(turn: i64, flip: Option<&str>) -> VideoTransform {
    let mut turn = turn.rem_euclid(360);
    let mut flip = flip;

    if flip.is_some() && turn >= 180 {
        // flipped one way after half a turn is flipped the other way
        turn -= 180;
        flip = if flip == Some(FLIP_ACROSS) {
            Some(FLIP_UP_DOWN)
        } else {
            Some(FLIP_ACROSS)
        };
    }

    TRANSFORM_PARTS
        .iter()
        .find_map(|(transform, at, at_flip)| {
            (*at as i64 == turn && *at_flip == flip).then_some(*transform)
        })
        .unwrap_or(VideoTransform::None)
}

/// `turned`: turned so, flipped as it was.
pub fn turned(transform: VideoTransform, turn: i64) -> VideoTransform {
    let (_, flip) = parts_of(transform);
    transform_of(turn, flip)
}

/// `flipped_parts`: flipped that way once more.
pub fn flipped_parts(turn: u32, was: Option<&str>, flip: &str) -> (u32, Option<&'static str>) {
    if was.is_none() {
        let named = if flip == FLIP_ACROSS {
            FLIP_ACROSS
        } else {
            FLIP_UP_DOWN
        };
        return (turn, Some(named));
    }
    if was == Some(flip) {
        return (turn, None);
    }
    ((turn + 180) % 360, None)
}

/// `flipped`.
pub fn flipped(transform: VideoTransform, flip: &str) -> VideoTransform {
    let (turn, was) = parts_of(transform);
    let (turn, was) = flipped_parts(turn, was, flip);
    transform_of(turn as i64, was)
}

/// The View mode's offered values, in upstream's order (upstream `VIEW_MODES`).
pub const VIEW_MODES: [VideoCellViewMode; 3] = [
    VideoCellViewMode::Fit,
    VideoCellViewMode::Fill,
    VideoCellViewMode::Stretch,
];

/// The values a View card's reset puts back, as a new video has them:
/// `view` is the mode, shape, turn and crop; `zoom` is the scale, anchor,
/// shift and zoom-to-cursor (upstream `VIEW_CARDS` over
/// `VIEW_GROUP_FIELDS`).
pub const VIEW_CARD_FIELDS: [&str; 7] = [
    "cell_view_mode",
    "aspect_ratio",
    "transform",
    "crop_ratio",
    "crop",
    "scale",
    "anchor",
];
/// The zoom card also resets the shift and its rule.
pub const ZOOM_CARD_FIELDS: [&str; 4] = ["scale", "anchor", "shift", "is_shift_past_edges"];

/// Whether a crop ratio string may be committed: `""` (the margins),
/// [`NO_CROP_RATIO`](crate::playlist::model::bounds::NO_CROP_RATIO) or a shape.
pub fn is_known_crop_ratio(value: &str) -> bool {
    value.is_empty() || value == crate::playlist::model::bounds::NO_CROP_RATIO || parse_aspect_ratio(value).is_some()
}

/// Whether an aspect string may be committed: `""` (the video's own from its
/// list), [`OWN_ASPECT_RATIO`](crate::playlist::model::bounds::OWN_ASPECT_RATIO) or
/// a shape.
pub fn is_known_aspect_ratio(value: &str) -> bool {
    value.is_empty()
        || value == crate::playlist::model::bounds::OWN_ASPECT_RATIO
        || parse_aspect_ratio(value).is_some()
}

/// The crop margins a frame allows: each margin leaves at least one pixel of
/// the frame, as upstream's `calc_crop_region` clamps it.
pub fn clamp_crop(frame_size: Option<(i64, i64)>, crop: VideoCrop) -> VideoCrop {
    let Some((width, height)) = frame_size else {
        return crop;
    };
    let width = width.max(1);
    let height = height.max(1);

    let left = crop.0[0].clamp(0, width - 1);
    let top = crop.0[1].clamp(0, height - 1);
    let right = crop.0[2].clamp(0, (width - 1).saturating_sub(left));
    let bottom = crop.0[3].clamp(0, (height - 1).saturating_sub(top));

    VideoCrop([left, top, right, bottom])
}

/// The largest left+right and top+bottom margins that leave a pixel.
pub fn crop_limits(frame_size: Option<(i64, i64)>) -> (i64, i64) {
    match frame_size {
        Some((width, height)) => (width.max(1) - 1, height.max(1) - 1),
        None => (0, 0),
    }
}

/// A shift value clamped to an `i32`-ish whole-pixel range: shifts are whole
/// frame pixels and the model's are `int`.
pub fn clamp_shift(shift: VideoShift) -> VideoShift {
    VideoShift([
        shift.0[0].clamp(-100_000, 100_000),
        shift.0[1].clamp(-100_000, 100_000),
    ])
}

/// The anchors in the 3 × 3 grid's reading order (top row first), which is
/// what the tab draws; upstream's `anchors()` lists them by name.
pub const ANCHOR_GRID: [VideoAnchor; 9] = [
    VideoAnchor::TopLeft,
    VideoAnchor::Top,
    VideoAnchor::TopRight,
    VideoAnchor::Left,
    VideoAnchor::Center,
    VideoAnchor::Right,
    VideoAnchor::BottomLeft,
    VideoAnchor::Bottom,
    VideoAnchor::BottomRight,
];

/// The picture scaling values, in upstream's menu order.
pub const PICTURE_SCALINGS: [PictureScaling; 2] = [PictureScaling::Smooth, PictureScaling::Pixelated];

/// Upstream's `new_video_view` defaults (`video_defaults/*`), the value a
/// reset puts the view back to.
pub fn default_view() -> ViewDefaults {
    ViewDefaults {
        cell_view_mode: VideoCellViewMode::Fill,
        aspect_ratio: String::new(),
        picture_scaling: PictureScaling::Smooth,
        crop: VideoCrop::default(),
        crop_ratio: String::new(),
        anchor: VideoAnchor::Center,
        shift: VideoShift::default(),
        is_shift_past_edges: false,
        scale: 1.0,
        is_zoom_to_cursor: false,
        transform: VideoTransform::None,
    }
}

/// The view fields the tab edits, as one value.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewDefaults {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quarter_turn_then_a_flip_is_the_expected_transform() {
        assert_eq!(transform_of(0, None), VideoTransform::None);
        assert_eq!(transform_of(90, None), VideoTransform::Rotate90);
        assert_eq!(transform_of(450, None), VideoTransform::Rotate90);
        assert_eq!(transform_of(0, Some(FLIP_ACROSS)), VideoTransform::Hflip);
        assert_eq!(transform_of(90, Some(FLIP_UP_DOWN)), VideoTransform::Antitranspose);
    }

    #[test]
    fn flipping_the_same_way_twice_is_back() {
        for transform in VideoTransform::ALL {
            assert_eq!(flipped(flipped(*transform, FLIP_ACROSS), FLIP_ACROSS), *transform);
        }
    }

    #[test]
    fn a_shapeless_ratio_is_not_committable() {
        assert!(is_known_aspect_ratio("16:9"));
        assert!(is_known_aspect_ratio(crate::playlist::model::bounds::OWN_ASPECT_RATIO));
        assert!(!is_known_aspect_ratio("abc"));
        assert!(is_known_crop_ratio(crate::playlist::model::bounds::NO_CROP_RATIO));
        assert!(!is_known_crop_ratio("16:0"));
    }
}
