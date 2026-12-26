//! Free Tiles: each video in a tile of its own, placed and sized by hand on
//! a page of the size it was last given.
//!
//! Ported from upstream GridPlayer's `gridplayer/utils/layout/free_tiles.py`
//! (commit `0d39520`), GPL-3.0-or-later, pure arithmetic throughout: no Qt,
//! no time, no threads, so `cargo test` covers all of it.
//!
//! A tile is kept as its edges' shares of the page's width and height, the
//! tiles in the order they are one over another, the one in front last. A
//! tile locked is neither moved nor sized by hand, nor pushed aside, nor gone
//! over: it is in front of those not locked, and stays where it is when they
//! are arranged. Where it was when locked is kept with the size of the page
//! then ([`FreeTiles::home_rects`]).
//!
//! Two orders matter and are never conflated: [`FreeTiles::tiles`] is the
//! stacking order (the one in front last, which `boxes` keeps), and
//! [`FreeTiles::order`] is the order the tiles are *read* in, row by row.

use std::collections::BTreeMap;

use crate::layout::boxes::Box;
use crate::layout::lines::{LINE_REACH, MIN_CELL};
use crate::playlist::enums::TileResize;

use super::types::{
    Gap, Guide, HAIR, NEAR, NEAR_SHARE, Rect, TilePlace, ANCHORS, ROOM_SHARE, SHAPE_NEAR, STEPS,
};

/// Where a tile of a given shape goes, on a page one high: the most room
/// there is for it, up to the size the others have, and in the middle of
/// that room (upstream `_room_for`).
pub fn read_in_rows<K: Clone>(rects: &[(K, Rect)], is_columns: bool) -> Vec<K> {
    let turned: Vec<(K, Rect)> = rects
        .iter()
        .map(|(key, rect)| {
            let rect = if is_columns {
                Rect::new(rect.top, rect.left, rect.bottom, rect.right)
            } else {
                *rect
            };
            (key.clone(), rect)
        })
        .collect();

    let mut order: Vec<usize> = (0..turned.len()).collect();
    order.sort_by(|&a, &b| {
        turned[a]
            .1
            .top
            .total_cmp(&turned[b].1.top)
            .then_with(|| turned[a].1.left.total_cmp(&turned[b].1.left))
    });

    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut row_bottom = 0.0;
    for index in order {
        let rect = turned[index].1;
        if let Some(row) = rows.last_mut() {
            if rect.top < row_bottom - HAIR {
                row.push(index);
                row_bottom = row_bottom.min(rect.bottom);
            } else {
                rows.push(vec![index]);
                row_bottom = rect.bottom;
            }
        } else {
            rows.push(vec![index]);
            row_bottom = rect.bottom;
        }
    }

    let mut found = Vec::with_capacity(turned.len());
    for mut row in rows {
        row.sort_by(|&a, &b| turned[a].1.left.total_cmp(&turned[b].1.left));
        for index in row {
            found.push(turned[index].0.clone());
        }
    }
    found
}

/// The least rect all of these are in (upstream `_outline`).
fn outline(rects: impl IntoIterator<Item = Rect>) -> Rect {
    let rects: Vec<Rect> = rects.into_iter().collect();
    Rect::new(
        rects.iter().fold(f64::INFINITY, |low, r| low.min(r.left)),
        rects.iter().fold(f64::INFINITY, |low, r| low.min(r.top)),
        rects.iter().fold(f64::NEG_INFINITY, |high, r| high.max(r.right)),
        rects.iter().fold(f64::NEG_INFINITY, |high, r| high.max(r.bottom)),
    )
}

/// A rect scaled about a point (upstream `_scaled`).
fn scaled(rect: Rect, scale: f64, x: f64, y: f64) -> Rect {
    Rect::new(
        x + rect.left * scale,
        y + rect.top * scale,
        x + rect.right * scale,
        y + rect.bottom * scale,
    )
}

/// The rects scaled together as big as an area of this size lets them, up to
/// `max_scale`, kept where they are among themselves, in the middle of it
/// (upstream `_fitted`).
pub fn fitted(rects: &[(String, Rect)], width: f64, height: f64, max_scale: f64) -> Vec<(String, Rect)> {
    let group = outline(rects.iter().map(|(_, rect)| *rect));
    let scale = (width / group.width().max(HAIR))
        .min(height / group.height().max(HAIR))
        .min(max_scale);
    let x = (width - group.width() * scale) / 2.0 - group.left * scale;
    let y = (height - group.height() * scale) / 2.0 - group.top * scale;
    rects
        .iter()
        .map(|(video_id, rect)| (video_id.clone(), scaled(*rect, scale, x, y)))
        .collect()
}

/// A tile on a page of one size, on a page of another: its shape kept, the
/// same share of the page's area, as far as it fits in it (times `shrink`),
/// against the same edges of it, else as far across it as its middle was
/// (upstream `kept_in_place`).
pub fn kept_in_place(
    rect: Rect,
    page_width: f64,
    page_height: f64,
    width: f64,
    height: f64,
    shrink: f64,
) -> Rect {
    let scale = shrink
        * ((width * height / (page_width * page_height)).sqrt())
            .min(width / rect.width())
            .min(height / rect.height());
    let tile_width = rect.width() * scale;
    let tile_height = rect.height() * scale;

    let start = |low: f64, high: f64, page: f64, new: f64, size: f64| -> f64 {
        if low < NEAR {
            return 0.0;
        }
        if high > page - NEAR {
            return new - size;
        }
        let middle = (low + high) / 2.0 / page * new;
        (middle - size / 2.0).clamp(0.0, new - size)
    };

    let left = start(rect.left, rect.right, page_width, width, tile_width);
    let top = start(rect.top, rect.bottom, page_height, height, tile_height);
    Rect::new(left, top, left + tile_width, top + tile_height)
}

/// Where a tile put back goes beside those of the others there when it was
/// taken away still there, at `rects` now: moved and scaled as they were
/// since, together (upstream `_beside`).
fn beside(place: &TilePlace, rects: &[(String, Rect)]) -> Option<Rect> {
    let was: Vec<Rect> = place
        .others
        .iter()
        .filter_map(|(video_id, rect)| {
            rects
                .iter()
                .find(|(id, _)| id == video_id)
                .map(|_| *rect)
        })
        .collect();
    if was.is_empty() {
        return None;
    }

    let before = outline(was.iter().copied());
    let now = outline(
        place
            .others
            .iter()
            .filter_map(|(video_id, _)| {
                rects
                    .iter()
                    .find(|(id, _)| id == video_id)
                    .map(|(_, rect)| *rect)
            }),
    );
    let scale = (now.width() / before.width().max(HAIR))
        .min(now.height() / before.height().max(HAIR));
    let rect = box_rect(place.box_shape, place.shape);
    Some(scaled(
        rect,
        scale,
        now.left - before.left * scale,
        now.top - before.top * scale,
    ))
}

/// Whether the rect is within the area, near enough (upstream
/// `_is_near_inside`).
fn is_near_inside(rect: Rect, area: Rect) -> bool {
    rect.left >= area.left - NEAR_SHARE
        && rect.top >= area.top - NEAR_SHARE
        && rect.right <= area.right + NEAR_SHARE
        && rect.bottom <= area.bottom + NEAR_SHARE
}

