//! Single Mode with a strip: the video shown big, and the others small in a
//! strip beside it — the pure part of upstream GridPlayer's
//! `gridplayer/utils/layout/strip.py` (commit `0d39520`), GPL-3.0-or-later.
//!
//! On Auto the strip runs along the right of a wide window and the bottom of
//! a tall one. Its videos are in lines along it, each tile of the videos'
//! shape, as many lines as it takes for them all to fit its length: the strip
//! gets wider for more videos rather than the videos smaller. The line
//! between the big video and the strip is moved by hand as the grid's are
//! (see [`StripLines`]), and where it is is kept as the strip's share of the
//! window.

use crate::layout::boxes::{Box, Weights};
use crate::layout::flow::DEFAULT_SHAPE;
use crate::layout::lines::{Line, SnapKind, Target, merged_targets};
use crate::playlist::enums::StripSide;

/// How many videos go along a line of the strip as it is at first: so big
/// they are (upstream `STRIP_PER_LINE`).
pub const STRIP_PER_LINE: usize = 4;

/// The most of the window the strip takes across it (upstream `STRIP_MOST`).
pub const STRIP_MOST: f64 = 0.4;

/// The least of the window the strip takes across it (upstream
/// `STRIP_LEAST`).
pub const STRIP_LEAST: f64 = 0.05;

/// Where the big video goes, and the strip's videos in their order; whether
/// the strip is beside the big one, else under or over it, and whether before
/// it (on its left, or over it); and its share of the window, across.
#[derive(Debug, Clone, PartialEq)]
pub struct Strip {
    /// Where the big video goes.
    pub main: Box,
    /// Where the strip's videos go, in their order.
    pub boxes: Vec<Box>,
    /// Whether the strip is beside the big video (else under or over it).
    pub is_side: bool,
    /// The strip's share of the window, across.
    pub share: f64,
    /// Whether the strip is before the big video (on its left, or over it).
    pub is_before: bool,
}

/// Whether the strip is beside the big video (else under or over it), and
/// whether before it (on its left, or over it), on this side.
pub fn strip_place(side: StripSide, width: u32, height: u32) -> (bool, bool) {
    match side {
        StripSide::Auto => (width >= height, false),
        StripSide::Right => (true, false),
        StripSide::Left => (true, true),
        StripSide::Top => (false, true),
        StripSide::Bottom => (false, false),
    }
}

/// The strip's share of the window that the lines' weights keep, `None`
/// where it is not moved by hand.
pub fn strip_share(weights: &Weights) -> Option<f64> {
    if weights.cols.len() != 2 {
        return None;
    }
    let least = weights.cols.iter().fold(f64::INFINITY, |a, &b| a.min(b));
    if least <= 0.0 {
        return None;
    }
    let total: f64 = weights.cols.iter().sum();
    Some(weights.cols[1] / total)
}

/// The weights that keep the strip's share of the window.
pub fn strip_weights(share: Option<f64>) -> Weights {
    match share {
        None => Weights::even(),
        Some(share) => Weights {
            cols: vec![1.0 - share, share],
            rows: Vec::new(),
            lines: Vec::new(),
        },
    }
}

/// The shape the strip's tiles have, width for height: in between the
/// videos', each counting as much (their geometric mean).
pub fn shape_of_strip(shapes: &[f64]) -> f64 {
    if shapes.is_empty() {
        return DEFAULT_SHAPE;
    }
    let log_sum: f64 = shapes.iter().map(|shape| shape.ln()).sum();
    (log_sum / shapes.len() as f64).exp()
}

