//! A tile moved, or sized by an edge or a corner, by the pointer.
//!
//! Ported from upstream GridPlayer's `TileDrag` in
//! `gridplayer/utils/layout/free_tiles.py` (commit `0d39520`),
//! GPL-3.0-or-later. Every query is pure arithmetic from the state at the
//! press: [`TileDrag::moved`] takes the **absolute** pointer and returns
//! where the tile goes, so a controller never adds one move's delta onto the
//! last rect and never drifts.
//!
//! It goes where the pointer takes it, but never off the page, nor over
//! another tile unless told it may (`is_over`): one in the way stops it, and
//! a move slides along it instead. Told to push them (`is_pushing`), each
//! tile it goes over is set aside, in the place it left if it can be. A
//! locked tile stops it, as one in the way does, but one it was over at the
//! press.
//!
//! Sized, it keeps the shape it has (unless told not to). Snapping, an edge
//! (or the middle) near enough another tile's, or the page's, goes to it;
//! and to where it started. What it is then in line with is what
//! [`TileDrag::guides`] returns for the UI to draw.

use std::collections::{HashMap, HashSet};

use crate::layout::lines::MIN_CELL;
use crate::playlist::enums::TileSnap;

use crate::layout::lines::SNAP_REACH;

use super::free_tiles::{
    gaps_beside, gaps_between, get_rect, is_same_size, pushed_aside, reach, room, set_rect_into,
};
use super::types::{
    Gap, Guide, GuideKind, Handle, Point, Rect, HAIR, MOVE, NEAR, STEPS,
};

/// What a tile snaps to, by the others, across (true) and down: where an
/// edge snaps to, a middle, and the room between them, if it snaps to gaps.
#[derive(Debug, Clone, Default)]
struct Targets {
    lines: (Vec<f64>, Vec<f64>),
    middles: (Vec<f64>, Vec<f64>),
    gaps: (Vec<Gap>, Vec<Gap>),
}

impl Targets {
    fn lines_on(&self, is_column: bool) -> &[f64] {
        if is_column {
            &self.lines.0
        } else {
            &self.lines.1
        }
    }

    fn middles_on(&self, is_column: bool) -> &[f64] {
        if is_column {
            &self.middles.0
        } else {
            &self.middles.1
        }
    }

    fn gaps_on(&self, is_column: bool) -> &[Gap] {
        if is_column {
            &self.gaps.0
        } else {
            &self.gaps.1
        }
    }
}

/// A tile moved, or sized, by the pointer.
#[derive(Debug, Clone)]
pub struct TileDrag {
    /// The video whose tile is moved.
    pub video_id: String,
    /// Which edges are held.
    pub handle: Handle,
    /// The page.
    pub page: Rect,
    /// Where the tile was at the press.
    pub start: Rect,
    /// What it snaps to.
    pub snaps: HashSet<TileSnap>,
    /// The others, by id, where they were at the press.
    spots: Vec<(String, Rect)>,
    /// The others, as rects.
    others: Vec<Rect>,
    /// What it snaps to, by the set of those pushed aside.
    targets_by: HashMap<Vec<String>, Targets>,
    /// What it snaps to now, and where the others are now.
    now: Option<(Targets, Vec<Rect>)>,
    /// The shape it keeps, sized.
    pub shape: f64,
    /// Its video's shape, which it snaps to sized to any shape.
    pub video_shape: Option<f64>,
    /// Sized to its video's shape, the last time it was moved.
    pub fits: bool,

    press: Point,
    last: Point,
    /// Where it is now.
    pub rect: Rect,

    /// Going over the others as it likes (Tile Overlap: On).
    pub is_over: bool,
    /// Pushing them aside (Push Aside).
    pub is_pushing: bool,
    /// One made overlapping by hand, moved as it likes until it is clear.
    is_kept_apart: bool,

    /// The others set aside, to be shown so.
    pub pushed: Vec<(String, Rect)>,
    /// Those it is over at the press, not pushed.
    fixed: Vec<String>,
    /// The locked tiles.
    locked: Vec<Rect>,
    /// Those of them in its way, whichever way it may go.
    walls: Vec<Rect>,
    /// The last tile pushed for, and what it pushed.
    last_push: Option<(Rect, Option<Vec<(String, Rect)>>)>,
    /// Sized by a side, the end of the other two edges held still.
    held_end: Option<i32>,
    /// Gone far enough from where it started, across and down.
    left_start: (bool, bool),
}

