//! The values the geometry works in: a view's parameters, a rectangle, a
//! placement — upstream `ViewParams`, `Rect`, `ViewPlacement`, `AxisPlace`
//! and `SharedView`.
//!
//! The enums and the two named tuples the `.gpls` format already owns are
//! reused from [`crate::playlist`], so a view read from a playlist file can be
//! handed to [`crate::geometry::compute_picture_layout`] without translation
//! and there is only ever one `VideoTransform` to keep in step.

use crate::playlist::enums::{VideoAnchor, VideoCellViewMode, VideoTransform};
use crate::playlist::model::{VideoCrop, VideoShift};

/// The smallest a zoom may be: the fit itself (upstream `MIN_SCALE`).
pub const MIN_SCALE: f64 = 1.0;
/// The largest a zoom may be (upstream `MAX_SCALE`).
pub const MAX_SCALE: f64 = 10.0;
/// How far one move takes the picture: this share of the part on show
/// (upstream `SHIFT_STEP`).
pub const SHIFT_STEP: f64 = 0.05;
/// `fill_limit` meaning "Fill may cut off as much as it likes"
/// (upstream `NO_FILL_LIMIT`).
pub const NO_FILL_LIMIT: i64 = 100;
/// The widest an aspect ratio may make a picture (upstream `_MAX_ASPECT_RATIO`).
pub const MAX_ASPECT_RATIO: f64 = 10.0;
/// The tallest an aspect ratio may make a picture
/// (upstream `_MIN_ASPECT_RATIO`, `1 / _MAX_ASPECT_RATIO`).
pub const MIN_ASPECT_RATIO: f64 = 1.0 / MAX_ASPECT_RATIO;

/// How a video is fitted into its pane, as one value: upstream `ViewParams`.
///
/// `shift` is in whole frame pixels from the anchor's place (positive right
/// and down); `scale` multiplies the fit; `crop` is frame pixels per side, in
/// the orientation the picture is shown in; `aspect_ratio` and `crop_ratio`
/// are the strings the user picked (`"16:9"`, `"2.35:1"`, empty for none) and
/// the two `is_*_listed` flags say a value came from the video's list rather
/// than from a pick. `crop_ratio`, when set, **replaces** the margins — the
/// model rule is "one or the other, never both".
#[derive(Debug, Clone, PartialEq)]
pub struct ViewParams {
    /// How the picture is fitted into the pane.
    pub cell_view_mode: VideoCellViewMode,
    /// The zoom, `1.0` at the fit, up to [`MAX_SCALE`].
    pub scale: f64,
    /// The margins to cut off the frame, in frame pixels.
    pub crop: VideoCrop,
    /// What the picture is anchored to in the pane.
    pub anchor: VideoAnchor,
    /// Where the picture stands from the anchor, in frame pixels.
    pub shift: VideoShift,
    /// Whether the shift may take the picture past the pane's edges.
    pub is_shift_past_edges: bool,
    /// The shape the picture is shown in, `""` for its own.
    pub aspect_ratio: String,
    /// The shape the picture is cut to, `""` for the margins' own.
    pub crop_ratio: String,
    /// Whether the aspect ratio above came from the video's list.
    pub is_aspect_ratio_listed: bool,
    /// Whether the crop ratio above came from the video's list.
    pub is_crop_ratio_listed: bool,
    /// With Fill, the most of the picture it may lose, as a percentage.
    pub fill_limit: i64,
}

impl Default for ViewParams {
    fn default() -> Self {
        Self {
            cell_view_mode: VideoCellViewMode::Fill,
            scale: 1.0,
            crop: VideoCrop::default(),
            anchor: VideoAnchor::Center,
            shift: VideoShift::default(),
            is_shift_past_edges: false,
            aspect_ratio: String::new(),
            crop_ratio: String::new(),
            is_aspect_ratio_listed: false,
            is_crop_ratio_listed: false,
            fill_limit: NO_FILL_LIMIT,
        }
    }
}

impl ViewParams {
    /// The same view with another shift (upstream `view._replace(shift=…)`).
    pub fn with_shift(&self, shift: VideoShift) -> Self {
        Self {
            shift,
            ..self.clone()
        }
    }

    /// The same view with another scale and anchor (upstream
    /// `view._replace(scale=…, anchor=…)`).
    pub fn with_scale_anchor(&self, scale: f64, anchor: VideoAnchor) -> Self {
        Self {
            scale,
            anchor,
            ..self.clone()
        }
    }

    /// The same view with another scale (upstream `view._replace(scale=…)`).
    pub fn with_scale(&self, scale: f64) -> Self {
        Self {
            scale,
            ..self.clone()
        }
    }
}

/// A rectangle in pixels or points, `(x, y, width, height)`: upstream's
/// `Rect` tuple and the `source`/`target` of a [`ViewPlacement`].
///
/// `source` rects are in frame pixels, `target` rects in pane pixels (points,
/// on our side of the fence — the arithmetic is the same and the caller puts
/// the result in points).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    /// The left edge.
    pub x: f64,
    /// The top edge.
    pub y: f64,
    /// The width (positive; a picture is never inside out).
    pub width: f64,
    /// The height (positive).
    pub height: f64,
}