/// The big video and a strip of `count` others, in an area of this size, the
/// strip on this side; the strip's tiles of this shape. The strip takes the
/// share of the window given, else as much as its videos take at
/// [`STRIP_PER_LINE`] to a line, from [`STRIP_LEAST`] to [`STRIP_MOST`] of it.
pub fn strip_layout(
    count: usize,
    width: u32,
    height: u32,
    shape: f64,
    share: Option<f64>,
    side: StripSide,
) -> Strip {
    // An area with no size yet, laid out as one of a pixel.
    let width = width.max(1);
    let height = height.max(1);
    let (is_side, is_before) = strip_place(side, width, height);
    let (along, across) = if is_side {
        (f64::from(height), f64::from(width))
    } else {
        (f64::from(width), f64::from(height))
    };
    let thickness_for_length = thickness_for_length(shape, is_side);

    let share = share_of(share, count, along, across, thickness_for_length);
    let thickness = share * across;

    let lines = line_count(count, thickness, along, thickness_for_length);
    let per_line = if count > 0 { count.div_ceil(lines) } else { 0 };
    let tile_across = thickness / lines as f64;
    let tile_along = (tile_across / thickness_for_length).min(along / per_line.max(1) as f64);

    let mut boxes = Vec::with_capacity(count);
    for index in 0..count {
        let line = index / per_line.max(1);
        let place = index % per_line.max(1);
        let in_line = per_line.min(count - line * per_line);
        // Each line in the middle of the strip's length.
        let start = (along - in_line as f64 * tile_along) / 2.0 + place as f64 * tile_along;
        let low = across - thickness + line as f64 * tile_across;
        boxes.push(box_(
            is_side,
            is_before,
            start / along,
            (start + tile_along) / along,
            low / across,
            (low + tile_across) / across,
        ));
    }

    let main = box_(is_side, is_before, 0.0, 1.0, 0.0, 1.0 - share);
    Strip {
        main,
        boxes,
        is_side,
        share,
        is_before,
    }
}

/// A tile's size across the strip, for its length along it.
fn thickness_for_length(shape: f64, is_side: bool) -> f64 {
    if is_side { shape } else { 1.0 / shape }
}

/// The share given, else as it is at first, from [`STRIP_LEAST`] to
/// [`STRIP_MOST`].
fn share_of(
    share: Option<f64>,
    count: usize,
    along: f64,
    across: f64,
    thickness_for_length: f64,
) -> f64 {
    let share = share
        .unwrap_or_else(|| default_share(count, along, across, thickness_for_length));
    share.clamp(STRIP_LEAST, STRIP_MOST)
}

/// The strip's share of the window, across, as it is at first: its videos
/// [`STRIP_PER_LINE`] to a line along it, in as many lines as that takes, at
/// most [`STRIP_MOST`] of it.
pub fn default_share(count: usize, along: f64, across: f64, thickness_for_length: f64) -> f64 {
    let lines = count.div_ceil(STRIP_PER_LINE).max(1);
    let thickness = lines as f64 * along / STRIP_PER_LINE as f64 * thickness_for_length;
    (thickness / across).clamp(STRIP_LEAST, STRIP_MOST)
}

/// The fewest lines its videos fit along the strip in, at their shape.
fn line_count(count: usize, thickness: f64, along: f64, thickness_for_length: f64) -> usize {
    for lines in 1..=count.max(1) {
        let length = count.div_ceil(lines) as f64 * thickness / lines as f64 / thickness_for_length;
        if length <= along * (1.0 + 1e-9) {
            return lines;
        }
    }
    count.max(1)
}

/// A box laid out with the strip after the big one, turned round for one
/// before.
fn box_(
    is_side: bool,
    is_before: bool,
    along_low: f64,
    along_high: f64,
    across_low: f64,
    across_high: f64,
) -> Box {
    let (across_low, across_high) = if is_before {
        (1.0 - across_high, 1.0 - across_low)
    } else {
        (across_low, across_high)
    };
    if is_side {
        Box::new(across_low, along_low, across_high, along_high)
    } else {
        Box::new(along_low, across_low, along_high, across_high)
    }
}