impl TileDrag {
    /// A drag of a tile, pressed at `pointer`.
    pub fn new(
        tiles: &super::free_tiles::FreeTiles,
        video_id: &str,
        handle: Handle,
        page_width: f64,
        page_height: f64,
        pointer: Point,
        shape: Option<f64>,
        snaps: &[TileSnap],
        is_over: bool,
        is_pushing: bool,
    ) -> Option<Self> {
        let rects = tiles.rects(page_width, page_height);
        let start = get_rect(&rects, video_id)?;
        let spots: Vec<(String, Rect)> = rects
            .iter()
            .filter(|(id, _)| id != video_id)
            .cloned()
            .collect();
        let others: Vec<Rect> = spots.iter().map(|(_, rect)| *rect).collect();

        let is_kept_apart = !is_over
            && !is_pushing
            && !others.iter().any(|other| start.overlaps_near(*other));
        let fixed: Vec<String> = spots
            .iter()
            .filter(|(_, rect)| start.overlaps_near(*rect))
            .map(|(id, _)| id.clone())
            .collect();
        let locked_spots: Vec<(String, Rect)> = spots
            .iter()
            .filter(|(id, _)| tiles.is_locked(id))
            .cloned()
            .collect();
        let locked: Vec<Rect> = locked_spots.iter().map(|(_, rect)| *rect).collect();
        let walls: Vec<Rect> = locked_spots
            .iter()
            .filter(|(id, _)| !fixed.contains(id))
            .map(|(_, rect)| *rect)
            .collect();

        let mut drag = Self {
            video_id: video_id.to_owned(),
            handle,
            page: Rect::page(page_width, page_height),
            start,
            snaps: snaps.iter().copied().collect(),
            spots,
            others,
            targets_by: HashMap::new(),
            now: None,
            shape: start.width() / start.height().max(1e-9),
            video_shape: shape,
            fits: false,
            press: pointer,
            last: pointer,
            rect: start,
            is_over,
            is_pushing,
            is_kept_apart,
            pushed: Vec::new(),
            fixed,
            locked,
            walls,
            last_push: None,
            held_end: None,
            left_start: (false, false),
        };
        drag.held_end = drag.end_against();
        Some(drag)
    }

    /// Whether the whole tile is moved, rather than an edge or a corner.
    pub fn is_move(&self) -> bool {
        self.handle == MOVE
    }

    /// What it snaps to from now on, changed while it is held.
    pub fn snap_to(&mut self, snaps: &[TileSnap]) {
        self.snaps = snaps.iter().copied().collect();
        self.targets_by.clear();
        self.now = None;
    }

    /// Where the tile goes for the pointer there.
    pub fn moved(&mut self, pointer: Point, is_snapping: bool, keeps_shape: bool) -> Rect {
        let rect = self.place(pointer, is_snapping, keeps_shape);
        if self.is_valid(rect) {
            self.last = pointer;
        } else {
            if self.is_move() {
                let across = self.furthest(
                    self.last,
                    (pointer.0, self.last.1),
                    is_snapping,
                    keeps_shape,
                );
                self.last = self.furthest(
                    across,
                    (across.0, pointer.1),
                    is_snapping,
                    keeps_shape,
                );
            } else {
                self.last = self.furthest(self.last, pointer, is_snapping, keeps_shape);
            }

            let rect = self.place(self.last, is_snapping, keeps_shape);
            if !self.is_valid(rect) {
                return self.rect;
            }
        }

        let rect = self.place(self.last, is_snapping, keeps_shape);
        if !self.is_kept_apart && !self.is_over && !self.is_pushing {
            self.is_kept_apart = !self.others.iter().any(|other| rect.overlaps_near(*other));
        }

        self.rect = Rect::new(
            rect.left.max(self.page.left),
            rect.top.max(self.page.top),
            rect.right.min(self.page.right),
            rect.bottom.min(self.page.bottom),
        );
        self.push_for(self.rect);
        self.fits = !keeps_shape && self.is_fitting(is_snapping) && self.is_fit(self.rect.width(), self.rect.height());
        self.rect
    }