/// A box on a page one high (upstream `_box_rect`).
fn box_rect(b: Box, page_width: f64) -> Rect {
    Rect::new(b.left * page_width, b.top, b.right * page_width, b.bottom)
}

/// Python's `max` of tuples over floats: `1` where `a` is greater.
fn cmp_pair(a: (f64, f64), b: (f64, f64)) -> std::cmp::Ordering {
    a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1))
}

/// A point to go toward, for `_most_room` and `_settled`.
type Point = (f64, f64);

/// A tile of this shape where there is the most room for it on the page
/// among the tiles, up to `wanted` wide, in the middle of that room
/// (upstream `_most_room`).
fn most_room(
    rects: &[Rect],
    page: Rect,
    shape: f64,
    wanted: f64,
    near: Option<Point>,
) -> Option<Rect> {
    let mut best: Option<((f64, f64, f64, f64), Rect)> = None;
    for room in rooms(rects, page, shape) {
        let distance = match near {
            Some((x, y)) => (room.center_x() - x).hypot(room.center_y() - y),
            None => 0.0,
        };
        let key = (room.width().min(wanted), -distance, -room.top, -room.left);
        let is_better = match &best {
            None => true,
            Some((kept, _)) => cmp_key(key, *kept) == std::cmp::Ordering::Greater,
        };
        if is_better {
            best = Some((key, room));
        }
    }

    let (_, room) = best?;
    let width = room.width().min(wanted);
    let height = width / shape;
    let left = room.center_x() - width / 2.0;
    let top = room.center_y() - height / 2.0;
    Some(Rect::new(left, top, left + width, top + height))
}

/// Compare four-number keys as Python compares the tuples.
fn cmp_key(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) -> std::cmp::Ordering {
    cmp_pair((a.0, a.1), (b.0, b.1)).then_with(|| cmp_pair((a.2, a.3), (b.2, b.3)))
}

/// Empty places of this shape on a page with its top left corner at 0,0,
/// each as big as it can be from its top left corner (upstream `_rooms`).
fn rooms(rects: &[Rect], page: Rect, shape: f64) -> Vec<Rect> {
    let mut xs = vec![0.0];
    for rect in rects {
        if !xs.contains(&rect.right) {
            xs.push(rect.right);
        }
    }
    let mut ys = vec![0.0];
    for rect in rects {
        if !ys.contains(&rect.bottom) {
            ys.push(rect.bottom);
        }
    }
    xs.sort_by(f64::total_cmp);
    ys.sort_by(f64::total_cmp);

    let mut found = Vec::new();
    for &x in &xs {
        for &y in &ys {
            let mut width = (page.right - x).min((page.bottom - y) * shape);
            for rect in rects {
                if rect.right <= x || rect.bottom <= y {
                    continue;
                }
                width = width.min((rect.left - x).max((rect.top - y) * shape));
            }
            if width > 1e-6 {
                found.push(Rect::new(x, y, x + width, y + width / shape));
            }
        }
    }
    found
}

/// Each tile a tile at `by` covers made room for, but those `fixed`
/// (upstream `_pushed_aside`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn pushed_aside(
    spots: &[(String, Rect)],
    by: Rect,
    page: Rect,
    least: impl Fn(Rect) -> f64,
    kept: Option<&[(String, Rect)]>,
    fixed: &[String],
    left: Option<Rect>,
) -> Option<Vec<(String, Rect)>> {
    let mut places: Vec<(String, Rect)> = spots.to_vec();
    let mut pushed: Vec<(String, Rect)> = Vec::new();
    let mut out: Vec<(String, Point)> = Vec::new();

    for (video_id, spot) in spots {
        if fixed.contains(video_id) || !by.overlaps(*spot, HAIR) {
            continue;
        }

        let mut rect = set_aside(*spot, by);
        let width = rect.map_or(0.0, |r| r.width());
        let was = kept.and_then(|kept| get_rect(kept, video_id));
        let is_out = was.is_some_and(|was| !was.is_inside(*spot));
        if rect.is_none()
            || rect.unwrap().width().min(rect.unwrap().height()) < least(*spot) - HAIR
            || width < spot.width() * ROOM_SHARE
            || (is_out && width < spot.width())
        {
            let toward = left.unwrap_or(*spot);
            let near = (toward.center_x(), toward.center_y());
            let mut taken = vec![by];
            taken.extend(places.iter().filter(|(id, _)| id != video_id).map(|(_, r)| *r));
            let room = room_out(*spot, &taken, page, near, was);
            if let Some(room) = room {
                if room.width() > width {
                    rect = Some(room);
                    out.push((video_id.clone(), near));
                }
            }
        }
        let _ = width;

        let rect = rect?;
        if rect.width().min(rect.height()) < least(*spot) - HAIR {
            return None;
        }
        set_rect_into(&mut pushed, video_id, rect);
        set_rect_into(&mut places, video_id, rect);
    }

    for (video_id, near) in out {
        let spot = get_rect(spots, &video_id)?;
        let mut taken = vec![by];
        taken.extend(places.iter().filter(|(id, _)| id != &video_id).map(|(_, r)| *r));
        let settled = settle(
            get_rect(&places, &video_id)?,
            &taken,
            page,
            spot.width() / spot.height(),
            spot.width(),
            near,
        );
        set_rect_into(&mut pushed, &video_id, settled);
        set_rect_into(&mut places, &video_id, settled);
    }
    Some(pushed)
}

/// Where a tile pushed out of its spot goes, clear of the others taken
/// (upstream `_room_out`).
fn room_out(
    spot: Rect,
    taken: &[Rect],
    page: Rect,
    near: Point,
    was: Option<Rect>,
) -> Option<Rect> {
    let shape = spot.width() / spot.height();
    let wanted = spot.width();
    let mut room = was;
    if let Some(rect) = room {
        if taken.iter().any(|other| rect.overlaps(*other, HAIR)) {
            room = None;
        }
    }
    if let Some(rect) = room {
        room = Some(settle(rect, taken, page, shape, wanted, near));
        let settled = room?;
        if settled.width() >= wanted - HAIR {
            return Some(settled);
        }
    }
    if let Some(elsewhere) = most_room(taken, page, shape, wanted, Some(near)) {
        let elsewhere = settle(elsewhere, taken, page, shape, wanted, near);
        if room.is_none() || elsewhere.width() >= wanted - HAIR {
            return Some(elsewhere);
        }
    }
    room
}

/// A tile pushed out of its place, at `rect`: slid toward the point near as
/// far as it is clear, and grown back up to `wanted` wide there, then slid
/// again (upstream `_settled`).
fn settle(rect: Rect, taken: &[Rect], page: Rect, shape: f64, wanted: f64, near: Point) -> Rect {
    let rect = slid(rect, taken, page, near.0, near.1);
    let rect = grown(rect, taken, page, shape, wanted);
    slid(rect, taken, page, near.0, near.1)
}

