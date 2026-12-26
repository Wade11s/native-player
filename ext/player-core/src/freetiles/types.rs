//! Free Tiles' pure value types: a tile on the page, a guide line, the gap
//! between two tiles, a place a tile can be put back to, and which edges a
//! tile is held by.
//!
//! Ported from upstream GridPlayer's `gridplayer/utils/layout/free_tiles.py`
//! (commit `0d39520`), GPL-3.0-or-later, with the same numbers and the same
//! degenerate cases. [`Rect`] is upstream's `Rect`: a tile on the page, in
//! the page's pixels as it is shown. Shares of the page are
//! [`crate::layout::boxes::Box`], the same type P1.4 uses, so a box from Free
//! Tiles and a box from Auto mean the same thing.

use crate::layout::boxes::Box;

/// Two edges this near, in pixels, are taken to be in line, and a tile this
/// far into another is not taken to be over it (upstream `_NEAR`).
pub const NEAR: f64 = 0.5;

/// Off the page, or into another tile, by no more than this, in pixels, a
/// tile is not (upstream `_HAIR`).
pub const HAIR: f64 = 1e-6;

/// Two tiles this far into each other on a page one high are not taken to be
/// one over the other (upstream `_NEAR_SHARE`).
pub const NEAR_SHARE: f64 = 5e-4;

/// A tile this near a shape, as the log of the two's ratio, is taken to be
/// it: about 1% (upstream `_SHAPE_NEAR`).
pub const SHAPE_NEAR: f64 = 0.01;

/// How many halvings a move cut short at a tile in the way is looked for in
/// (upstream `_STEPS`).
pub const STEPS: usize = 16;

/// How much smaller, together, the locked tiles are made in a window of
/// another shape where they would go over each other (upstream
/// `HOME_SHRINKS`).
pub const HOME_SHRINKS: [f64; 6] = [1.0, 0.9, 0.8, 0.7, 0.6, 0.5];

/// A new video goes where there is room for a tile at least this much of the
/// size the others have, along its width (upstream `ROOM_SHARE`).
pub const ROOM_SHARE: f64 = 0.5;

/// Where a tile grows from, as shares of its width and height: its middle
/// first, then its corners and the middles of its sides (upstream
/// `_ANCHORS`).
pub const ANCHORS: [(f64, f64); 9] = [
    (0.5, 0.5),
    (0.0, 0.0),
    (0.0, 0.5),
    (0.0, 1.0),
    (0.5, 0.0),
    (0.5, 1.0),
    (1.0, 0.0),
    (1.0, 0.5),
    (1.0, 1.0),
];

/// A tile on the page, in the page's pixels as it is shown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    /// Left edge.
    pub left: f64,
    /// Top edge.
    pub top: f64,
    /// Right edge.
    pub right: f64,
    /// Bottom edge.
    pub bottom: f64,
}

impl Rect {
    /// A rect from its four edges.
    pub const fn new(left: f64, top: f64, right: f64, bottom: f64) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    /// The page itself: from nought to this size.
    pub const fn page(width: f64, height: f64) -> Self {
        Self::new(0.0, 0.0, width, height)
    }

    /// Its width.
    pub fn width(self) -> f64 {
        self.right - self.left
    }

    /// Its height.
    pub fn height(self) -> f64 {
        self.bottom - self.top
    }

    /// The middle across.
    pub fn center_x(self) -> f64 {
        (self.left + self.right) / 2.0
    }

    /// The middle down.
    pub fn center_y(self) -> f64 {
        (self.top + self.bottom) / 2.0
    }

    /// A box as shares of an area, in the area's pixels.
    pub fn of_box(b: Box, area: Rect) -> Self {
        Self::new(
            area.left + b.left * area.width(),
            area.top + b.top * area.height(),
            area.left + b.right * area.width(),
            area.top + b.bottom * area.height(),
        )
    }

    /// As shares of an area of this size at nought.
    pub fn as_box(self, width: f64, height: f64) -> Box {
        Box::new(
            self.left / width,
            self.top / height,
            self.right / width,
            self.bottom / height,
        )
    }