    /// What the tile is in line with where it is.
    pub fn guides(&mut self) -> Vec<Guide> {
        let rect = self.rect;
        let page = self.page;
        let mut guides: Vec<Guide> = Vec::new();

        for is_column in [true, false] {
            let (own, across) = if is_column {
                (
                    (rect.left, rect.right, rect.center_x()),
                    (page.top, page.bottom),
                )
            } else {
                (
                    (rect.top, rect.bottom, rect.center_y()),
                    (page.left, page.right),
                )
            };

            let mut seen: Vec<(f64, GuideKind)> = Vec::new();
            for (other, position, kind) in self.lines_of(is_column, own) {
                // Upstream checks `own`, which is the two edges *and* the
                // middle: a centered guide is in line when the middle is.
                let is_at = if kind == GuideKind::Middles {
                    (own.2 - position).abs() < NEAR
                } else {
                    (own.0 - position).abs() < NEAR
                        || (own.1 - position).abs() < NEAR
                        || (own.2 - position).abs() < NEAR
                };
                if seen.contains(&(position, kind)) || !is_at {
                    continue;
                }
                seen.push((position, kind));

                let (own_low, own_high) = rect.span(!is_column);
                let mut points = vec![own_low, own_high];
                let (start, end) = match other {
                    None => across,
                    Some(other) => {
                        let (low, high) = other.span(!is_column);
                        points.push(low);
                        points.push(high);
                        (
                            points.iter().fold(f64::INFINITY, |low, p| low.min(*p)),
                            points.iter().fold(f64::NEG_INFINITY, |high, p| high.max(*p)),
                        )
                    }
                };
                guides.push(Guide {
                    is_column,
                    position,
                    start,
                    end,
                    kind,
                    points: points_sorted(points),
                });
            }
        }
        guides.extend(self.start_guides());
        guides
            .into_iter()
            .filter(|guide| self.snaps.contains(&guide.kind.snap()))
            .collect()
    }

    /// The room beside the tile where it is as big as others have, or as on
    /// its other side, to be shown while it is.
    pub fn gaps(&mut self) -> Vec<Gap> {
        if !self.snaps.contains(&TileSnap::EqualGaps) {
            return Vec::new();
        }

        let mut shown: Vec<Gap> = Vec::new();
        for is_column in [true, false] {
            let own = gaps_beside(self.rect, &self.places(), self.page, is_column);
            let theirs = self.gaps_of(self.rect, is_column);
            for gap in own.clone() {
                let same: Vec<Gap> = theirs
                    .iter()
                    .copied()
                    .filter(|other| is_same_size(gap, *other))
                    .collect();
                if !same.is_empty() {
                    for one in std::iter::once(gap).chain(same) {
                        if !shown.contains(&one) {
                            shown.push(one);
                        }
                    }
                }
            }

            if own.len() == 2 && is_same_size(own[0], own[1]) {
                for one in own {
                    if !shown.contains(&one) {
                        shown.push(one);
                    }
                }
            }
        }
        shown
    }

    /// The tile's edges held stretched as far as they go: to the next tile,
    /// or to the page's edge.
    pub fn stretched(&mut self) -> Rect {
        let rect = self.start;
        let (side_x, side_y) = self.handle;
        let (mut left, mut top, mut right, mut bottom) = (rect.left, rect.top, rect.right, rect.bottom);

        if side_x != 0 {
            let room = room(rect, &self.others, self.page, true);
            if side_x < 0 {
                left = room.begin;
            } else {
                right = room.end;
            }
        }
        if side_y != 0 {
            let room = room(rect, &self.others, self.page, false);
            if side_y < 0 {
                top = room.begin;
            } else {
                bottom = room.end;
            }
        }

        let mut stretched = Rect::new(left, top, right, bottom);
        if !self.is_valid(stretched) {
            stretched = rect;
        }
        self.push_for(stretched);
        stretched
    }

    // --- inside ---

    fn place(&mut self, pointer: Point, is_snapping: bool, keeps_shape: bool) -> Rect {
        let dx = pointer.0 - self.press.0;
        let dy = pointer.1 - self.press.1;
        if dx.abs() > SNAP_REACH {
            self.left_start.0 = true;
        }
        if dy.abs() > SNAP_REACH {
            self.left_start.1 = true;
        }

        if self.is_move() {
            let mut rect = self.start.moved(dx, dy);
            rect = rect.moved(
                (-rect.left).max(0.0) - (rect.right - self.page.right).max(0.0),
                (-rect.top).max(0.0) - (rect.bottom - self.page.bottom).max(0.0),
            );
            if is_snapping {
                let mut dx = self.snap_shift(rect, true);
                let mut dy = self.snap_shift(rect.moved(dx, 0.0), false);
                if self.snaps.contains(&TileSnap::EqualGaps) {
                    for _ in 0..2 {
                        let again = self.snap_shift(rect.moved(0.0, dy), true);
                        if (again - dx).abs() < NEAR {
                            break;
                        }
                        dx = again;
                        dy = self.snap_shift(rect.moved(dx, 0.0), false);
                    }
                }
                rect = rect.moved(dx, dy);
            }
            return rect;
        }

        self.sized(dx, dy, is_snapping, keeps_shape)
    }