/// A tile at `rect` slid across, then down, toward its middle at `x`,`y`, as
/// far as it goes clear of the others taken and the page's edges (upstream
/// `_slid`).
fn slid(rect: Rect, taken: &[Rect], page: Rect, x: f64, y: f64) -> Rect {
    let mut rect = rect;
    for is_column in [true, false] {
        let (low, high) = rect.span(is_column);
        let (page_low, page_high) = page.span(is_column);
        let mut shift = (if is_column { x } else { y }) - (low + high) / 2.0;
        if shift > 0.0 {
            shift = shift.min(page_high - high);
        } else {
            shift = shift.max(page_low - low);
        }
        let (cross_low, cross_high) = rect.span(!is_column);
        for other in taken {
            let (other_low, other_high) = other.span(!is_column);
            if other_low >= cross_high - HAIR || other_high <= cross_low + HAIR {
                continue;
            }
            let (other_low, other_high) = other.span(is_column);
            if shift > 0.0 && other_low > low {
                shift = shift.min((other_low - high).max(0.0));
            } else if shift < 0.0 && other_high < high {
                shift = shift.max((other_high - low).min(0.0));
            }
        }
        rect = if is_column {
            rect.moved(shift, 0.0)
        } else {
            rect.moved(0.0, shift)
        };
    }
    rect
}

/// A tile at `rect`, of this shape, grown as big as it can be up to `wanted`
/// wide, clear of the others taken and the page's edges, still over all of
/// `rect` (upstream `_grown`).
fn grown(rect: Rect, taken: &[Rect], page: Rect, shape: f64, wanted: f64) -> Rect {
    let mut best = rect;
    for (fx, fy) in ANCHORS {
        let x = rect.left + fx * rect.width();
        let y = rect.top + fy * rect.height();
        let mut width = wanted.min(grows_to(x, fx, page.left, page.right, 1.0));
        width = width.min(grows_to(y, fy, page.top, page.bottom, shape));
        for other in taken {
            width = width.min(
                meets(x, fx, other.left, other.right, 1.0)
                    .max(meets(y, fy, other.top, other.bottom, shape)),
            );
        }
        if width > best.width() + HAIR {
            let height = width / shape;
            let left = x - fx * width;
            let top = y - fy * height;
            best = Rect::new(left, top, left + width, top + height);
        }
    }
    best
}

/// How wide a tile grows, across (`scale` 1) or down (its shape), from a
/// point at `share` of its span, before it reaches `low` or `high`
/// (upstream `_grows_to`).
fn grows_to(at: f64, share: f64, low: f64, high: f64, scale: f64) -> f64 {
    let mut width = f64::INFINITY;
    if share > 0.0 {
        width = width.min((at - low) * scale / share);
    }
    if share < 1.0 {
        width = width.min((high - at) * scale / (1.0 - share));
    }
    width
}

/// How wide a tile grows, as in [`grows_to`], before it is over a span from
/// `low` to `high` by more than a hair (upstream `_meets`).
fn meets(at: f64, share: f64, low: f64, high: f64, scale: f64) -> f64 {
    let mut width = 0.0;
    if at >= high - HAIR {
        if share == 0.0 {
            return f64::INFINITY;
        }
        width = (at - high + HAIR) * scale / share;
    }
    if at <= low + HAIR {
        if share == 1.0 {
            return f64::INFINITY;
        }
        width = width.max((low + HAIR - at) * scale / (1.0 - share));
    }
    width
}

/// A tile at `spot`, of its shape, as big as it can be in what `by` leaves
/// of it (upstream `_set_aside`).
fn set_aside(spot: Rect, by: Rect) -> Option<Rect> {
    let shape = spot.width() / spot.height();
    let mut best: Option<Rect> = None;
    for room in [
        spot.with_right(spot.right.min(by.left)),
        spot.with_left(spot.left.max(by.right)),
        spot.with_bottom(spot.bottom.min(by.top)),
        spot.with_top(spot.top.max(by.bottom)),
    ] {
        if room.width() <= HAIR || room.height() <= HAIR {
            continue;
        }
        let width = room.width().min(room.height() * shape);
        if best.is_some_and(|best| width <= best.width()) {
            continue;
        }

        let height = width / shape;
        let left = room.left
            + away(spot.left, spot.right, by.left, by.right) * (room.width() - width);
        let top = room.top
            + away(spot.top, spot.bottom, by.top, by.bottom) * (room.height() - height);
        best = Some(Rect::new(left, top, left + width, top + height));
    }
    best
}

/// Where along a span from `low` to `high` something is put to be away from
/// another from `by_low` to `by_high` (upstream `_away`).
fn away(low: f64, high: f64, by_low: f64, by_high: f64) -> f64 {
    let before = (by_low - low).max(0.0);
    let after = (high - by_high).max(0.0);
    if before + after > HAIR {
        return after / (before + after);
    }

    let beyond = (by_high - by_low) - (high - low);
    if beyond <= HAIR {
        return 0.5;
    }
    ((low - by_low) / beyond).clamp(0.0, 1.0)
}

/// The room a tile is in across (`is_column`) or down (upstream `_Room`).
#[derive(Debug, Clone, Copy)]
pub struct Room {
    /// The nearest tile beside it before it, not over it.
    pub before: Option<Rect>,
    /// The nearest tile beside it after it, not over it.
    pub after: Option<Rect>,
    /// Where it begins, at them.
    pub begin: f64,
    /// Where it ends, at them.
    pub end: f64,
}

impl Room {
    /// Whether a tile, not the page's edge, is either side of it.
    pub fn is_by_tile(&self) -> bool {
        self.before.is_some() || self.after.is_some()
    }
}

/// The room a tile is in, across or down, and where it begins and ends
/// (upstream `_room`).
pub(crate) fn room(rect: Rect, others: &[Rect], page: Rect, is_column: bool) -> Room {
    let (low, high) = rect.span(is_column);
    let mut before: Option<Rect> = None;
    let mut after: Option<Rect> = None;
    for other in others {
        if !rect.is_beside(*other, is_column) {
            continue;
        }
        let (other_low, other_high) = other.span(is_column);
        if other_high <= low + NEAR {
            if before.is_none_or(|before| other_high > before.span(is_column).1) {
                before = Some(*other);
            }
        } else if other_low >= high - NEAR
            && after.is_none_or(|after| other_low < after.span(is_column).0)
        {
            after = Some(*other);
        }
    }

    let (mut begin, mut end) = page.span(is_column);
    if let Some(before) = before {
        begin = before.span(is_column).1;
    }
    if let Some(after) = after {
        end = after.span(is_column).0;
    }
    Room {
        before,
        after,
        begin,
        end,
    }
}

/// The room from `start` to `end` between a rect and the tile beside it, or
/// the page's edge (`None`), along what they share (upstream `_gap`).
pub(crate) fn gap(rect: Rect, other: Option<Rect>, start: f64, end: f64, is_column: bool) -> Option<Gap> {
    if end - start <= NEAR {
        return None;
    }
    let (mut low, mut high) = rect.span(!is_column);
    if let Some(other) = other {
        let (other_low, other_high) = other.span(!is_column);
        low = low.max(other_low);
        high = high.min(other_high);
    }
    Some(Gap {
        is_column,
        start,
        end,
        low,
        high,
        is_page: other.is_none(),
    })
}

/// The room before a rect and after it, where there is any (upstream
/// `_gaps_beside`).
pub(crate) fn gaps_beside(rect: Rect, others: &[Rect], page: Rect, is_column: bool) -> Vec<Gap> {
    let space = room(rect, others, page, is_column);
    let (low, high) = rect.span(is_column);
    let mut found: Vec<Gap> = Vec::new();
    if let Some(gap) = gap(rect, space.before, space.begin, low, is_column) {
        found.push(gap);
    }
    if let Some(gap) = gap(rect, space.after, high, space.end, is_column) {
        found.push(gap);
    }
    if found.len() == 2 && found[0].is_page && found[1].is_page {
        if (found[0].size() - found[1].size()).abs() < NEAR {
            return Vec::new();
        }
        let smallest = if found[1].size() < found[0].size() {
            found[1]
        } else {
            found[0]
        };
        return vec![smallest];
    }
    found
}