    /// Moved by this much.
    pub fn moved(self, dx: f64, dy: f64) -> Self {
        Self::new(
            self.left + dx,
            self.top + dy,
            self.right + dx,
            self.bottom + dy,
        )
    }

    /// Whether the two are over each other by more than the margin.
    pub fn overlaps(self, other: Rect, margin: f64) -> bool {
        self.left < other.right - margin
            && self.right > other.left + margin
            && self.top < other.bottom - margin
            && self.bottom > other.top + margin
    }

    /// Whether the two are over each other by more than [`NEAR`], which is
    /// what upstream's default margin is.
    pub fn overlaps_near(self, other: Rect) -> bool {
        self.overlaps(other, NEAR)
    }

    /// Whether all of it is within the other, to a hair.
    pub fn is_inside(self, other: Rect) -> bool {
        self.left >= other.left - HAIR
            && self.top >= other.top - HAIR
            && self.right <= other.right + HAIR
            && self.bottom <= other.bottom + HAIR
    }

    /// Whether the two share any of their height: one is beside the other,
    /// if not over it.
    pub fn is_across(self, other: Rect) -> bool {
        self.top < other.bottom - NEAR && self.bottom > other.top + NEAR
    }

    /// Whether the two share any of their width.
    pub fn is_along(self, other: Rect) -> bool {
        self.left < other.right - NEAR && self.right > other.left + NEAR
    }

    /// Where it begins and ends across (`is_column`), or down.
    pub fn span(self, is_column: bool) -> (f64, f64) {
        if is_column {
            (self.left, self.right)
        } else {
            (self.top, self.bottom)
        }
    }

    /// Its middle across (`is_column`), or down.
    pub fn middle(self, is_column: bool) -> f64 {
        if is_column {
            self.center_x()
        } else {
            self.center_y()
        }
    }

    /// Whether one is beside the other, if not over it: across
    /// (`is_column`), or one above the other.
    pub fn is_beside(self, other: Rect, is_column: bool) -> bool {
        if is_column {
            self.is_across(other)
        } else {
            self.is_along(other)
        }
    }

    /// The same rect, with one edge moved: upstream's `_replace`, for the
    /// four edges a tile is cut along.
    pub fn with_left(self, left: f64) -> Self {
        Self { left, ..self }
    }

    /// The same rect with its top moved.
    pub fn with_top(self, top: f64) -> Self {
        Self { top, ..self }
    }

    /// The same rect with its right moved.
    pub fn with_right(self, right: f64) -> Self {
        Self { right, ..self }
    }

    /// The same rect with its bottom moved.
    pub fn with_bottom(self, bottom: f64) -> Self {
        Self { bottom, ..self }
    }

    /// Whether it is finite all round: a JS bridge never gets an invalid
    /// number, and a comparison never quietly sees a NaN.
    pub fn is_finite(self) -> bool {
        self.left.is_finite() && self.top.is_finite() && self.right.is_finite() && self.bottom.is_finite()
    }

    /// The four edges, as a bridge or a test reads them.
    pub fn to_array(self) -> [f64; 4] {
        [self.left, self.top, self.right, self.bottom]
    }

    /// A rect from four edges, as the bridge passes them.
    pub fn from_array(edges: [f64; 4]) -> Self {
        Self::new(edges[0], edges[1], edges[2], edges[3])
    }
}

/// What a tile is in line with: another tile beside it, edge to edge;
/// another's edge, or middle, with its own; the page's edge, the page's
/// middle with an edge, or with its own middle; or where it started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GuideKind {
    /// Another tile beside it, edge to edge.
    Touching,
    /// Another's edge with its own.
    Edges,
    /// Another's middle with its own.
    Middles,
    /// The page's edge.
    PageEdge,
    /// The page's middle with an edge.
    PageMiddle,
    /// The page's middle with its own middle.
    Centered,
    /// Where it started.
    Start,
}