    fn sized(&mut self, dx: f64, dy: f64, is_snapping: bool, keeps_shape: bool) -> Rect {
        let (side_x, side_y) = self.handle;
        let (mut left, mut top, mut right, mut bottom) =
            (self.start.left, self.start.top, self.start.right, self.start.bottom);

        if side_x < 0 {
            left += dx;
        } else if side_x > 0 {
            right += dx;
        }
        if side_y < 0 {
            top += dy;
        } else if side_y > 0 {
            bottom += dy;
        }
        if side_x != 0 {
            let edge = self.snapped(
                Rect::new(left, top, right, bottom),
                true,
                side_x,
                is_snapping,
                keeps_shape,
            );
            if side_x < 0 {
                left = edge;
            } else {
                right = edge;
            }
        }
        if side_y != 0 {
            let edge = self.snapped(
                Rect::new(left, top, right, bottom),
                false,
                side_y,
                is_snapping,
                keeps_shape,
            );
            if side_y < 0 {
                top = edge;
            } else {
                bottom = edge;
            }
        }

        let least = MIN_CELL.min(self.start.width()).min(self.start.height());
        let mut least_width = least;
        let mut least_height = least;
        if keeps_shape {
            least_width = least.max(least * self.shape);
            least_height = least.max(least / self.shape);
        }
        if side_x < 0 {
            left = left.min(right - least_width);
        } else if side_x > 0 {
            right = right.max(left + least_width);
        }
        if side_y < 0 {
            top = top.min(bottom - least_height);
        } else if side_y > 0 {
            bottom = bottom.max(top + least_height);
        }

        if side_x != 0 && side_y != 0 {
            let rect = Rect::new(left, top, right, bottom);
            let rect = if !keeps_shape && self.is_fitting(is_snapping) {
                self.fitted(rect)
            } else {
                rect
            };
            return self.cornered(rect, keeps_shape);
        }

        if keeps_shape {
            return self.shaped(left, top, right, bottom);
        }
        if self.is_fitting(is_snapping) {
            return self.fitted(Rect::new(left, top, right, bottom));
        }
        Rect::new(left, top, right, bottom)
    }

    fn is_fitting(&self, is_snapping: bool) -> bool {
        is_snapping && self.video_shape.is_some() && self.snaps.contains(&TileSnap::VideoShape)
    }

    fn is_fit(&self, width: f64, height: f64) -> bool {
        self.video_shape
            .is_some_and(|shape| (width - height * shape).abs() < 1.0)
    }

    fn fitted(&self, rect: Rect) -> Rect {
        let (side_x, side_y) = self.handle;
        let shape = self.video_shape.unwrap_or(1.0);
        let (mut left, mut top, mut right, mut bottom) =
            (rect.left, rect.top, rect.right, rect.bottom);
        let width = right - left;
        let height = bottom - top;

        if side_x != 0 && (width - height * shape).abs() <= SNAP_REACH {
            let width = height * shape;
            if side_x < 0 {
                left = right - width;
            } else {
                right = left + width;
            }
        } else if side_y != 0 && (height - width / shape).abs() <= SNAP_REACH {
            let height = width / shape;
            if side_y < 0 {
                top = bottom - height;
            } else {
                bottom = top + height;
            }
        }
        Rect::new(left, top, right, bottom)
    }

    fn shaped(&self, left: f64, top: f64, right: f64, bottom: f64) -> Rect {
        let start = self.start;
        if self.handle.0 != 0 {
            let (low, high) = self.grown_edges(start.top, start.bottom, (right - left) / self.shape);
            return Rect::new(left, low, right, high);
        }
        let (low, high) = self.grown_edges(start.left, start.right, (bottom - top) * self.shape);
        Rect::new(low, top, high, bottom)
    }

    fn grown_edges(&self, low: f64, high: f64, size: f64) -> (f64, f64) {
        match self.held_end {
            Some(-1) => (low, low + size),
            Some(1) => (high - size, high),
            _ => {
                let middle = (low + high) / 2.0;
                (middle - size / 2.0, middle + size / 2.0)
            }
        }
    }