/// Whether two gaps are as big, but not by the page's same edge (upstream
/// `_is_same_size`).
pub fn is_same_size(gap: Gap, other: Gap) -> bool {
    if (gap.size() - other.size()).abs() >= NEAR {
        return false;
    }
    if gap.is_page && other.is_page {
        return (gap.start - other.start).abs() >= NEAR && (gap.end - other.end).abs() >= NEAR;
    }
    true
}

/// The room between each tile and those beside it, or the page's edges, each
/// once (upstream `_gaps_between`).
pub(crate) fn gaps_between(rects: &[Rect], page: Rect, is_column: bool) -> Vec<Gap> {
    let mut gaps: Vec<Gap> = Vec::new();
    for (index, rect) in rects.iter().enumerate() {
        let rest: Vec<Rect> = rects
            .iter()
            .enumerate()
            .filter(|(at, _)| *at != index)
            .map(|(_, r)| *r)
            .collect();
        for gap in gaps_beside(*rect, &rest, page, is_column) {
            if !gaps.contains(&gap) {
                gaps.push(gap);
            }
        }
    }
    gaps
}

/// Whether the rect holds the point, within the reach (upstream `_contains`).
fn contains(rect: Rect, x: f64, y: f64, reach: f64) -> bool {
    rect.left - reach <= x && x <= rect.right + reach && rect.top - reach <= y && y <= rect.bottom + reach
}

/// How far from `at` a span from `low` to `high` begins and ends, going the
/// way of `side` (upstream `_reach`).
pub(crate) fn reach(low: f64, high: f64, at: f64, side: i32) -> (f64, f64) {
    if side > 0 {
        (low - at, high - at)
    } else {
        (at - high, at - low)
    }
}

/// Which edge of a span a point is within the reach of (upstream `_side`).
fn side(at: f64, low: f64, high: f64, reach: f64) -> i32 {
    if (at - low).abs() <= reach {
        return -1;
    }
    if (at - high).abs() <= reach {
        return 1;
    }
    0
}

/// A lookup into an ordered `(id, rect)` list: the last one set wins for its
/// place, as a Python dict's does.
pub fn get_rect(rects: &[(String, Rect)], video_id: &str) -> Option<Rect> {
    rects
        .iter()
        .find(|(id, _)| id == video_id)
        .map(|(_, rect)| *rect)
}

/// Set a rect in an ordered list: in its place if it is there, else after
/// (Python dict assignment).
pub fn set_rect_into(rects: &mut Vec<(String, Rect)>, video_id: &str, rect: Rect) {
    if let Some(entry) = rects.iter_mut().find(|(id, _)| id == video_id) {
        entry.1 = rect;
    } else {
        rects.push((video_id.to_owned(), rect));
    }
}

/// Free Tiles: each video in a tile of its own, placed and sized by hand.
#[derive(Debug, Clone)]
pub struct FreeTiles {
    /// The tiles: the order is the stacking order, the one in front last.
    pub tiles: Vec<(String, Box)>,
    /// The page's width over its height.
    pub page_shape: f64,
    /// Its height in pixels, `None` not known.
    pub page_height: Option<f64>,
    /// What the tiles do as the area is resized.
    pub resize: TileResize,
    /// Whether they are shown as they were placed, in an area the page's
    /// size, not resized since.
    pub is_as_placed: bool,
    /// The videos whose tiles are locked.
    pub locked: Vec<String>,
    /// Where each locked tile was put, on a page of this width and height.
    pub homes: Vec<(String, (Box, f64, f64))>,
    /// Each video's shape, for its tile when it is added.
    pub shapes: BTreeMap<String, f64>,
}

impl Default for FreeTiles {
    fn default() -> Self {
        Self::new(Vec::new(), DEFAULT_SHAPE, Vec::new(), None, TileResize::Fit, false)
    }
}

/// What a video is taken to be shaped like until its own shape is known.
pub use crate::layout::flow::DEFAULT_SHAPE;

impl FreeTiles {
    /// Free Tiles with these tiles, in this order.
    pub fn new(
        tiles: Vec<(String, Box)>,
        page_shape: f64,
        locked: Vec<String>,
        page_height: Option<f64>,
        resize: TileResize,
        is_as_placed: bool,
    ) -> Self {
        Self {
            tiles,
            page_shape,
            page_height,
            resize,
            is_as_placed,
            locked,
            homes: Vec::new(),
            shapes: BTreeMap::new(),
        }
    }

    /// A copy, as upstream's `copy`: the tiles, the locks and where they
    /// were put, the video shapes.
    pub fn copy(&self) -> Self {
        self.clone()
    }

    /// No tiles, no locks, no homes.
    pub fn clear(&mut self) {
        self.tiles = Vec::new();
        self.locked = Vec::new();
        self.homes = Vec::new();
    }

    /// A video's shape, or the default.
    pub fn shape_of(&self, video_id: &str) -> f64 {
        self.shapes
            .get(video_id)
            .copied()
            .unwrap_or(DEFAULT_SHAPE)
    }

    /// Whether a tile is locked.
    pub fn is_locked(&self, video_id: &str) -> bool {
        self.locked.iter().any(|id| id == video_id)
    }

    /// A tile's box, if it has one.
    pub fn box_of(&self, video_id: &str) -> Option<Box> {
        self.tiles
            .iter()
            .find(|(id, _)| id == video_id)
            .map(|(_, b)| *b)
    }

    /// Set a tile's box, in its place if it is there (as a Python dict does).
    pub fn set_box(&mut self, video_id: &str, b: Box) {
        if let Some(entry) = self.tiles.iter_mut().find(|(id, _)| id == video_id) {
            entry.1 = b;
        } else {
            self.tiles.push((video_id.to_owned(), b));
        }
    }

    // --- the page ---

    /// The page an area of this size, the tiles as they are on it.
    pub fn set_page(&mut self, width: f64, height: f64) {
        self.page_shape = width / height;
        self.page_height = Some(height);
        self.is_as_placed = true;
    }

    /// The page made an area of this size, all of it, the tiles where they
    /// are shown in it.
    pub fn fill(&mut self, width: f64, height: f64) {
        if width <= 0.0 || height <= 0.0 {
            return;
        }
        self.tiles = self.boxes(width, height);
        self.set_page(width, height);
    }

    /// A copy filled to an area of this size.
    pub fn filled(&self, width: f64, height: f64) -> Self {
        let mut tiles = self.copy();
        tiles.fill(width, height);
        tiles
    }

    /// What the tiles do as an area, of this size now, is resized.
    pub fn set_resize(&mut self, resize: TileResize, width: f64, height: f64) {
        if resize == TileResize::Keep {
            self.fill(width, height);
        } else {
            self.is_as_placed = false;
        }
        self.resize = resize;
    }

    /// The area the tiles are shown in this size now.
    pub fn resized_to(&mut self, width: f64, height: f64) {
        if !self.is_page_size(width, height) {
            self.is_as_placed = false;
        }
    }