/// The line between the big video and the strip, to move by hand, as
/// [`crate::layout::lines::GridLines`] has the grid's.
#[derive(Debug, Clone)]
pub struct StripLines {
    /// The area's width in pixels.
    pub width: u32,
    /// The area's height in pixels.
    pub height: u32,
    count: usize,
    main_shape: Option<f64>,
    is_moved: bool,
    strip: Strip,
    line: Line,
    along: f64,
    across: f64,
    thickness_for_length: f64,
}

impl StripLines {
    /// The strip's edge of a strip of `count` videos in an area of this size.
    pub fn new(
        count: usize,
        width: u32,
        height: u32,
        shape: f64,
        main_shape: Option<f64>,
        share: Option<f64>,
        side: StripSide,
    ) -> Self {
        let strip = strip_layout(count, width, height, shape, share, side);
        let is_side = strip.is_side;
        let (along, across) = if is_side {
            (f64::from(height.max(1)), f64::from(width.max(1)))
        } else {
            (f64::from(width.max(1)), f64::from(height.max(1)))
        };
        StripLines {
            width,
            height,
            count,
            main_shape,
            is_moved: share.is_some(),
            line: Line::grid(is_side, 0),
            strip,
            along,
            across,
            thickness_for_length: thickness_for_length(shape, is_side),
        }
    }

    /// The line to drag.
    pub fn line(&self) -> Line {
        self.line
    }

    /// The strip as it is now.
    pub fn strip(&self) -> &Strip {
        &self.strip
    }

    /// The strip's share, should it be moved by hand; none for one as it is
    /// at first.
    pub fn weights(&self) -> Weights {
        strip_weights(if self.is_moved {
            Some(self.strip.share)
        } else {
            None
        })
    }

    /// Whether the strip is as it is at first.
    pub fn is_even(&self) -> bool {
        !self.is_moved
    }

    /// As it is at first.
    pub fn evened(&self, _line: Line) -> Weights {
        Weights::even()
    }

    /// Where the line is, in pixels from the area's left (top): the big
    /// video's size across.
    pub fn position(&self, _line: Line, weights: Option<&Weights>) -> i64 {
        let share = match weights {
            None => self.strip.share,
            Some(weights) => share_of(
                strip_share(weights),
                self.count,
                self.along,
                self.across,
                self.thickness_for_length,
            ),
        };
        crate::layout::boxes::python_round(self.turned((1.0 - share) * self.across))
    }

    /// Where the line is with the strip after the big one, for this side.
    fn turned(&self, position: f64) -> f64 {
        if self.strip.is_before {
            self.across - position
        } else {
            position
        }
    }

    /// Where the line goes from and to, across its cells, in pixels.
    pub fn span(&self, _line: Line) -> (i64, i64) {
        (0, crate::layout::boxes::python_round(self.along))
    }

    /// The line near a point, if it is this near.
    pub fn line_at(&self, x: f64, y: f64, reach: f64) -> Option<Line> {
        let along_line = if self.line.is_column { x } else { y };
        if (along_line - self.position(self.line, None) as f64).abs() > reach {
            return None;
        }
        Some(self.line)
    }

    /// The lines with the strip's edge moved to a position, in pixels.
    pub fn moved(&self, _line: Line, position: f64) -> Weights {
        let share = 1.0 - self.turned(position) / self.across;
        strip_weights(Some(share.clamp(STRIP_LEAST, STRIP_MOST)))
    }