impl GuideKind {
    /// The name the bridge and the tests use (upstream's `GuideKind` name).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Touching => "TOUCHING",
            Self::Edges => "EDGES",
            Self::Middles => "MIDDLES",
            Self::PageEdge => "PAGE_EDGE",
            Self::PageMiddle => "PAGE_MIDDLE",
            Self::Centered => "CENTERED",
            Self::Start => "START",
        }
    }

    /// Every kind, in upstream's declaration order.
    pub const ALL: [Self; 7] = [
        Self::Touching,
        Self::Edges,
        Self::Middles,
        Self::PageEdge,
        Self::PageMiddle,
        Self::Centered,
        Self::Start,
    ];

    /// What snapping a tile to this line is told by (upstream
    /// `_GUIDE_SNAPS`).
    pub fn snap(self) -> crate::playlist::enums::TileSnap {
        use crate::playlist::enums::TileSnap;
        match self {
            Self::Touching | Self::Edges => TileSnap::TileEdges,
            Self::Middles => TileSnap::TileMiddles,
            Self::PageEdge => TileSnap::WindowEdges,
            Self::PageMiddle | Self::Centered => TileSnap::WindowMiddle,
            Self::Start => TileSnap::OldPlace,
        }
    }
}

/// A line a tile moved is in line with, to be shown while it is: a column's
/// at `position` from `start` to `end`, a row's the other way, in the page's
/// pixels. `points` are where along it the tiles' corners are, or their
/// edges' middles, that are in line.
#[derive(Debug, Clone, PartialEq)]
pub struct Guide {
    /// Whether it is a column (else a row).
    pub is_column: bool,
    /// Where it is across (or down).
    pub position: f64,
    /// Where it begins along.
    pub start: f64,
    /// Where it ends along.
    pub end: f64,
    /// What it is.
    pub kind: GuideKind,
    /// Where along it the tiles' corners are in line (not compared).
    pub points: Vec<f64>,
}

/// The room between a tile and the next beside it, or the page's edge
/// (`is_page`): side to side (`is_column`), from `start` to `end`, along the
/// height they share, from `low` to `high`; else from `start` to `end` along
/// the width they share. In the page's pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gap {
    /// Whether it runs side to side.
    pub is_column: bool,
    /// Where it begins across (or down).
    pub start: f64,
    /// Where it ends across (or down).
    pub end: f64,
    /// The low end of what the two share.
    pub low: f64,
    /// The high end of what the two share.
    pub high: f64,
    /// Whether it is by the page's edge.
    pub is_page: bool,
}

impl Gap {
    /// How wide it is.
    pub fn size(self) -> f64 {
        self.end - self.start
    }

    /// Where it is shown, across: in the middle of what they share.
    pub fn position(self) -> f64 {
        (self.low + self.high) / 2.0
    }

    /// The part of the page it covers.
    pub fn area(self) -> Rect {
        if self.is_column {
            Rect::new(self.start, self.low, self.end, self.high)
        } else {
            Rect::new(self.low, self.start, self.high, self.end)
        }
    }
}

/// Where a tile was, to be put back there: as shares of the whole area it
/// was shown in, how many tiles were behind it, and where the others were
/// then, on a page one high of the area's shape.
#[derive(Debug, Clone, PartialEq)]
pub struct TilePlace {
    /// Its edges as shares of the area.
    pub box_shape: Box,
    /// How many tiles were behind it.
    pub depth: usize,
    /// Whether it was locked.
    pub is_locked: bool,
    /// The page's width over its height then.
    pub shape: f64,
    /// Where the others were then.
    pub others: Vec<(String, Rect)>,
}

/// Which edges a tile is held by: -1 the left (top), 1 the right (bottom), 0
/// neither, for x and for y. Neither of either moves the whole tile
/// (upstream `Handle`).
pub type Handle = (i32, i32);

/// The handle that moves the whole tile (upstream `MOVE`).
pub const MOVE: Handle = (0, 0);