    /// Whether an area of this size is the page's.
    pub fn is_page_size(&self, width: f64, height: f64) -> bool {
        let Some(page_height) = self.page_height else {
            return false;
        };
        if page_height == 0.0 {
            return false;
        }
        let page_width = page_height * self.page_shape;
        (width - page_width).abs() < NEAR && (height - page_height).abs() < NEAR
    }

    /// The tiles as shares of an area of this size, in stacking order.
    pub fn boxes(&self, width: f64, height: f64) -> Vec<(String, Box)> {
        if width <= 0.0 || height <= 0.0 || self.tiles.is_empty() {
            return self.tiles.clone();
        }
        if self.is_as_placed && self.is_page_size(width, height) {
            return self.tiles.clone();
        }

        let page_height = self
            .page_height
            .unwrap_or_else(|| height.min(width / self.page_shape));
        let max_scale = if self.resize == TileResize::Keep {
            1.0
        } else {
            f64::INFINITY
        };
        let rects = self.rects(page_height * self.page_shape, page_height);
        fitted(&rects, width, height, max_scale)
            .into_iter()
            .map(|(video_id, rect)| (video_id, rect.as_box(width, height)))
            .collect()
    }

    /// The tiles on a page of this size, in its pixels.
    pub fn rects(&self, page_width: f64, page_height: f64) -> Vec<(String, Rect)> {
        let page = Rect::page(page_width, page_height);
        self.tiles
            .iter()
            .map(|(video_id, b)| (video_id.clone(), Rect::of_box(*b, page)))
            .collect()
    }

    /// A tile put at a rect on a page of this size.
    pub fn set_rect(&mut self, video_id: &str, rect: Rect, page_width: f64, page_height: f64) {
        self.set_box(video_id, rect.as_box(page_width, page_height));
        if self.is_locked(video_id) {
            self.set_home(video_id, rect, page_width, page_height);
        }
    }

    /// Where a locked tile was put, on a page of this size.
    pub fn set_home(&mut self, video_id: &str, rect: Rect, page_width: f64, page_height: f64) {
        let home = (rect.as_box(page_width, page_height), page_width, page_height);
        if let Some(entry) = self.homes.iter_mut().find(|(id, _)| id == video_id) {
            entry.1 = home;
        } else {
            self.homes.push((video_id.to_owned(), home));
        }
    }

    /// A locked tile's home where it is now, on the page as it is.
    pub fn set_home_here(&mut self, video_id: &str) {
        let (Some(page_height), Some(b)) = (self.page_height, self.box_of(video_id)) else {
            return;
        };
        let home = (b, self.page_shape * page_height, page_height);
        if let Some(entry) = self.homes.iter_mut().find(|(id, _)| id == video_id) {
            entry.1 = home;
        } else {
            self.homes.push((video_id.to_owned(), home));
        }
    }

    /// The tile at a point on the page and what of it is there (upstream
    /// `handle_at`).
    pub fn handle_at(
        &self,
        x: f64,
        y: f64,
        page_width: f64,
        page_height: f64,
        is_locked_held: bool,
    ) -> Option<(String, (i32, i32))> {
        let fixed: Vec<String> = if is_locked_held {
            Vec::new()
        } else {
            self.locked.clone()
        };
        let rects = self.rects(page_width, page_height);

        let mut inside: Vec<String> = rects
            .iter()
            .rev()
            .filter(|(_, rect)| contains(*rect, x, y, 0.0))
            .map(|(id, _)| id.clone())
            .collect();
        let locked_rects: Vec<Rect> = inside
            .iter()
            .filter(|id| fixed.contains(id))
            .filter_map(|id| get_rect(&rects, id))
            .collect();
        let others: Vec<String> = rects
            .iter()
            .filter(|(id, _)| !inside.contains(id))
            .filter(|(id, _)| !fixed.contains(id))
            .filter(|(_, rect)| !locked_rects.iter().any(|locked| rect.overlaps_near(*locked)))
            .map(|(id, _)| id.clone())
            .collect();
        while let Some(last) = inside.last() {
            if fixed.contains(last) {
                inside.pop();
            } else {
                break;
            }
        }

        for video_id in inside.iter().chain(others.iter()) {
            let Some(rect) = get_rect(&rects, video_id) else {
                continue;
            };
            let reach = LINE_REACH.min(rect.width() / 4.0).min(rect.height() / 4.0);
            if !contains(rect, x, y, LINE_REACH) {
                continue;
            }

            let side_x = side(x, rect.left, rect.right, reach);
            let side_y = side(y, rect.top, rect.bottom, reach);
            if (side_x, side_y) != super::types::MOVE || inside.contains(video_id) {
                return Some((video_id.clone(), (side_x, side_y)));
            }
        }

        None
    }

    // --- layout ---

    /// As a grid of as many cells would be, near enough square.
    pub fn displayed_size(&self) -> (usize, usize) {
        let count = self.tiles.len().max(1);
        let cols = (count as f64).sqrt().ceil() as usize;
        (cols, count.div_ceil(cols))
    }

    /// The videos as the tiles are read, row by row (on a page one high).
    pub fn order(&self) -> Vec<String> {
        read_in_rows(&self.rects(self.page_shape, 1.0), false)
    }

    /// Whether the tiles hold this video.
    pub fn contains(&self, video_id: &str) -> bool {
        self.box_of(video_id).is_some()
    }

    /// Each video put where there is the most room for it; those there is
    /// not room enough for, left over.
    pub fn add(&mut self, video_ids: &[String]) -> Vec<String> {
        let mut leftover = Vec::new();
        for video_id in video_ids {
            if self.contains(video_id) {
                continue;
            }
            let Some(rect) = self.room_for(self.shape_of(video_id)) else {
                leftover.push(video_id.clone());
                continue;
            };
            let page_shape = self.page_shape;
            self.set_rect(video_id, rect, page_shape, 1.0);
        }
        self.restack();
        leftover
    }

    /// A tile taken out, with its lock and its home.
    pub fn remove(&mut self, video_id: &str) {
        self.tiles.retain(|(id, _)| id != video_id);
        self.locked.retain(|id| id != video_id);
        self.homes.retain(|(id, _)| id != video_id);
    }

    /// No room is kept for videos not added yet.
    pub fn free_capacity(&self) -> Option<usize> {
        None
    }

    /// Where a tile is, as it is shown in an area of this size, and the
    /// others around it.
    pub fn place_of(&self, video_id: &str, width: f64, height: f64) -> Option<TilePlace> {
        let filled = self.filled(width, height);
        let rects = filled.rects(filled.page_shape, 1.0);
        Some(TilePlace {
            box_shape: filled.box_of(video_id)?,
            depth: self.tiles.iter().position(|(id, _)| id == video_id)?,
            is_locked: self.is_locked(video_id),
            shape: filled.page_shape,
            others: rects
                .into_iter()
                .filter(|(id, _)| id != video_id)
                .collect(),
        })
    }