impl Rect {
    /// A rectangle from its parts.
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// The right edge (exclusive).
    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    /// The bottom edge (exclusive).
    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    /// Whether both sides are positive, so there is something to draw.
    pub fn is_positive(&self) -> bool {
        self.width > 0.0 && self.height > 0.0
    }
}

/// What of a frame is on show, and where in the pane it goes: upstream
/// `ViewPlacement`.
///
/// `source` is in frame pixels, `target` in pane pixels: the target is the
/// picture clipped to the pane, and the source is exactly the part of the
/// frame that lands in it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewPlacement {
    /// The part of the frame on show, in frame pixels.
    pub source: Rect,
    /// Where it goes in the pane, in pane pixels, clipped to the pane.
    pub target: Rect,
}

/// Where a picture stands on one axis of its pane: upstream `AxisPlace`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AxisPlace {
    /// Whether the value is the point of the picture at the pane's middle,
    /// or where in the room beside the picture it stands.
    pub is_middle: bool,
    /// Of the picture's length, or of the room's.
    pub share: f64,
}

/// A video's view of its picture, for other videos to show theirs alike:
/// upstream `SharedView`.
#[derive(Debug, Clone, PartialEq)]
pub struct SharedView {
    /// The video's own view, its shift where the picture really stands.
    pub view: ViewParams,
    /// The frame's size, in frame pixels.
    pub frame_size: (i64, i64),
    /// The pane's size, in pane pixels.
    pub pane_size: (f64, f64),
    /// The transform the picture is shown with.
    pub transform: Option<VideoTransform>,
    /// Where the picture stands across.
    pub place_x: AxisPlace,
    /// Where the picture stands down.
    pub place_y: AxisPlace,
    /// How wide a frame pixel is shown for its height.
    pub pixel_aspect: f64,
}

/// Where an anchor puts the picture in the room it has, per axis: 0 against
/// the left or top edge, 1 against the right or bottom one (upstream
/// `_ANCHOR_POSITIONS`).
pub const fn anchor_position(anchor: VideoAnchor) -> (f64, f64) {
    match anchor {
        VideoAnchor::Center => (0.5, 0.5),
        VideoAnchor::Top => (0.5, 0.0),
        VideoAnchor::Bottom => (0.5, 1.0),
        VideoAnchor::Left => (0.0, 0.5),
        VideoAnchor::Right => (1.0, 0.5),
        VideoAnchor::TopLeft => (0.0, 0.0),
        VideoAnchor::TopRight => (1.0, 0.0),
        VideoAnchor::BottomLeft => (0.0, 1.0),
        VideoAnchor::BottomRight => (1.0, 1.0),
    }
}

/// Whether a transform turns the picture on its side, so its frame is drawn
/// squeezed into the unrotated one (upstream `ROTATION_TRANSFORMS`).
pub fn is_rotation(transform: Option<VideoTransform>) -> bool {
    matches!(
        transform,
        Some(
            VideoTransform::Rotate90
                | VideoTransform::Rotate270
                | VideoTransform::Transpose
                | VideoTransform::Antitranspose
        )
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_view_is_upstreams_default_view() {
        let view = ViewParams::default();

        assert_eq!(view.cell_view_mode, VideoCellViewMode::Fill);
        assert_eq!(view.scale, MIN_SCALE);
        assert_eq!(view.crop.0, [0, 0, 0, 0]);
        assert_eq!(view.anchor, VideoAnchor::Center);
        assert_eq!(view.shift.0, [0, 0]);
        assert!(!view.is_shift_past_edges);
        assert_eq!(view.aspect_ratio, "");
        assert_eq!(view.crop_ratio, "");
        assert!(!view.is_aspect_ratio_listed);
        assert!(!view.is_crop_ratio_listed);
        assert_eq!(view.fill_limit, NO_FILL_LIMIT);
    }

    #[test]
    fn min_aspect_ratio_is_the_inverse_of_the_max() {
        assert_eq!(MIN_ASPECT_RATIO, 0.1);
        assert_eq!(MAX_ASPECT_RATIO, 10.0);
    }

    #[test]
    fn every_anchor_has_a_distinct_place() {
        let mut places: Vec<(u64, u64)> = VideoAnchor::ALL
            .iter()
            .map(|anchor| {
                let (x, y) = anchor_position(*anchor);
                (x.to_bits(), y.to_bits())
            })
            .collect();

        places.sort_unstable();
        places.dedup();

        assert_eq!(places.len(), 9, "the nine anchors must not overlap");
        assert_eq!(anchor_position(VideoAnchor::Center), (0.5, 0.5));
        assert_eq!(anchor_position(VideoAnchor::TopLeft), (0.0, 0.0));
        assert_eq!(anchor_position(VideoAnchor::BottomRight), (1.0, 1.0));
    }

    #[test]
    fn rotations_are_the_four_that_swap_the_frame() {
        for transform in VideoTransform::ALL {
            let expected = matches!(
                transform,
                VideoTransform::Rotate90
                    | VideoTransform::Rotate270
                    | VideoTransform::Transpose
                    | VideoTransform::Antitranspose
            );

            assert_eq!(is_rotation(Some(*transform)), expected, "{transform}");
        }

        assert!(!is_rotation(None));
    }
}