    /// Where the big video just fits beside the strip, and where the strip's
    /// videos just fill its length, in one line or more.
    pub fn snaps(&self, _line: Line) -> Vec<Target> {
        let low = (1.0 - STRIP_MOST) * self.across;
        let high = (1.0 - STRIP_LEAST) * self.across;
        let mut targets: Vec<Target> = Vec::new();

        if let Some(main_shape) = self.main_shape {
            let main_for_along = if self.line.is_column {
                main_shape
            } else {
                1.0 / main_shape
            };
            targets.push(Target::new(self.along * main_for_along, SnapKind::Fits, -1));
        }

        for lines in 1..=self.count.max(1) {
            let per_line = self.count.div_ceil(lines);
            let thickness = self.along * self.thickness_for_length * lines as f64 / per_line as f64;
            targets.push(Target::new(self.across - thickness, SnapKind::Fits, 1));
        }

        let mut snapped: Vec<Target> = merged_targets_of(targets)
            .into_iter()
            .map(|target| self.turned_target(target))
            .filter(|target| low <= target.position && target.position <= high)
            .collect();
        snapped.sort_by(|a, b| {
            a.position
                .partial_cmp(&b.position)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        snapped
    }

    fn turned_target(&self, target: Target) -> Target {
        if !self.strip.is_before {
            return target;
        }
        Target::new(self.across - target.position, target.kind, -target.side)
    }
}

/// [`merged_targets`] on owned targets.
fn merged_targets_of(targets: Vec<Target>) -> Vec<Target> {
    let places: Vec<(f64, SnapKind, i32)> = targets
        .into_iter()
        .map(|target| (target.position, target.kind, target.side))
        .collect();
    merged_targets(&places)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_window_puts_the_strip_on_the_right() {
        let strip = strip_layout(1, 1280, 720, 16.0 / 9.0, None, StripSide::Auto);
        assert!(strip.is_side);
        assert!(!strip.is_before);
        assert!((strip.main.right - (1.0 - strip.share)).abs() < 1e-12);
        assert_eq!(strip.boxes.len(), 1);
        assert!((strip.boxes[0].left - strip.main.right).abs() < 1e-12);
    }

    #[test]
    fn a_tall_window_puts_the_strip_at_the_bottom() {
        let strip = strip_layout(2, 720, 1280, 16.0 / 9.0, None, StripSide::Auto);
        assert!(!strip.is_side);
        assert!(!strip.is_before);
        assert!((strip.main.bottom - (1.0 - strip.share)).abs() < 1e-12);
    }

    #[test]
    fn the_share_is_clamped_to_the_upstream_limits() {
        let strip = strip_layout(1, 1280, 720, 16.0 / 9.0, Some(0.9), StripSide::Right);
        assert_eq!(strip.share, STRIP_MOST);
        let strip = strip_layout(1, 1280, 720, 16.0 / 9.0, Some(0.001), StripSide::Right);
        assert_eq!(strip.share, STRIP_LEAST);
    }

    #[test]
    fn a_left_strip_is_before_the_big_video() {
        let strip = strip_layout(1, 1280, 720, 16.0 / 9.0, Some(0.25), StripSide::Left);
        assert!(strip.is_side);
        assert!(strip.is_before);
        assert!((strip.main.left - 0.25).abs() < 1e-12);
        assert_eq!(strip.boxes[0].left, 0.0);
    }

    #[test]
    fn strip_weights_round_trip_a_share() {
        let weights = strip_weights(Some(0.3));
        assert_eq!(strip_share(&weights), Some(0.3));
        assert_eq!(strip_share(&Weights::even()), None);
    }

    #[test]
    fn the_strip_edge_snaps_where_the_big_video_fits() {
        let lines = StripLines::new(3, 1280, 720, 16.0 / 9.0, Some(16.0 / 9.0), None, StripSide::Right);
        let position = lines.position(lines.line(), None);
        // The default share of three clips in a 1280 x 720 window.
        assert!(position > 0);
        let targets = lines.snaps(lines.line());
        assert!(!targets.is_empty());
        assert!(targets.iter().all(|target| target.kind == SnapKind::Fits));
    }

    #[test]
    fn the_strip_edge_moves_within_the_upstream_limits() {
        let lines = StripLines::new(1, 1280, 720, 16.0 / 9.0, None, None, StripSide::Right);
        let weights = lines.moved(lines.line(), 2000.0);
        assert_eq!(strip_share(&weights), Some(STRIP_LEAST));
        let weights = lines.moved(lines.line(), -2000.0);
        assert_eq!(strip_share(&weights), Some(STRIP_MOST));
    }
}