    /// A video's tile back where it was beside the others still there
    /// (upstream `put_back`).
    pub fn put_back(&mut self, video_id: &str, place: &TilePlace, is_over: bool) -> bool {
        self.tiles.retain(|(id, _)| id != video_id);
        let others = self.rects(self.page_shape, 1.0);
        let keyed: Vec<(String, Rect)> = others.clone();
        let rect = beside(place, &keyed).unwrap_or_else(|| box_rect(place.box_shape, self.page_shape));
        if others.iter().any(|(id, other)| {
            (!is_over || self.is_locked(id)) && rect.overlaps(*other, NEAR_SHARE)
        }) {
            return false;
        }

        let b = Box::new(
            rect.left / self.page_shape,
            rect.top,
            rect.right / self.page_shape,
            rect.bottom,
        );
        let at = place.depth.min(self.tiles.len());
        self.tiles.insert(at, (video_id.to_owned(), b));
        if place.is_locked {
            if !self.is_locked(video_id) {
                self.locked.push(video_id.to_owned());
            }
            self.set_home_here(video_id);
        }
        self.restack();

        let page = Rect::page(self.page_shape, 1.0);
        if self.page_height.is_some_and(|height| height != 0.0) && !is_near_inside(rect, page) {
            self.is_as_placed = false;
            let (shape, page_height) = (self.page_shape, self.page_height.unwrap_or(0.0));
            self.fill(page_height * shape, page_height);
        }
        true
    }

    /// The tiles made as big as the page lets them, all together, kept where
    /// they are among themselves, in the middle of it.
    pub fn fit_to_page(&mut self) {
        let rects = self.rects(self.page_shape, 1.0);
        if rects.is_empty() {
            return;
        }

        for (video_id, rect) in fitted(&rects, self.page_shape, 1.0, f64::INFINITY) {
            let page_shape = self.page_shape;
            self.set_rect(&video_id, rect, page_shape, 1.0);
        }
    }

    /// A video's tile made its shape, as big as it can be inside the tile it
    /// had, in the middle of it; locked, left as it is.
    pub fn fit_shape(&mut self, video_id: &str, shape: f64) {
        if self.is_locked(video_id) {
            return;
        }
        let Some(b) = self.box_of(video_id) else {
            return;
        };
        let rect = box_rect(b, self.page_shape);
        let width = rect.width().min(rect.height() * shape);
        let height = width / shape;
        let left = rect.center_x() - width / 2.0;
        let top = rect.center_y() - height / 2.0;
        let page_shape = self.page_shape;
        self.set_rect(
            video_id,
            Rect::new(left, top, left + width, top + height),
            page_shape,
            1.0,
        );
    }

    /// Whether a video's tile is this shape, near enough.
    pub fn is_shaped(&self, video_id: &str, shape: f64) -> bool {
        let Some(b) = self.box_of(video_id) else {
            return false;
        };
        let rect = box_rect(b, self.page_shape);
        (rect.width() / rect.height() / shape).ln().abs() <= SHAPE_NEAR
    }

    /// The most room a tile has, on a page one high (upstream `room_around`).
    pub fn room_around(&self, video_id: &str) -> Option<Rect> {
        let mut rects = self.rects(self.page_shape, 1.0);
        let rect = get_rect(&rects, video_id)?;
        rects.retain(|(id, _)| id != video_id);
        if self.locked.iter().any(|id| {
            get_rect(&rects, id).is_some_and(|locked| rect.overlaps(locked, NEAR_SHARE))
        }) {
            return None;
        }
        let walls: Vec<Rect> = rects
            .iter()
            .filter(|(_, other)| !rect.overlaps(*other, NEAR_SHARE))
            .map(|(_, other)| *other)
            .collect();
        let page = Rect::page(self.page_shape, 1.0);

        let mut lefts: Vec<f64> = vec![page.left];
        for wall in &walls {
            if wall.right <= rect.left + NEAR_SHARE && !lefts.contains(&wall.right) {
                lefts.push(wall.right);
            }
        }
        let mut rights: Vec<f64> = vec![page.right];
        for wall in &walls {
            if wall.left >= rect.right - NEAR_SHARE && !rights.contains(&wall.left) {
                rights.push(wall.left);
            }
        }

        let mut spaces: Vec<Rect> = Vec::new();
        for &left in &lefts {
            for &right in &rights {
                let (left, right) = (left.min(rect.left), right.max(rect.right));
                let along: Vec<Rect> = walls
                    .iter()
                    .filter(|w| w.left < right - NEAR_SHARE && w.right > left + NEAR_SHARE)
                    .copied()
                    .collect();
                if along.iter().any(|w| {
                    w.top < rect.bottom - NEAR_SHARE && w.bottom > rect.top + NEAR_SHAPE_GUARD
                }) {
                    continue;
                }
                let top = along
                    .iter()
                    .filter(|w| w.bottom <= rect.top + NEAR_SHARE)
                    .fold(None::<f64>, |low, w| Some(low.map_or(w.bottom, |low| low.max(w.bottom))))
                    .unwrap_or(page.top);
                let bottom = along
                    .iter()
                    .filter(|w| w.top >= rect.bottom - NEAR_SHARE)
                    .fold(None::<f64>, |high, w| {
                        Some(high.map_or(w.top, |high| high.min(w.top)))
                    })
                    .unwrap_or(page.bottom);
                spaces.push(Rect::new(
                    left,
                    top.min(rect.top),
                    right,
                    bottom.max(rect.bottom),
                ));
            }
        }

        let most = spaces
            .iter()
            .fold(f64::NEG_INFINITY, |most, r| most.max(r.width() * r.height()));
        if most - rect.width() * rect.height() < NEAR_SHARE * NEAR_SHARE {
            return None;
        }

        let shape = self.shape_of(video_id);
        let mut best: Option<(f64, Rect)> = None;
        for space in spaces {
            if space.width() * space.height() <= most * (1.0 - 1e-9) {
                continue;
            }
            let distance = (space.width() / space.height() / shape).ln().abs();
            if best.is_none_or(|(kept, _)| distance < kept) {
                best = Some((distance, space));
            }
        }
        best.map(|(_, space)| space)
    }

    /// The videos swapped about among the tiles, which stay put; those in
    /// locked tiles stay in them.
    ///
    /// Upstream draws from `random`; this draws from a fixed sequence so a
    /// test and a repeat run see the same layout (recorded in ADR 0022).
    pub fn shuffle(&mut self) {
        let ids: Vec<String> = self
            .tiles
            .iter()
            .filter(|(id, _)| !self.is_locked(id))
            .map(|(id, _)| id.clone())
            .collect();
        if ids.len() <= 1 {
            return;
        }
        let shuffled = shuffled_order(&ids);
        let mut others = shuffled.into_iter();
        let mut tiles = Vec::with_capacity(self.tiles.len());
        for (video_id, b) in &self.tiles {
            let id = if self.is_locked(video_id) {
                video_id.clone()
            } else {
                others.next().unwrap_or_else(|| video_id.clone())
            };
            tiles.push((id, *b));
        }
        self.tiles = tiles;
    }

    /// A video's id replaced by another's, everywhere: the tiles, the locks
    /// and the homes.
    pub fn replace_id(&mut self, old_id: &str, new_id: &str) {
        for (id, _) in &mut self.tiles {
            if id == old_id {
                *id = new_id.to_owned();
            }
        }
        for id in &mut self.locked {
            if id == old_id {
                *id = new_id.to_owned();
            }
        }
        for (id, _) in &mut self.homes {
            if id == old_id {
                *id = new_id.to_owned();
            }
        }
    }