    /// Sized by a side, the end of the other two edges against a tile or the
    /// page's edge at the press, to be held still.
    fn end_against(&self) -> Option<i32> {
        let (side_x, side_y) = self.handle;
        if self.is_move() || (side_x != 0 && side_y != 0) {
            return None;
        }

        let (start, page) = (self.start, self.page);
        let others = self.in_way();
        let (is_first, is_last) = if side_x != 0 {
            let beside: Vec<Rect> = others.iter().copied().filter(|o| o.is_along(start)).collect();
            (
                start.top <= page.top + NEAR || beside.iter().any(|o| (o.bottom - start.top).abs() < NEAR),
                start.bottom >= page.bottom - NEAR
                    || beside.iter().any(|o| (o.top - start.bottom).abs() < NEAR),
            )
        } else {
            let beside: Vec<Rect> = others.iter().copied().filter(|o| o.is_across(start)).collect();
            (
                start.left <= page.left + NEAR || beside.iter().any(|o| (o.right - start.left).abs() < NEAR),
                start.right >= page.right - NEAR
                    || beside.iter().any(|o| (o.left - start.right).abs() < NEAR),
            )
        };

        if is_first {
            return Some(-1);
        }
        if is_last {
            return Some(1);
        }
        None
    }

    fn cornered(&self, rect: Rect, keeps_shape: bool) -> Rect {
        let (side_x, side_y) = self.handle;
        let (start, page) = (self.start, self.page);
        let x = if side_x > 0 { start.left } else { start.right };
        let y = if side_y > 0 { start.top } else { start.bottom };

        let room_x = if side_x > 0 {
            page.right - x
        } else {
            x - page.left
        };
        let room_y = if side_y > 0 {
            page.bottom - y
        } else {
            y - page.top
        };
        let mut ahead: Vec<(f64, f64)> = Vec::new();
        for other in self.in_way() {
            let (begin_x, end_x) = reach(other.left, other.right, x, side_x);
            let (begin_y, end_y) = reach(other.top, other.bottom, y, side_y);
            if end_x > HAIR && end_y > HAIR {
                ahead.push((begin_x, begin_y));
            }
        }

        let (mut width, mut height) = (rect.width(), rect.height());
        if keeps_shape {
            width = width.max(height * self.shape).min(room_x).min(room_y * self.shape);
            for (begin_x, begin_y) in &ahead {
                width = width.min(begin_x.max(begin_y * self.shape));
            }
            height = width / self.shape;
        } else {
            width = width.min(room_x);
            height = height.min(room_y);
            loop {
                let into: Vec<(f64, f64)> = ahead
                    .iter()
                    .copied()
                    .filter(|(begin_x, begin_y)| width > begin_x + HAIR && height > begin_y + HAIR)
                    .collect();
                let Some((begin_x, begin_y)) = into.first().copied() else {
                    break;
                };
                if width - begin_x <= height - begin_y {
                    width = begin_x;
                } else {
                    height = begin_y;
                }
            }
        }

        let left = if side_x > 0 { x } else { x - width };
        let top = if side_y > 0 { y } else { y - height };
        Rect::new(left, top, left + width, top + height)
    }

    fn lines_of(
        &self,
        is_column: bool,
        own: (f64, f64, f64),
    ) -> Vec<(Option<Rect>, f64, GuideKind)> {
        let mut found: Vec<(Option<Rect>, f64, GuideKind)> = Vec::new();
        let page = self.page;
        if is_column {
            found.push((None, page.left, GuideKind::PageEdge));
            found.push((None, page.right, GuideKind::PageEdge));
        } else {
            found.push((None, page.top, GuideKind::PageEdge));
            found.push((None, page.bottom, GuideKind::PageEdge));
        }
        let middle = page.middle(is_column);
        if (own.2 - middle).abs() < NEAR {
            found.push((None, middle, GuideKind::Centered));
        } else {
            found.push((None, middle, GuideKind::PageMiddle));
        }

        let rect = self.rect;
        for (other_id, spot) in &self.spots {
            let other = get_rect(&self.pushed, other_id).unwrap_or(*spot);
            let (low, high) = other.span(is_column);
            let theirs = [low, high, other.middle(is_column)];
            let is_beside = rect.is_beside(other, is_column);
            let own_edges = [own.0, own.1, own.2];
            for (i, j) in [(0, 1), (1, 0), (0, 0), (1, 1)] {
                if (own_edges[i] - theirs[j]).abs() < NEAR {
                    let is_touching = i != j && is_beside;
                    let kind = if is_touching {
                        GuideKind::Touching
                    } else {
                        GuideKind::Edges
                    };
                    found.push((Some(other), theirs[j], kind));
                }
            }
            found.push((Some(other), theirs[2], GuideKind::Middles));
        }
        found
    }

