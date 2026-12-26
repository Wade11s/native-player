//! What a screenshot is of: the frame cut to the part on show.
//!
//! Port of upstream `ScreenshotView.cut` / `ScreenshotView._reshaped`
//! (`gridplayer/utils/screenshots.py`, GPL-3.0-or-later), which calls the
//! geometry helpers in `aspect_calc.py`. Those helpers are
//! [`crate::geometry`]'s port (P1.5, issue #11) and are used from here
//! **unchanged**, so the picture a screenshot keeps is the picture the cell
//! shows and there is only one copy of the placement arithmetic.
//!
//! The rect and size are in **image pixels** of the captured frame. Upstream's
//! `size` is the pane in points; `frame_size` is the frame in video pixels
//! (`(0, 0)` when unknown, in which case the image's own size is used), and
//! `pixel_aspect` is the sample aspect ratio. A whole-frame rect becomes
//! `None` (nothing to cut), as does an unchanged size.

use crate::geometry::arith::round_i64;
use crate::geometry::{
    VideoTransform, ViewParams, calc_crop_region, calc_full_pixel_shape, calc_view_borders,
};

/// How a frame is on show, for making a screenshot the same picture.
#[derive(Debug, Clone, PartialEq)]
pub struct ScreenshotView {
    /// The pane's size, in points (upstream `ScreenshotView.size`).
    pub size: (i64, i64),
    /// What to cut the frame down to, or `None` for the whole of it.
    pub view: Option<ViewParams>,
    /// The transform the view is worked out with.
    pub transform: Option<VideoTransform>,
    /// The frame's size in video pixels, `(0, 0)` when it is not known.
    pub frame_size: (i64, i64),
    /// How wide a frame pixel is for its height.
    pub pixel_aspect: f64,
}

/// What to keep of an image: `(rect, new_size)`, either `None` where it is
/// already fine.
pub type Cut = (Option<[i64; 4]>, Option<[i64; 2]>);

impl ScreenshotView {
    /// What of an image this size to keep, and what size to make it.
    pub fn cut(&self, width: i64, height: i64) -> Cut {
        if width <= 0 || height <= 0 {
            return (None, None);
        }

        let Some(view) = self.view.as_ref() else {
            return (None, self.reshaped((width, height), (width, height)));
        };

        let frame = if self.frame_size.0 != 0 && self.frame_size.1 != 0 {
            self.frame_size
        } else {
            (width, height)
        };

        let borders = calc_view_borders(
            frame,
            (self.size.0 as f64, self.size.1 as f64),
            view,
            self.transform,
            self.pixel_aspect,
        );
        let (x, y, cut_w, cut_h) = calc_crop_region(frame, borders);

        let scale_x = width as f64 / frame.0 as f64;
        let scale_y = height as f64 / frame.1 as f64;
        let rect = [
            round_i64(x as f64 * scale_x),
            round_i64(y as f64 * scale_y),
            round_i64(cut_w as f64 * scale_x).max(1),
            round_i64(cut_h as f64 * scale_y).max(1),
        ];

        let rect = if rect == [0, 0, width, height] {
            None
        } else {
            Some(rect)
        };

        let cut_size = match rect {
            Some([_, _, rect_w, rect_h]) => (rect_w, rect_h),
            None => (width, height),
        };

        let new_size = self.reshaped((cut_w, cut_h), cut_size);
        (rect, new_size)
    }

    /// The size a cut this many video pixels is, `None` if it is that.
    fn reshaped(&self, size: (i64, i64), cut_size: (i64, i64)) -> Option<[i64; 2]> {
        let (mut width, mut height) = size;
        let (frame_w, frame_h) = self.frame_size;

        if frame_w > 0 && frame_h > 0 {
            let (full_x, full_y) =
                calc_full_pixel_shape(self.frame_size, self.transform, self.pixel_aspect);
            width = round_i64(width as f64 * full_x).max(1);
            height = round_i64(height as f64 * full_y).max(1);
        }

        if (width, height) == cut_size {
            None
        } else {
            Some([width, height])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::VideoCellViewMode;

    fn view(mode: VideoCellViewMode) -> ViewParams {
        ViewParams {
            cell_view_mode: mode,
            ..ViewParams::default()
        }
    }

    #[test]
    fn no_view_keeps_the_whole_frame() {
        let screenshot = ScreenshotView {
            size: (1920, 1080),
            view: None,
            transform: Some(VideoTransform::None),
            frame_size: (0, 0),
            pixel_aspect: 1.0,
        };
        assert_eq!(screenshot.cut(1920, 1080), (None, None));
        assert_eq!(screenshot.cut(0, 0), (None, None));
    }

    #[test]
    fn fill_in_a_wider_pane_cuts_the_sides_off() {
        let screenshot = ScreenshotView {
            size: (800, 600),
            view: Some(view(VideoCellViewMode::Fill)),
            transform: Some(VideoTransform::None),
            frame_size: (1920, 1080),
            pixel_aspect: 1.0,
        };
        // Upstream oracle `cut_cases[0]`: fill keeps 1440 of the 1920 width.
        assert_eq!(screenshot.cut(1920, 1080), (Some([240, 0, 1440, 1080]), None));
    }

    #[test]
    fn a_rotated_frame_is_cut_to_its_turned_picture_and_reshaped() {
        // Upstream oracle: `default_vp`, pane 800x600, frame 1920x1080,
        // rotate_90, image 1920x1080.
        let screenshot = ScreenshotView {
            size: (800, 600),
            view: Some(view(VideoCellViewMode::Fill)),
            transform: Some(VideoTransform::Rotate90),
            frame_size: (1920, 1080),
            pixel_aspect: 1.0,
        };
        assert_eq!(
            screenshot.cut(1920, 1080),
            (Some([0, 312, 1920, 456]), Some([1080, 811]))
        );
    }

    #[test]
    fn a_smaller_image_of_the_same_frame_cuts_in_image_pixels() {
        // The same view at half the image's size: the cut scales with it and
        // the reshape doubles it back to video pixels (upstream oracle).
        let screenshot = ScreenshotView {
            size: (800, 600),
            view: Some(view(VideoCellViewMode::Fill)),
            transform: Some(VideoTransform::None),
            frame_size: (1920, 1080),
            pixel_aspect: 1.0,
        };
        assert_eq!(
            screenshot.cut(960, 540),
            (Some([120, 0, 720, 540]), Some([1440, 1080]))
        );
    }
}