    /// A video dropped on another's tile takes it: the two trade places, or,
    /// replacing, the other is closed; a lock stays with the tile.
    pub fn drop(
        &mut self,
        video_ids: &[String],
        is_replace: bool,
        src_id: Option<&str>,
        dst_id: Option<&str>,
    ) -> Vec<String> {
        let Some(src_id) = src_id else {
            return self.add(video_ids);
        };
        let Some(dst_id) = dst_id else {
            return Vec::new();
        };
        if dst_id == src_id || !self.contains(dst_id) {
            return Vec::new();
        }

        let (Some(src_box), Some(dst_box)) = (self.box_of(src_id), self.box_of(dst_id)) else {
            return Vec::new();
        };
        self.set_box(src_id, dst_box);
        if is_replace {
            self.tiles.retain(|(id, _)| id != dst_id);
        } else {
            self.set_box(dst_id, src_box);
        }

        let traded = |id: &str| -> String {
            if id == src_id {
                dst_id.to_owned()
            } else if id == dst_id {
                src_id.to_owned()
            } else {
                id.to_owned()
            }
        };
        self.locked = self
            .locked
            .iter()
            .map(|id| traded(id))
            .filter(|id| self.contains(id))
            .collect();
        let locked = self.locked.clone();
        self.homes = self
            .homes
            .iter()
            .map(|(id, home)| (traded(id), *home))
            .filter(|(id, _)| locked.contains(id))
            .collect();
        self.restack();
        Vec::new()
    }

    // --- one over another ---

    /// A tile put in front of all the others, or behind them.
    pub fn stack(&mut self, video_id: &str, is_front: bool) {
        let Some(at) = self.tiles.iter().position(|(id, _)| id == video_id) else {
            return;
        };
        let entry = self.tiles.remove(at);
        if is_front {
            self.tiles.push(entry);
        } else {
            self.tiles.insert(0, entry);
        }
        self.restack();
    }

    /// A tile locked, and put in front of all the others, or let go of.
    pub fn set_locked(&mut self, video_id: &str, is_locked: bool) {
        if is_locked {
            if !self.is_locked(video_id) {
                self.locked.push(video_id.to_owned());
            }
            self.set_home_here(video_id);
            self.stack(video_id, true);
        } else {
            self.locked.retain(|id| id != video_id);
            self.homes.retain(|(id, _)| id != video_id);
        }
    }

    /// Every tile let go of.
    pub fn unlock_all(&mut self) {
        self.locked = Vec::new();
        self.homes = Vec::new();
    }

    /// These locked tiles in an area of this size, where they were put
    /// (upstream `home_rects`).
    pub fn home_rects(&self, video_ids: &[String], width: f64, height: f64) -> Vec<(String, Rect)> {
        let mut put: Vec<(String, (Rect, f64, f64))> = Vec::new();
        for video_id in video_ids {
            if !self.is_locked(video_id) {
                continue;
            }
            let Some((_, (b, page_width, page_height))) =
                self.homes.iter().find(|(id, _)| id == video_id)
            else {
                continue;
            };
            let rect = Rect::of_box(*b, Rect::page(*page_width, *page_height));
            put.push((video_id.clone(), (rect, *page_width, *page_height)));
        }

        for shrink in super::types::HOME_SHRINKS {
            let found: Vec<(String, Rect)> = put
                .iter()
                .map(|(id, (rect, page_width, page_height))| {
                    (
                        id.clone(),
                        kept_in_place(*rect, *page_width, *page_height, width, height, shrink),
                    )
                })
                .collect();
            let rects: Vec<Rect> = found.iter().map(|(_, rect)| *rect).collect();
            let mut overlaps = false;
            for (i, a) in rects.iter().enumerate() {
                for b in &rects[i + 1..] {
                    if a.overlaps_near(*b) {
                        overlaps = true;
                    }
                }
            }
            if !overlaps {
                return found;
            }
        }
        Vec::new()
    }

    /// The locked tiles in front of the others.
    fn restack(&mut self) {
        let mut tiles: Vec<(String, Box)> = Vec::with_capacity(self.tiles.len());
        tiles.extend(
            self.tiles
                .iter()
                .filter(|(id, _)| !self.is_locked(id))
                .cloned(),
        );
        tiles.extend(
            self.tiles
                .iter()
                .filter(|(id, _)| self.is_locked(id))
                .cloned(),
        );
        self.tiles = tiles;
    }

    /// Whether another tile, not one of those apart, is over this one.
    pub fn is_under(&self, video_id: &str, apart_from: &[String]) -> bool {
        let ids: Vec<String> = self
            .tiles
            .iter()
            .map(|(id, _)| id.clone())
            .filter(|id| !apart_from.contains(id) || id == video_id)
            .collect();
        let Some(at) = ids.iter().position(|id| id == video_id) else {
            return false;
        };
        let in_front = ids[at + 1..].to_vec();
        self.overlaps_any(video_id, &self.alike(video_id, &in_front))
    }

    /// Whether this tile is over another, not one of those apart.
    pub fn is_over_tile(&self, video_id: &str, apart_from: &[String]) -> bool {
        let ids: Vec<String> = self
            .tiles
            .iter()
            .map(|(id, _)| id.clone())
            .filter(|id| !apart_from.contains(id) || id == video_id)
            .collect();
        let Some(at) = ids.iter().position(|id| id == video_id) else {
            return false;
        };
        let behind = ids[..at].to_vec();
        self.overlaps_any(video_id, &self.alike(video_id, &behind))
    }

    /// Whether this tile and another, not locked, are one over the other.
    pub fn is_crowded(&self, video_id: &str) -> bool {
        let others: Vec<String> = self
            .tiles
            .iter()
            .map(|(id, _)| id.clone())
            .filter(|id| id != video_id && !self.is_locked(id))
            .collect();
        self.overlaps_any(video_id, &others)
    }

    /// Those of the tiles that are locked if this one is, else those not.
    fn alike(&self, video_id: &str, ids: &[String]) -> Vec<String> {
        let is_locked = self.is_locked(video_id);
        ids.iter()
            .filter(|id| self.is_locked(id) == is_locked)
            .cloned()
            .collect()
    }

    /// Whether this tile and any of the others are one over the other.
    fn overlaps_any(&self, video_id: &str, others: &[String]) -> bool {
        let rects = self.rects(self.page_shape, 1.0);
        let Some(rect) = get_rect(&rects, video_id) else {
            return false;
        };
        others.iter().any(|id| {
            get_rect(&rects, id).is_some_and(|other| rect.overlaps(other, NEAR_SHARE))
        })
    }

    /// Whether any tile is over another, locked or not.
    pub fn is_stacked(&self) -> bool {
        let ids: Vec<String> = self.tiles.iter().map(|(id, _)| id.clone()).collect();
        ids.iter()
            .enumerate()
            .any(|(at, id)| self.overlaps_any(id, &ids[at + 1..]))
    }

    /// Room made for a tile: each one it is over or under set aside, but
    /// none to less than [`ROOM_SHARE`] of its width, nor one locked.
    pub fn make_room(&mut self, video_id: &str) -> bool {
        let mut rects = self.rects(self.page_shape, 1.0);
        let Some(by) = get_rect(&rects, video_id) else {
            return false;
        };
        rects.retain(|(id, _)| id != video_id);
        let page = Rect::page(self.page_shape, 1.0);
        let pushed = pushed_aside(
            &rects,
            by,
            page,
            |spot| ROOM_SHARE * spot.width().min(spot.height()),
            None,
            &self.locked,
            None,
        );
        let Some(pushed) = pushed else {
            return false;
        };

        for (other_id, rect) in pushed {
            let page_shape = self.page_shape;
            self.set_rect(&other_id, rect, page_shape, 1.0);
        }
        true
    }