    fn start_guides(&self) -> Vec<Guide> {
        let (rect, start) = (self.rect, self.start);
        let mut guides = Vec::new();
        for (is_column, side) in [(true, self.handle.0), (false, self.handle.1)] {
            if !(if is_column {
                self.left_start.0
            } else {
                self.left_start.1
            }) {
                continue;
            }
            let (own, old, span) = if is_column {
                (
                    (rect.left, rect.right),
                    (start.left, start.right),
                    (rect.top.min(start.top), rect.bottom.max(start.bottom)),
                )
            } else {
                (
                    (rect.top, rect.bottom),
                    (start.top, start.bottom),
                    (rect.left.min(start.left), rect.right.max(start.right)),
                )
            };
            let own: Vec<f64> = if !self.is_move() {
                if side == 0 {
                    continue;
                }
                vec![if side < 0 { own.0 } else { own.1 }]
            } else {
                vec![own.0, own.1]
            };
            let (low, high) = rect.span(!is_column);
            let (start_low, start_high) = start.span(!is_column);
            let points = points_sorted(vec![low, high, start_low, start_high]);
            for position in [old.0, old.1] {
                if own.iter().any(|edge| (edge - position).abs() < NEAR) {
                    guides.push(Guide {
                        is_column,
                        position,
                        start: span.0,
                        end: span.1,
                        kind: GuideKind::Start,
                        points: points.clone(),
                    });
                }
            }
        }
        guides
    }

    fn places(&mut self) -> Vec<Rect> {
        self.snapping_now().1
    }

    fn snapping_now(&mut self) -> (Targets, Vec<Rect>) {
        if self.now.is_none() {
            let places: Vec<Rect> = self
                .spots
                .iter()
                .map(|(id, spot)| get_rect(&self.pushed, id).unwrap_or(*spot))
                .collect();
            let targets = self.targets_aside();
            self.now = Some((targets, places));
        }
        self.now.clone().expect("just set")
    }

    fn targets(&mut self) -> Targets {
        self.snapping_now().0
    }

    fn targets_aside(&mut self) -> Targets {
        let mut aside: Vec<String> = self
            .pushed
            .iter()
            .filter(|(id, rect)| {
                self.spots
                    .iter()
                    .find(|(spot_id, _)| spot_id == id)
                    .is_some_and(|(_, spot)| rect != spot)
            })
            .map(|(id, _)| id.clone())
            .collect();
        aside.sort();
        if let Some(targets) = self.targets_by.get(&aside) {
            return targets.clone();
        }

        let others: Vec<Rect> = self
            .spots
            .iter()
            .filter(|(id, _)| !aside.contains(id))
            .map(|(_, rect)| *rect)
            .collect();
        let mut gaps: (Vec<Gap>, Vec<Gap>) = (Vec::new(), Vec::new());
        if self.snaps.contains(&TileSnap::EqualGaps) {
            gaps.0 = gaps_between(&others, self.page, true);
            gaps.1 = gaps_between(&others, self.page, false);
        }
        let mut lines: (Vec<f64>, Vec<f64>) = (Vec::new(), Vec::new());
        let mut middles: (Vec<f64>, Vec<f64>) = (Vec::new(), Vec::new());
        for is_column in [true, false] {
            let of = self.lines_targets(is_column, &others);
            let md = self.middles_of(is_column, &others);
            if is_column {
                lines.0 = of;
                middles.0 = md;
            } else {
                lines.1 = of;
                middles.1 = md;
            }
        }
        let targets = Targets {
            lines,
            middles,
            gaps,
        };
        self.targets_by.insert(aside, targets.clone());
        targets
    }

    fn lines_targets(&self, is_column: bool, others: &[Rect]) -> Vec<f64> {
        let mut lines = Vec::new();
        if self.snaps.contains(&TileSnap::WindowEdges) {
            let (low, high) = self.page.span(is_column);
            lines.push(low);
            lines.push(high);
        }
        if self.snaps.contains(&TileSnap::WindowMiddle) {
            lines.push(self.page.middle(is_column));
        }
        if self.snaps.contains(&TileSnap::TileEdges) {
            for other in others {
                let (low, high) = other.span(is_column);
                lines.push(low);
                lines.push(high);
            }
        }
        lines
    }

    fn middles_of(&self, is_column: bool, others: &[Rect]) -> Vec<f64> {
        let mut middles = Vec::new();
        if self.snaps.contains(&TileSnap::WindowMiddle) {
            middles.push(self.page.middle(is_column));
        }
        if self.snaps.contains(&TileSnap::TileMiddles) {
            for other in others {
                middles.push(other.middle(is_column));
            }
        }
        middles
    }