/// The name a handle is shown by, as the tests and the bridge pass it.
pub fn handle_name(handle: Handle) -> &'static str {
    match handle {
        MOVE => "MOVE",
        (-1, -1) => "TL",
        (0, -1) => "TOP",
        (1, -1) => "TR",
        (-1, 0) => "LEFT",
        (1, 0) => "RIGHT",
        (-1, 1) => "BL",
        (0, 1) => "BOTTOM",
        (1, 1) => "BR",
        _ => "NONE",
    }
}

/// The handle a name names, if it is one of the nine.
pub fn handle_named(name: &str) -> Option<Handle> {
    let handle = match name {
        "MOVE" => MOVE,
        "TL" => (-1, -1),
        "TOP" => (0, -1),
        "TR" => (1, -1),
        "LEFT" => (-1, 0),
        "RIGHT" => (1, 0),
        "BL" => (-1, 1),
        "BOTTOM" => (0, 1),
        "BR" => (1, 1),
        _ => return None,
    };
    Some(handle)
}

/// A point on the page, in its pixels.
pub type Point = (f64, f64);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rect_reads_its_spans_and_middles() {
        let rect = Rect::new(10.0, 20.0, 110.0, 220.0);
        assert_eq!(rect.width(), 100.0);
        assert_eq!(rect.height(), 200.0);
        assert_eq!(rect.center_x(), 60.0);
        assert_eq!(rect.center_y(), 120.0);
        assert_eq!(rect.span(true), (10.0, 110.0));
        assert_eq!(rect.span(false), (20.0, 220.0));
        assert_eq!(rect.middle(true), 60.0);
        assert_eq!(rect.middle(false), 120.0);
    }

    #[test]
    fn overlaps_is_beyond_the_margin_and_beside_shares_a_span() {
        let a = Rect::new(0.0, 0.0, 100.0, 100.0);
        // Overlapping by 0.4 of a pixel: within the margin, not beyond it.
        let b = Rect::new(99.6, 0.0, 200.0, 100.0);
        assert!(!a.overlaps(b, NEAR));
        assert!(a.overlaps(b, HAIR));
        assert!(a.is_across(b));
        assert!(!a.is_along(b));
        assert!(a.is_beside(b, true));
        assert!(!a.is_beside(b, false));
    }

    #[test]
    fn a_box_round_trips_through_pixels() {
        let cell = Box::new(0.25, 0.5, 0.75, 1.0);
        let rect = Rect::of_box(cell, Rect::page(1280.0, 720.0));
        assert_eq!(rect, Rect::new(320.0, 360.0, 960.0, 720.0));
        assert_eq!(rect.as_box(1280.0, 720.0), cell);
    }

    #[test]
    fn a_handle_round_trips_through_its_name() {
        for handle in [
            MOVE,
            (-1, -1),
            (0, -1),
            (1, -1),
            (-1, 0),
            (1, 0),
            (-1, 1),
            (0, 1),
            (1, 1),
        ] {
            assert_eq!(handle_named(handle_name(handle)), Some(handle));
        }
        assert_eq!(handle_named("lock"), None);
    }

    #[test]
    fn the_anchors_are_the_middle_then_the_corners_and_sides() {
        assert_eq!(ANCHORS[0], (0.5, 0.5));
        assert_eq!(ANCHORS.len(), 9);
        assert_eq!(ANCHORS[4], (0.5, 0.0));
    }

    #[test]
    fn every_guide_kind_snaps_to_its_own_setting() {
        use crate::playlist::enums::TileSnap;
        assert_eq!(GuideKind::Touching.snap(), TileSnap::TileEdges);
        assert_eq!(GuideKind::Middles.snap(), TileSnap::TileMiddles);
        assert_eq!(GuideKind::PageEdge.snap(), TileSnap::WindowEdges);
        assert_eq!(GuideKind::Centered.snap(), TileSnap::WindowMiddle);
        assert_eq!(GuideKind::Start.snap(), TileSnap::OldPlace);
        assert_eq!(GuideKind::ALL.len(), 7);
    }
}