    /// Tiles laid out anew at boxes, as shares of the page, the others left
    /// where they are.
    pub fn arrange(&mut self, boxes: &[(String, Box)]) {
        let mut tiles: Vec<(String, Box)> = Vec::with_capacity(self.tiles.len());
        for (video_id, b) in boxes {
            tiles.push((video_id.clone(), *b));
        }
        for (video_id, b) in &self.tiles {
            if !boxes.iter().any(|(id, _)| id == video_id) {
                tiles.push((video_id.clone(), *b));
            }
        }
        self.tiles = tiles;
        self.restack();
    }

    // --- room ---

    /// Where a tile of this shape goes, on a page one high (upstream
    /// `_room_for`).
    fn room_for(&self, shape: f64) -> Option<Rect> {
        let rects: Vec<Rect> = self
            .rects(self.page_shape, 1.0)
            .iter()
            .map(|(_, rect)| *rect)
            .collect();
        if rects.is_empty() {
            return None;
        }

        let mut areas: Vec<f64> = rects.iter().map(|r| r.width() * r.height()).collect();
        areas.sort_by(f64::total_cmp);
        let wanted = (areas[areas.len() / 2] * shape).sqrt();

        let page = Rect::page(self.page_shape, 1.0);
        let rect = most_room(&rects, page, shape, wanted, None)?;
        if rect.width() < wanted * ROOM_SHARE {
            return None;
        }
        Some(rect)
    }
}

/// A dozen or so tiles swapped about among themselves, from a fixed sequence
/// (see [`FreeTiles::shuffle`]).
fn shuffled_order(ids: &[String]) -> Vec<String> {
    let mut shuffled: Vec<String> = ids.to_vec();
    let mut state: u64 = 0x2545_F491_4F6C_DD1D;
    for index in (1..shuffled.len()).rev() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let at = (state % (index as u64 + 1)) as usize;
        shuffled.swap(index, at);
    }
    if shuffled == ids && shuffled.len() > 1 {
        shuffled.swap(0, 1);
    }
    shuffled
}

/// A hair off a tile's top, for `room_around`'s "over that span" test.
const NEAR_SHAPE_GUARD: f64 = NEAR_SHARE;

/// A rect's place in a list, for the bridge.
pub fn rects_to_boxes(rects: &[(String, Rect)], width: f64, height: f64) -> Vec<(String, Box)> {
    rects
        .iter()
        .map(|(id, rect)| (id.clone(), rect.as_box(width, height)))
        .collect()
}

/// A guide line to a row of numbers, for the bridge and the tests.
pub fn guide_summary(guide: &Guide) -> String {
    format!(
        "{} {} {} {} {}",
        if guide.is_column { "col" } else { "row" },
        guide.position,
        guide.start,
        guide.end,
        guide.kind.as_str()
    )
}

/// Unused marker so the crate's `MIN_CELL`/`STEPS` stay referenced where the
/// upstream module they come from says they belong.
pub(crate) const _CONSTANTS: (f64, usize) = (MIN_CELL, STEPS);

#[cfg(test)]
mod tests {
    use super::*;

    fn tiles(spec: &[(&str, [f64; 4])]) -> Vec<(String, Box)> {
        spec.iter()
            .map(|(id, b)| ((*id).to_owned(), Box::new(b[0], b[1], b[2], b[3])))
            .collect()
    }

    #[test]
    fn an_empty_page_has_no_room_for_anything() {
        // Upstream `_room_for` returns None with no rects: `add` leaves every
        // video over (the oracle pins this in `empty_add_leftover_cases`).
        let mut free = FreeTiles::default();
        let leftover = free.add(&["a".to_owned(), "b".to_owned()]);
        assert_eq!(leftover, vec!["a".to_owned(), "b".to_owned()]);
        assert!(free.tiles.is_empty());
    }

    #[test]
    fn reading_in_rows_groups_a_row_by_its_first_tiles_bottom() {
        let rects = vec![
            ("c".to_owned(), Rect::new(600.0, 400.0, 900.0, 500.0)),
            ("a".to_owned(), Rect::new(0.0, 0.0, 500.0, 300.0)),
            ("b".to_owned(), Rect::new(510.0, 20.0, 590.0, 120.0)),
            ("d".to_owned(), Rect::new(10.0, 310.0, 500.0, 390.0)),
        ];
        assert_eq!(read_in_rows(&rects, false), vec!["a", "b", "d", "c"]);
    }

    #[test]
    fn a_locked_tile_is_restacked_in_front() {
        let mut free = FreeTiles::new(
            tiles(&[("a", [0.0, 0.0, 0.5, 0.5]), ("b", [0.5, 0.0, 1.0, 0.5])]),
            DEFAULT_SHAPE,
            Vec::new(),
            Some(720.0),
            TileResize::Fit,
            true,
        );
        free.set_locked("a", true);
        assert_eq!(
            free.tiles.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(),
            vec!["b", "a"]
        );
        assert!(free.is_locked("a"));
        assert!(free.homes.iter().any(|(id, _)| id == "a"));
        free.set_locked("a", false);
        assert!(!free.is_locked("a"));
        assert!(free.homes.is_empty());
    }

    #[test]
    fn a_fill_keeps_the_tiles_where_they_are_shown() {
        let mut free = FreeTiles::new(
            tiles(&[("a", [0.0, 0.0, 0.5, 1.0]), ("b", [0.5, 0.0, 1.0, 1.0])]),
            DEFAULT_SHAPE,
            Vec::new(),
            Some(720.0),
            TileResize::Fit,
            true,
        );
        free.resized_to(1600.0, 900.0);
        assert!(!free.is_as_placed);
        let boxes = free.boxes(1600.0, 900.0);
        assert_eq!(boxes.len(), 2);
        free.fill(1600.0, 900.0);
        assert!(free.is_page_size(1600.0, 900.0));
        assert!(free.is_as_placed);
    }

    #[test]
    fn home_rects_keeps_a_locked_tile_where_it_was_put() {
        let mut free = FreeTiles::new(
            tiles(&[("a", [0.0, 0.0, 0.5, 1.0]), ("b", [0.5, 0.0, 1.0, 1.0])]),
            DEFAULT_SHAPE,
            Vec::new(),
            Some(720.0),
            TileResize::Fit,
            true,
        );
        free.fill(1280.0, 720.0);
        free.set_locked("a", true);
        let homes = free.home_rects(&["a".to_owned()], 900.0, 1200.0);
        assert_eq!(homes.len(), 1);
        assert!(homes[0].1.is_finite());
    }

    #[test]
    fn the_displayed_size_is_the_square_grids() {
        let mut free = FreeTiles::default();
        for count in 1..=7 {
            let mut spec: Vec<(String, Box)> = Vec::new();
            for at in 0..count {
                let column = at % 3;
                let row = at / 3;
                spec.push((
                    format!("v{at}"),
                    Box::new(
                        column as f64 / 3.0,
                        row as f64 / 3.0,
                        (column + 1) as f64 / 3.0,
                        (row + 1) as f64 / 3.0,
                    ),
                ));
            }
            free.tiles = spec;
            let (cols, rows) = free.displayed_size();
            assert!(cols * rows >= count);
            assert_eq!(cols, (count as f64).sqrt().ceil() as usize);
        }
    }
}
