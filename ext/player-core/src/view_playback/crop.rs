//! The Crop Ratio dialog's math: the margins that cut a frame to a shape.
//!
//! Reuses #11's `crate::geometry::shape::calc_ratio_crop` — the faithful port
//! of upstream `utils/aspect_calc.calc_ratio_crop` — rather than duplicating
//! it (ADR `0014`). What this module adds is the dialog's own value type and
//! the model rule that a crop ratio and custom margins are mutually exclusive
//! (`Video::normalize`, `models/video.py` `_crop_one_way`): setting a shape
//! clears the margins, setting margins clears the shape.
//!
//! The unit is **frame pixels per side** (upstream's `VideoCrop(Left, Top,
//! Right, Bottom)`, the same unit `geometry::shape::calc_ratio_crop` returns),
//! never a percentage — the tab's labels say `px`.

use crate::geometry::shape::calc_ratio_crop;
use crate::playlist::enums::VideoTransform;
use crate::playlist::model::VideoCrop;
use crate::playlist::model::bounds;

/// What applying a ratio does: the margins it cuts and the shape it records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RatioCrop {
    /// The margins, in frame pixels per side.
    pub crop: VideoCrop,
    /// The shape recorded on the video (`""` when the ratio was not a shape).
    pub crop_ratio: String,
}

/// The margins that cut `frame_size` to `ratio`, as the dialog shows them
/// before Apply.
///
/// An unknown or empty ratio, or a frame that is not known, answers no
/// margins; the dialog still offers the shape's presets, and the model only
/// records what `parse_aspect_ratio` accepts.
pub fn margins_for_ratio(
    frame_size: Option<(i64, i64)>,
    transform: VideoTransform,
    ratio: &str,
) -> RatioCrop {
    let Some((width, height)) = frame_size else {
        return RatioCrop {
            crop: VideoCrop::default(),
            crop_ratio: String::new(),
        };
    };
    if width <= 0 || height <= 0 {
        return RatioCrop {
            crop: VideoCrop::default(),
            crop_ratio: String::new(),
        };
    }

    if crate::geometry::shape::parse_aspect_ratio(ratio).is_none() {
        return RatioCrop {
            crop: VideoCrop::default(),
            crop_ratio: String::new(),
        };
    }

    let crop = calc_ratio_crop((width, height), Some(transform), ratio, 1.0);

    RatioCrop {
        crop,
        crop_ratio: ratio.to_owned(),
    }
}

/// The view change a crop commit makes, applying upstream's exclusivity both
/// ways: a shape clears the margins; margins clear the shape.
pub fn apply_ratio(current: &VideoCrop, ratio: &RatioCrop) -> (VideoCrop, String) {
    let _ = current;
    if ratio.crop_ratio.is_empty() {
        return (VideoCrop::default(), String::new());
    }
    (VideoCrop::default(), ratio.crop_ratio.clone())
}

/// The value a "no crop" preset records: no shape and no margins.
pub fn cleared() -> (VideoCrop, String) {
    (VideoCrop::default(), bounds::NO_CROP_RATIO.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cinema_ratio_cuts_a_1080p_frame_evenly_top_and_bottom() {
        let margins = margins_for_ratio(Some((1920, 1080)), VideoTransform::None, "2.35:1");
        assert_eq!(margins.crop, VideoCrop([0, 131, 0, 132]));
        assert_eq!(margins.crop_ratio, "2.35:1");
    }

    #[test]
    fn a_square_ratio_cuts_a_landscape_frame_at_the_sides() {
        let margins = margins_for_ratio(Some((1920, 1080)), VideoTransform::None, "1:1");
        assert_eq!(margins.crop, VideoCrop([420, 0, 420, 0]));
    }

    #[test]
    fn an_unknown_ratio_cuts_nothing() {
        let margins = margins_for_ratio(Some((1920, 1080)), VideoTransform::None, "abc");
        assert_eq!(margins.crop, VideoCrop::default());
    }

    #[test]
    fn a_shape_clears_the_margins() {
        let ratio = margins_for_ratio(Some((1920, 1080)), VideoTransform::None, "16:9");
        assert_eq!(
            apply_ratio(&VideoCrop([10, 20, 30, 40]), &ratio),
            (VideoCrop::default(), "16:9".to_owned())
        );
    }
}