    fn gaps_of(&mut self, rect: Rect, is_column: bool) -> Vec<Gap> {
        let targets = self.targets();
        targets
            .gaps_on(is_column)
            .iter()
            .copied()
            .filter(|gap| !rect.overlaps_near(gap.area()))
            .collect()
    }

    fn room_of(&mut self, rect: Rect, is_column: bool) -> (super::free_tiles::Room, Vec<f64>, Vec<f64>) {
        let room = room(rect, &self.places(), self.page, is_column);
        let (page_low, page_high) = self.page.span(is_column);
        let gaps = self.gaps_of(rect, is_column);
        let mut before: Vec<f64> = Vec::new();
        let mut after: Vec<f64> = Vec::new();
        for gap in gaps {
            if room.before.is_some() || !gap.is_page || (gap.start - page_low).abs() >= NEAR {
                if !before.contains(&gap.size()) {
                    before.push(gap.size());
                }
            }
            if room.after.is_some() || !gap.is_page || (gap.end - page_high).abs() >= NEAR {
                if !after.contains(&gap.size()) {
                    after.push(gap.size());
                }
            }
        }
        (room, before, after)
    }

    fn gap_shifts(&mut self, rect: Rect, is_column: bool) -> Vec<f64> {
        let (room, mut before, mut after) = self.room_of(rect, is_column);
        let (low, high) = rect.span(is_column);
        if !room.is_by_tile() {
            let free = room.end - room.begin - (high - low);
            before.retain(|size| 2.0 * size <= free - NEAR);
            after.retain(|size| 2.0 * size <= free - NEAR);
        }
        let mut shifts: Vec<f64> = before.iter().map(|size| room.begin + size - low).collect();
        shifts.extend(after.iter().map(|size| room.end - size - high));
        if room.is_by_tile() {
            shifts.push((room.begin + room.end - low - high) / 2.0);
        }
        shifts
    }

    fn gap_lines(&mut self, rect: Rect, is_column: bool, side: i32, keeps_shape: bool) -> Vec<f64> {
        let rect = if keeps_shape && self.handle.0 != 0 && self.handle.1 != 0 {
            rect
        } else if keeps_shape && !(self.handle.0 != 0 && self.handle.1 != 0) {
            self.shaped(rect.left, rect.top, rect.right, rect.bottom)
        } else {
            rect
        };
        let (low, high) = rect.span(is_column);

        let (room, mut before, mut after) = self.room_of(rect, is_column);
        let mut sizes = if side < 0 {
            std::mem::take(&mut before)
        } else {
            std::mem::take(&mut after)
        };
        let across = if side < 0 {
            room.end - high
        } else {
            low - room.begin
        };
        if room.is_by_tile() {
            if across > NEAR && !sizes.contains(&across) {
                sizes.push(across);
            }
        } else {
            sizes.retain(|size| *size <= across - NEAR);
        }

        if side < 0 {
            sizes.iter().map(|size| room.begin + size).collect()
        } else {
            sizes.iter().map(|size| room.end - size).collect()
        }
    }

    fn snapped(
        &mut self,
        rect: Rect,
        is_column: bool,
        side: i32,
        is_snapping: bool,
        keeps_shape: bool,
    ) -> f64 {
        let position = if side > 0 {
            rect.span(is_column).1
        } else {
            rect.span(is_column).0
        };
        if !is_snapping {
            return position;
        }
        let mut lines: Vec<f64> = self.targets().lines_on(is_column).to_vec();
        if self.snaps.contains(&TileSnap::EqualGaps) {
            let gap_lines = self.gap_lines(rect, is_column, side, keeps_shape);
            lines.extend(gap_lines);
        }
        let left_start = if is_column {
            self.left_start.0
        } else {
            self.left_start.1
        };
        if left_start && self.snaps.contains(&TileSnap::OldPlace) {
            let (low, high) = self.start.span(is_column);
            lines.push(low);
            lines.push(high);
        }
        nearest_of(&lines, position)
    }

    fn snap_shift(&mut self, rect: Rect, is_column: bool) -> f64 {
        let (low, high) = rect.span(is_column);
        let middle = rect.middle(is_column);
        let targets = self.targets();
        let mut lines: Vec<f64> = targets.lines_on(is_column).to_vec();
        if self.snaps.contains(&TileSnap::OldPlace) {
            let (start_low, start_high) = self.start.span(is_column);
            lines.push(start_low);
            lines.push(start_high);
        }

        let mut shifts: Vec<f64> = Vec::new();
        for line in &lines {
            shifts.push(line - low);
            shifts.push(line - high);
        }
        for line in targets.middles_on(is_column) {
            shifts.push(line - middle);
        }
        if self.snaps.contains(&TileSnap::EqualGaps) {
            shifts.extend(self.gap_shifts(rect, is_column));
        }
        nearest_shift(&shifts)
    }

    fn is_valid(&mut self, rect: Rect) -> bool {
        let page = self.page;
        if rect.left < page.left - HAIR
            || rect.top < page.top - HAIR
            || rect.right > page.right + HAIR
            || rect.bottom > page.bottom + HAIR
        {
            return false;
        }
        if self.in_way().iter().any(|other| rect.overlaps(*other, HAIR)) {
            return false;
        }
        !self.is_pushing || self.pushed(rect).is_some()
    }

    fn in_way(&self) -> Vec<Rect> {
        if self.is_kept_apart {
            self.others.clone()
        } else {
            self.walls.clone()
        }
    }

    fn pushed(&mut self, rect: Rect) -> Option<Vec<(String, Rect)>> {
        if let Some((last_rect, pushed)) = &self.last_push {
            if *last_rect == rect {
                return pushed.clone();
            }
        }

        let spots = self.spots.clone();
        let kept = self.pushed.clone();
        let pushed = pushed_aside(
            &spots,
            rect,
            self.page,
            |spot| MIN_CELL.min(spot.width()).min(spot.height()),
            Some(&kept),
            &self.fixed,
            Some(self.start),
        );
        self.last_push = Some((rect, pushed.clone()));
        pushed
    }

    fn push_for(&mut self, rect: Rect) {
        if !self.is_pushing {
            return;
        }
        let Some(pushed) = self.pushed(rect) else {
            return;
        };
        let mut next: Vec<(String, Rect)> = Vec::new();
        for (id, _) in &self.pushed {
            if let Some((_, spot)) = self.spots.iter().find(|(spot_id, _)| spot_id == id) {
                set_rect_into(&mut next, id, *spot);
            }
        }
        for (id, rect) in pushed {
            set_rect_into(&mut next, &id, rect);
        }
        self.pushed = next;
        self.now = None;
    }

    fn furthest(&mut self, start: Point, end: Point, is_snapping: bool, keeps_shape: bool) -> Point {
        let at_end = self.place(end, is_snapping, keeps_shape);
        if self.is_valid(at_end) {
            return end;
        }

        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..STEPS {
            let middle = (low + high) / 2.0;
            let at = (
                start.0 + (end.0 - start.0) * middle,
                start.1 + (end.1 - start.1) * middle,
            );
            let placed = self.place(at, is_snapping, keeps_shape);
            if self.is_valid(placed) {
                low = middle;
            } else {
                high = middle;
            }
        }

        (
            start.0 + (end.0 - start.0) * low,
            start.1 + (end.1 - start.1) * low,
        )
    }

    // --- what the UI and the tests read ---

    /// The others where they are now, pushed or not.
    pub fn others_now(&self) -> Vec<(String, Rect)> {
        self.spots
            .iter()
            .map(|(id, spot)| (id.clone(), get_rect(&self.pushed, id).unwrap_or(*spot)))
            .collect()
    }

    /// The locked tiles' rects at the press.
    pub fn locked_rects(&self) -> &[Rect] {
        &self.locked
    }

    /// The others' rects at the press.
    pub fn others_at_press(&self) -> &[Rect] {
        &self.others
    }
}

/// The points sorted, each once (upstream `_points`).
fn points_sorted(points: Vec<f64>) -> Vec<f64> {
    let mut sorted = points;
    sorted.sort_by(f64::total_cmp);
    sorted.dedup();
    sorted
}

/// The line nearest a position, within the snap reach; the position itself
/// if none is (`min(near, key=abs)`, which keeps the first of equals).
fn nearest_of(lines: &[f64], position: f64) -> f64 {
    let mut best: Option<(f64, f64)> = None;
    for line in lines {
        let distance = (line - position).abs();
        if distance <= SNAP_REACH && best.is_none_or(|(kept, _)| distance < kept) {
            best = Some((distance, *line));
        }
    }
    best.map_or(position, |(_, line)| line)
}

/// The smallest shift, if any is within the snap reach; else none.
fn nearest_shift(shifts: &[f64]) -> f64 {
    let mut best: Option<f64> = None;
    for shift in shifts {
        if shift.abs() <= SNAP_REACH && best.is_none_or(|kept: f64| shift.abs() < kept.abs()) {
            best = Some(*shift);
        }
    }
    best.unwrap_or(0.0)
}
