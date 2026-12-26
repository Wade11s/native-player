//! Free Tiles' Arrange: the tiles not locked laid out anew around those that
//! are, and the locked tiles of Mosaic giving a little where that closes a
//! gap.
//!
//! Ported from upstream GridPlayer's `gridplayer/utils/layout/arrange.py`
//! (commit `0d39520`), GPL-3.0-or-later.
//!
//! The room the locked tiles leave is cut along their edges into pieces, each
//! cut going right across what it cuts. The videos are shared out among the
//! pieces in the order they are read, and each piece is laid out as Fit
//! Shapes lays out the window. Of the ways to cut the room, the one that
//! shows the videos best is kept.

use std::collections::HashMap;

use crate::layout::boxes::Box;
use crate::layout::flow::is_much_better;
use crate::layout::lines::MIN_CELL;

use super::fit_shapes::{fit_lines, justified_boxes, reorder_candidates};
use super::free_tiles::read_in_rows;
use super::types::{Rect, HAIR, NEAR};

/// How much of each picture a piece's tiles may leave out to fill it, in
/// percent (upstream `FILL_CROPS`).
pub const FILL_CROPS: [i64; 9] = [0, 5, 10, 15, 20, 25, 30, 40, 50];
/// The share of a piece its tiles must cover to fill it (upstream `FILLED`).
pub const FILLED: f64 = 0.999;
/// How many times the tiles are laid out at most (upstream
/// `ARRANGE_ROUNDS`).
pub const ARRANGE_ROUNDS: usize = 8;
/// With Reorder to Fit, how many orders two videos swapped are tried at most
/// (upstream `REORDER_TRIES`).
pub const REORDER_TRIES: usize = 200;
/// How much bigger or smaller, each way, a locked tile may be made in Mosaic
/// to close the room the others leave (upstream `GIVES`).
pub const GIVES: [f64; 7] = [1.0, 0.95, 1.05, 0.9, 1.1, 0.85, 1.15];
/// The give a tile has is kept while another leaves no more than this share
/// of the area less empty (upstream `GIVE_KEEP`).
pub const GIVE_KEEP: f64 = 0.01;
/// A give that leaves less than this share of the area empty is not looked
/// past (upstream `GIVE_ENOUGH`).
pub const GIVE_ENOUGH: f64 = 0.01;
/// The share a piece's videos leave around them, evenly (upstream `CENTRED`).
const CENTRED: (f64, f64) = (0.5, 0.5);
/// How much a tile stretched by cropping counts (upstream `STRETCH_WORTH`),
/// from the justified module this shares with P1.4.
use crate::layout::justified::STRETCH_WORTH;

/// A piece's videos in the lines they were laid out in (upstream `_Run`).
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    /// The videos, in the order they go in the lines.
    pub ids: Vec<String>,
    /// How many videos each line takes.
    pub lines: Vec<usize>,
    /// Whether the lines are columns.
    pub is_columns: bool,
}

/// Videos laid out in a piece, or in them all (upstream `_Laid`).
#[derive(Debug, Clone, PartialEq)]
pub struct Laid {
    /// How well that shows them.
    pub score: f64,
    /// Where each goes, in the area's pixels.
    pub rects: Vec<(String, Rect)>,
    /// Each piece's run.
    pub runs: Vec<Run>,
}

/// How the videos were arranged: the room cut down first or along, and each
/// piece's run (upstream `_Plan`).
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// Whether the room was cut down first.
    pub is_down: bool,
    /// Each piece's run.
    pub runs: Vec<Run>,
}

/// What `arrange_around` keeps from one call to the next, for the same
/// videos, shapes and crop limit (upstream `ArrangeCache`).
#[derive(Debug, Clone, Default)]
pub struct ArrangeCache {
    /// How they were arranged the last time.
    pub plan: Option<Plan>,
}

/// A piece's lay-out, keyed by the piece, its videos and the order they go
/// down columns in: the cache `arrange_giving` shares between its trials.
type LaidKey = (u64, u64, u64, u64, Vec<String>, Vec<String>);

/// The lay-outs worked out so far, for the calls that share it.
#[derive(Debug, Default)]
pub struct LaidCache {
    entries: HashMap<LaidKey, Laid>,
}

impl LaidCache {
    fn get(&self, piece: Rect, ids: &[String], columns: &[String]) -> Option<&Laid> {
        self.entries.get(&key_of(piece, ids, columns))
    }

    fn insert(&mut self, piece: Rect, ids: &[String], columns: &[String], laid: Laid) -> Laid {
        self.entries
            .insert(key_of(piece, ids, columns), laid.clone());
        laid
    }
}

fn key_of(piece: Rect, ids: &[String], columns: &[String]) -> LaidKey {
    (
        piece.left.to_bits(),
        piece.top.to_bits(),
        piece.right.to_bits(),
        piece.bottom.to_bits(),
        ids.to_vec(),
        columns.to_vec(),
    )
}

/// Where each video goes, as shares of an area of this size, around the walls
/// in it (the locked tiles; all of these in pixels). `None` if the walls
/// leave no room for a tile.
pub fn arrange_around(
    width: f64,
    height: f64,
    walls: &[Rect],
    ids: &[String],
    at: &[(String, Rect)],
    shapes: &std::collections::BTreeMap<String, f64>,
    crop_limit: i64,
    is_reordered: bool,
    cache: Option<&mut ArrangeCache>,
) -> Option<Vec<(String, Box)>> {
    arrange_around_in(
        width,
        height,
        walls,
        ids,
        at,
        shapes,
        crop_limit,
        is_reordered,
        cache,
        &mut LaidCache::default(),
    )
}

/// [`arrange_around`], sharing the lay-out cache `arrange_giving` keeps.
#[allow(clippy::too_many_arguments)]
pub fn arrange_around_in(
    width: f64,
    height: f64,
    walls: &[Rect],
    ids: &[String],
    at: &[(String, Rect)],
    shapes: &std::collections::BTreeMap<String, f64>,
    crop_limit: i64,
    is_reordered: bool,
    mut cache: Option<&mut ArrangeCache>,
    laid: &mut LaidCache,
) -> Option<Vec<(String, Box)>> {
    if ids.is_empty() {
        return Some(Vec::new());
    }

    let area = Rect::page(width, height);
    let ways = ways_to_cut(area, walls);
    let mut cuts: Vec<(bool, Vec<Rect>)> = Vec::new();
    for (is_down, pieces) in &ways {
        if pieces.is_empty() {
            continue;
        }
        if !*is_down && pieces == &ways[0].1 {
            continue;
        }
        cuts.push((*is_down, pieces.clone()));
    }
    if cuts.is_empty() {
        return None;
    }

    let crops: Vec<i64> = FILL_CROPS
        .iter()
        .copied()
        .filter(|crop| *crop <= crop_limit.max(0))
        .collect();

    let laid_out = |at: &[(String, Rect)], laid: &mut LaidCache| -> (Laid, bool) {
        let mut found: Vec<(Laid, bool)> = Vec::new();
        for (is_down, pieces) in &cuts {
            let mut sharing = Sharing {
                pieces: pieces.clone(),
                area,
                shapes,
                crops: &crops,
                laid,
            };
            if is_reordered {
                let (order, counts) = reordered(&mut sharing, ids, shapes);
                found.push((sharing.laid(&order, &counts, None), *is_down));
            } else {
                let rows = read_by_piece(pieces, ids, at, false);
                let columns = read_by_piece(pieces, ids, at, true);
                let climb = sharing.climb(&rows, None, Some(&columns));
                found.push((
                    sharing.laid(&rows, &climb.0, Some(&columns)),
                    *is_down,
                ));
            }
        }
        let mut best = found.remove(0);
        for candidate in found {
            if candidate.0.score > best.0.score {
                best = candidate;
            }
        }
        best
    };

    let (mut best, mut is_down) = laid_out(at, laid);
    let rounds = if is_reordered { 0 } else { ARRANGE_ROUNDS - 1 };
    for _ in 0..rounds {
        let (again, again_is_down) = laid_out(&best.rects, laid);
        if same_rects(&again.rects, &best.rects) {
            break;
        }
        best = again;
        is_down = again_is_down;
    }

    if let Some(cache) = cache.as_deref_mut() {
        let plan = Plan {
            is_down,
            runs: best.runs.clone(),
        };
        if let Some(previous) = cache.plan.clone() {
            if plan != previous {
                let kept = kept(&previous, &ways, area, ids, shapes, &crops);
                if let Some(kept) = kept {
                    if !is_much_better(best.score, kept.score, ids.len()) {
                        best = kept;
                    }
                }
            }
        }
        cache.plan = Some(plan);
    }

    Some(
        best.rects
            .iter()
            .map(|(video_id, rect)| (video_id.clone(), rect.as_box(width, height)))
            .collect(),
    )
}

/// Whether two sets of rects are the same (a dict's equality: by id).
fn same_rects(a: &[(String, Rect)], b: &[(String, Rect)]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().all(|(video_id, rect)| {
        b.iter()
            .find(|(id, _)| id == video_id)
            .is_some_and(|(_, other)| other == rect)
    })
}

/// The room the walls leave in pieces, cut down first and along first
/// (upstream `_ways_to_cut`).
fn ways_to_cut(area: Rect, walls: &[Rect]) -> Vec<(bool, Vec<Rect>)> {
    if walls.is_empty() {
        return vec![(true, vec![area]), (false, vec![area])];
    }
    vec![
        (true, open_pieces(area, walls, true)),
        (false, open_pieces(area, walls, false)),
    ]
}

/// The videos arranged as the plan has them, in the room there is now
/// (upstream `_kept`).
fn kept(
    plan: &Plan,
    ways: &[(bool, Vec<Rect>)],
    area: Rect,
    ids: &[String],
    shapes: &std::collections::BTreeMap<String, f64>,
    crops: &[i64],
) -> Option<Laid> {
    let pieces = &ways
        .iter()
        .find(|(is_down, _)| *is_down == plan.is_down)
        .map(|(_, pieces)| pieces)?;
    let mut planned: Vec<String> = plan.runs.iter().flat_map(|run| run.ids.clone()).collect();
    if pieces.len() != plan.runs.len() {
        return None;
    }
    let mut expected: Vec<String> = ids.to_vec();
    planned.sort();
    expected.sort();
    if planned != expected {
        return None;
    }

    let mut runs: Vec<Laid> = Vec::new();
    for (piece, run) in pieces.iter().zip(plan.runs.iter()) {
        runs.push(lay_out_as(*piece, run, shapes, crops, slack_of(*piece, area)));
    }
    Some(all_laid(&runs))
}

/// The pieces' videos, each laid out in its own, all together (upstream
/// `_all_laid`).
fn all_laid(runs: &[Laid]) -> Laid {
    let mut rects: Vec<(String, Rect)> = Vec::new();
    for run in runs {
        for (video_id, rect) in &run.rects {
            if let Some(entry) = rects.iter_mut().find(|(id, _)| id == video_id) {
                entry.1 = *rect;
            } else {
                rects.push((video_id.clone(), *rect));
            }
        }
    }
    Laid {
        score: compensated_sum(&runs.iter().map(|run| run.score).collect::<Vec<f64>>()),
        rects,
        runs: runs.iter().flat_map(|run| run.runs.clone()).collect(),
    }
}

/// The room in the area the walls leave, cut along their edges, in the order
/// the pieces are read (upstream `open_pieces`).
pub fn open_pieces(area: Rect, walls: &[Rect], is_down: bool) -> Vec<Rect> {
    let pieces: Vec<Rect> = cut(area, walls, is_down)
        .into_iter()
        .filter(|piece| piece.width().min(piece.height()) >= MIN_CELL)
        .collect();
    let keyed: Vec<(usize, Rect)> = pieces.iter().copied().enumerate().collect();
    read_in_rows(&keyed, false)
        .into_iter()
        .filter_map(|at| pieces.get(at).copied())
        .collect()
}

/// Cut the room the walls leave, right across, down or along (upstream
/// `_cut`).
fn cut(area: Rect, walls: &[Rect], is_down: bool) -> Vec<Rect> {
    let inside: Vec<Rect> = walls
        .iter()
        .copied()
        .filter(|wall| wall.overlaps_near(area))
        .collect();
    if inside.is_empty() {
        return vec![area];
    }
    if inside.iter().any(|wall| area.is_inside(*wall)) {
        return Vec::new();
    }

    for down in [is_down, !is_down] {
        let lines = lines_across(area, &inside, down);
        if !lines.is_empty() {
            let mut found = Vec::new();
            for part in parts(area, &lines, down) {
                found.extend(cut(part, &inside, !down));
            }
            return found;
        }
    }

    biggest_room(area, &inside).into_iter().collect()
}

/// Where the area can be cut right across without cutting a wall (upstream
/// `_lines_across`).
fn lines_across(area: Rect, walls: &[Rect], is_down: bool) -> Vec<f64> {
    let (start, end) = area.span(is_down);
    let spans: Vec<(f64, f64)> = walls.iter().map(|wall| wall.span(is_down)).collect();
    let mut edges: Vec<f64> = Vec::new();
    for (low, high) in &spans {
        for edge in [*low, *high] {
            if !edges.contains(&edge) {
                edges.push(edge);
            }
        }
    }
    edges.sort_by(f64::total_cmp);

    let mut lines: Vec<f64> = Vec::new();
    for edge in edges {
        if start + NEAR < edge
            && edge < end - NEAR
            && !spans
                .iter()
                .any(|(low, high)| low + NEAR < edge && edge < high - NEAR)
            && lines
                .last()
                .is_none_or(|last| edge - last >= NEAR)
        {
            lines.push(edge);
        }
    }
    lines
}

/// The area cut at these lines (upstream `_parts`).
fn parts(area: Rect, lines: &[f64], is_down: bool) -> Vec<Rect> {
    if is_down {
        let mut edges = vec![area.left];
        edges.extend_from_slice(lines);
        edges.push(area.right);
        edges
            .windows(2)
            .map(|pair| Rect::new(pair[0], area.top, pair[1], area.bottom))
            .collect()
    } else {
        let mut edges = vec![area.top];
        edges.extend_from_slice(lines);
        edges.push(area.bottom);
        edges
            .windows(2)
            .map(|pair| Rect::new(area.left, pair[0], area.right, pair[1]))
            .collect()
    }
}

/// The biggest rect in the area no wall is on, made of their edges
/// (upstream `_biggest_room`).
fn biggest_room(area: Rect, walls: &[Rect]) -> Option<Rect> {
    let mut lefts = vec![area.left];
    for wall in walls {
        if area.left < wall.right && wall.right < area.right && !lefts.contains(&wall.right) {
            lefts.push(wall.right);
        }
    }
    let mut tops = vec![area.top];
    for wall in walls {
        if area.top < wall.bottom && wall.bottom < area.bottom && !tops.contains(&wall.bottom) {
            tops.push(wall.bottom);
        }
    }
    let mut rights = vec![area.right];
    for wall in walls {
        if area.left < wall.left && wall.left < area.right && !rights.contains(&wall.left) {
            rights.push(wall.left);
        }
    }
    let mut bottoms = vec![area.bottom];
    for wall in walls {
        if area.top < wall.top && wall.top < area.bottom && !bottoms.contains(&wall.top) {
            bottoms.push(wall.top);
        }
    }

    let mut best: Option<Rect> = None;
    let mut best_area = f64::NEG_INFINITY;
    for left in &lefts {
        for top in &tops {
            for right in &rights {
                for bottom in &bottoms {
                    let rect = Rect::new(*left, *top, *right, *bottom);
                    if rect.width().min(rect.height()) < MIN_CELL {
                        continue;
                    }
                    if walls.iter().any(|wall| rect.overlaps_near(*wall)) {
                        continue;
                    }
                    let found = rect.width() * rect.height();
                    if best.is_none() || found > best_area {
                        best = Some(rect);
                        best_area = found;
                    }
                }
            }
        }
    }
    best
}

/// The videos as their tiles are read, piece by piece (upstream
/// `_read_by_piece`).
fn read_by_piece(
    pieces: &[Rect],
    ids: &[String],
    at: &[(String, Rect)],
    is_columns: bool,
) -> Vec<String> {
    let mut by_piece: Vec<Vec<(String, Rect)>> = vec![Vec::new(); pieces.len()];
    for video_id in ids {
        let Some(rect) = at
            .iter()
            .find(|(id, _)| id == video_id)
            .map(|(_, rect)| *rect)
        else {
            continue;
        };
        let at_piece = nearest(pieces, rect);
        by_piece[at_piece].push((video_id.clone(), rect));
    }

    let mut found: Vec<String> = Vec::new();
    for rects in &by_piece {
        found.extend(read_in_rows(rects, is_columns));
    }
    found.extend(ids.iter().filter(|id| !at.iter().any(|(at_id, _)| at_id == *id)).cloned());
    found
}

/// The piece the middle of the rect is in, or the nearest to it (upstream
/// `_nearest`).
fn nearest(pieces: &[Rect], rect: Rect) -> usize {
    let (x, y) = (rect.center_x(), rect.center_y());
    let mut best = 0;
    let mut best_away = f64::INFINITY;
    for (at, piece) in pieces.iter().enumerate() {
        let dx = (piece.left - x).max(0.0).max(x - piece.right);
        let dy = (piece.top - y).max(0.0).max(y - piece.bottom);
        let away = dx * dx + dy * dy;
        if away < best_away {
            best = at;
            best_away = away;
        }
    }
    best
}

/// The order that shows the videos best, and how many go in each piece
/// (upstream `_reordered`).
fn reordered(
    sharing: &mut Sharing<'_>,
    ids: &[String],
    shapes: &std::collections::BTreeMap<String, f64>,
) -> (Vec<String>, Vec<usize>) {
    let shape_of = |video_id: &str| {
        shapes
            .get(video_id)
            .copied()
            .filter(|shape| *shape != 0.0)
            .unwrap_or(super::free_tiles::DEFAULT_SHAPE)
    };

    let mut orders = reorder_candidates(ids, &shape_of);
    if orders.len() > 1 {
        let mut reversed = orders[1].clone();
        reversed.reverse();
        orders.push(reversed);
    }

    let mut best_order = orders[0].clone();
    let mut best_counts = Vec::new();
    let mut best = f64::NEG_INFINITY;
    for order in &orders {
        let (counts, score) = sharing.climb(order, None, None);
        if score > best {
            best_order = order.clone();
            best_counts = counts;
            best = score;
        }
    }

    if sharing.pieces.len() > 1 {
        let mut tries = 0;
        let mut is_better = true;
        while is_better && tries < REORDER_TRIES {
            is_better = false;
            for i in 0..best_order.len() {
                if tries == REORDER_TRIES {
                    break;
                }
                for j in i + 1..best_order.len() {
                    if tries == REORDER_TRIES {
                        break;
                    }
                    if shape_of(&best_order[i]) == shape_of(&best_order[j]) {
                        continue;
                    }
                    let mut tried = best_order.clone();
                    tried.swap(i, j);
                    tries += 1;
                    let score = sharing.score(&tried, &best_counts, None);
                    if score > best + HAIR {
                        best_order = tried;
                        best = score;
                        is_better = true;
                    }
                }
            }
        }
    }

    let counts = sharing.climb(&best_order, Some(&best_counts), None).0;
    (best_order, counts)
}

/// Videos shared out among the pieces, in order, so many to each (upstream
/// `_Sharing`).
struct Sharing<'a> {
    pieces: Vec<Rect>,
    area: Rect,
    shapes: &'a std::collections::BTreeMap<String, f64>,
    crops: &'a [i64],
    laid: &'a mut LaidCache,
}

impl Sharing<'_> {
    /// Each piece's videos laid out in it.
    fn runs(&mut self, ids: &[String], counts: &[usize], column_ids: Option<&[String]>) -> Vec<Laid> {
        let mut starts = vec![0];
        let mut total = 0;
        for count in counts {
            total += count;
            starts.push(total);
        }
        let mut found = Vec::new();
        for piece in 0..self.pieces.len() {
            let start = starts[piece].min(ids.len());
            let end = starts[piece + 1].min(ids.len());
            let run: Vec<String> = ids[start..end].to_vec();
            found.push(self.run(piece, &run, column_ids));
        }
        found
    }

    /// How well these videos in each piece show them.
    fn score(&mut self, ids: &[String], counts: &[usize], column_ids: Option<&[String]>) -> f64 {
        compensated_sum(
            &self
                .runs(ids, counts, column_ids)
                .iter()
                .map(|laid| laid.score)
                .collect::<Vec<f64>>(),
        )
    }

    /// How many videos each piece is to have, and how well that shows them.
    fn climb(
        &mut self,
        ids: &[String],
        counts: Option<&[usize]>,
        column_ids: Option<&[String]>,
    ) -> (Vec<usize>, f64) {
        let mut counts = match counts {
            Some(counts) => counts.to_vec(),
            None => shares(&self.pieces, ids.len()),
        };
        let mut best = self.score(ids, &counts, column_ids);
        let mut is_better = true;
        while is_better {
            is_better = false;
            for piece in 0..self.pieces.len().saturating_sub(1) {
                for way in [1i64, -1] {
                    let giving = if way == 1 { piece } else { piece + 1 };
                    if counts[giving] == 0 {
                        continue;
                    }
                    let mut tried = counts.clone();
                    tried[piece] = (tried[piece] as i64 - way) as usize;
                    tried[piece + 1] = (tried[piece + 1] as i64 + way) as usize;
                    let score = self.score(ids, &tried, column_ids);
                    if score > best + HAIR {
                        counts = tried;
                        best = score;
                        is_better = true;
                    }
                }
            }
        }
        (counts, best)
    }

    /// The videos laid out in each piece.
    fn laid(&mut self, ids: &[String], counts: &[usize], column_ids: Option<&[String]>) -> Laid {
        let runs = self.runs(ids, counts, column_ids);
        all_laid(&runs)
    }

    fn run(&mut self, piece: usize, run: &[String], column_ids: Option<&[String]>) -> Laid {
        let columns: Vec<String> = match column_ids {
            None => run.to_vec(),
            Some(column_ids) => column_ids
                .iter()
                .filter(|id| run.contains(id))
                .cloned()
                .collect(),
        };
        if let Some(laid) = self.laid.get(self.pieces[piece], run, &columns) {
            return laid.clone();
        }
        let laid = lay_out(
            self.pieces[piece],
            run,
            &columns,
            self.shapes,
            self.crops,
            slack_of(self.pieces[piece], self.area),
        );
        self.laid.insert(self.pieces[piece], run, &columns, laid)
    }
}

/// So many videos for each piece as its share of the room (upstream
/// `_shares`).
fn shares(pieces: &[Rect], count: usize) -> Vec<usize> {
    let areas: Vec<f64> = pieces
        .iter()
        .map(|piece| piece.width() * piece.height())
        .collect();
    let total: f64 = areas.iter().sum();
    let exact: Vec<f64> = areas
        .iter()
        .map(|area| count as f64 * area / total)
        .collect();
    let mut counts: Vec<usize> = exact.iter().map(|share| share.floor() as usize).collect();
    let mut by_rest: Vec<usize> = (0..pieces.len()).collect();
    by_rest.sort_by(|&a, &b| {
        (counts[a] as f64 - exact[a]).total_cmp(&(counts[b] as f64 - exact[b]))
    });
    let extra = count.saturating_sub(counts.iter().sum());
    for at in by_rest.into_iter().take(extra) {
        counts[at] += 1;
    }
    counts
}

/// The videos laid out in the piece as Fit Shapes lays them out (upstream
/// `_lay_out`).
fn lay_out(
    piece: Rect,
    ids: &[String],
    column_ids: &[String],
    shapes: &std::collections::BTreeMap<String, f64>,
    crops: &[i64],
    slack: (f64, f64),
) -> Laid {
    if ids.is_empty() {
        return Laid {
            score: 0.0,
            rects: Vec::new(),
            runs: vec![Run {
                ids: Vec::new(),
                lines: Vec::new(),
                is_columns: false,
            }],
        };
    }

    let shown: std::collections::BTreeMap<String, f64> = ids
        .iter()
        .map(|video_id| {
            (
                video_id.clone(),
                shapes
                    .get(video_id)
                    .copied()
                    .unwrap_or(super::free_tiles::DEFAULT_SHAPE),
            )
        })
        .collect();

    let mut run = Run {
        ids: Vec::new(),
        lines: Vec::new(),
        is_columns: false,
    };
    let mut boxes: Vec<Box> = Vec::new();
    for crop in crops {
        let fitted = fit_lines(
            ids,
            column_ids,
            (piece.width(), piece.height()),
            &shown,
            *crop,
            false,
        );
        run = Run {
            ids: fitted.ids.clone(),
            lines: fitted.lines.clone(),
            is_columns: fitted.is_columns,
        };
        boxes = fitted.boxes().into_iter().map(|(_, b)| b).collect();
        if is_filled(&boxes) {
            break;
        }
    }

    laid_in(piece, &run, &boxes, &shown, slack)
}

/// The videos laid out in the piece in the lines they had (upstream
/// `_lay_out_as`).
fn lay_out_as(
    piece: Rect,
    run: &Run,
    shapes: &std::collections::BTreeMap<String, f64>,
    crops: &[i64],
    slack: (f64, f64),
) -> Laid {
    if run.ids.is_empty() {
        return Laid {
            score: 0.0,
            rects: Vec::new(),
            runs: vec![Run {
                ids: Vec::new(),
                lines: Vec::new(),
                is_columns: false,
            }],
        };
    }

    let shown: std::collections::BTreeMap<String, f64> = run
        .ids
        .iter()
        .map(|video_id| {
            (
                video_id.clone(),
                shapes
                    .get(video_id)
                    .copied()
                    .unwrap_or(super::free_tiles::DEFAULT_SHAPE),
            )
        })
        .collect();
    let mut boxes: Vec<Box> = Vec::new();
    for crop in crops {
        let shapes_in_order: Vec<f64> = run.ids.iter().map(|id| shown[id]).collect();
        boxes = justified_boxes(
            &shapes_in_order,
            &run.lines,
            run.is_columns,
            piece.width(),
            piece.height(),
            *crop as f64 / 100.0,
        );
        if is_filled(&boxes) {
            break;
        }
    }

    laid_in(piece, run, &boxes, &shown, slack)
}

/// Where the room a piece's videos leave goes (upstream `_slack_of`).
fn slack_of(piece: Rect, area: Rect) -> (f64, f64) {
    let share = |low: f64, high: f64, start: f64, end: f64| -> f64 {
        let on_start = low <= start + NEAR;
        let on_end = high >= end - NEAR;
        if on_start && !on_end {
            return 1.0;
        }
        if on_end && !on_start {
            return 0.0;
        }
        0.5
    };
    (
        share(piece.left, piece.right, area.left, area.right),
        share(piece.top, piece.bottom, area.top, area.bottom),
    )
}

/// The boxes, laid out evenly in the room, moved together so that of the room
/// they leave this share is before them (upstream `_slid`).
fn slid(boxes: &[Box], slack: (f64, f64)) -> Vec<Box> {
    if slack == CENTRED || boxes.is_empty() {
        return boxes.to_vec();
    }
    let left = boxes.iter().fold(f64::INFINITY, |low, b| low.min(b.left));
    let top = boxes.iter().fold(f64::INFINITY, |low, b| low.min(b.top));
    let across = (1.0 - (boxes.iter().fold(f64::NEG_INFINITY, |high, b| high.max(b.right)) - left))
        * slack.0
        - left;
    let down = (1.0 - (boxes.iter().fold(f64::NEG_INFINITY, |high, b| high.max(b.bottom)) - top))
        * slack.1
        - top;
    boxes
        .iter()
        .map(|b| {
            Box::new(
                b.left + across,
                b.top + down,
                b.right + across,
                b.bottom + down,
            )
        })
        .collect()
}

/// How much of the piece the boxes cover (upstream `_covered`).
fn covered(boxes: &[Box]) -> f64 {
    boxes
        .iter()
        .map(|b| (b.right - b.left) * (b.bottom - b.top))
        .sum()
}

/// Whether the boxes fill the piece (upstream `_is_filled`).
fn is_filled(boxes: &[Box]) -> bool {
    covered(boxes) >= FILLED
}

/// The piece's videos at their boxes, scored (upstream `_laid_in`).
fn laid_in(
    piece: Rect,
    run: &Run,
    boxes: &[Box],
    shown: &std::collections::BTreeMap<String, f64>,
    slack: (f64, f64),
) -> Laid {
    let slid_boxes = slid(boxes, slack);
    let mut rects: Vec<(String, Rect)> = Vec::new();
    for (video_id, b) in run.ids.iter().zip(slid_boxes.iter()) {
        rects.push((video_id.clone(), Rect::of_box(*b, piece)));
    }
    let scores: Vec<f64> = rects
        .iter()
        .map(|(video_id, rect)| tile_score(*rect, shown.get(video_id).copied().unwrap_or(1.0)))
        .collect();
    let score = compensated_sum(&scores);
    Laid {
        score,
        rects,
        runs: vec![run.clone()],
    }
}

/// A sum of scores, compensated as Python's `sum` is: every float `sum` in
/// `arrange.py` goes through CPython's `sum`, which adds Neumaier's
/// compensation, so the total of the same tiles is the same whichever order
/// they are in. A plain fold would drift by a few ulps and break upstream's
/// "the first of equal scores" tie-break.
fn compensated_sum(values: &[f64]) -> f64 {
    let mut sum = 0.0;
    let mut compensation = 0.0;
    for value in values {
        let next = sum + value;
        if sum.abs() >= value.abs() {
            compensation += (sum - next) + value;
        } else {
            compensation += (value - next) + sum;
        }
        sum = next;
    }
    sum + compensation
}

/// How well a tile shows its picture, as Fit Shapes counts it (upstream
/// `_tile_score`).
fn tile_score(rect: Rect, shape: f64) -> f64 {
    if rect.width() <= HAIR || rect.height() <= HAIR {
        return f64::NEG_INFINITY;
    }
    let stretch = (rect.width() / rect.height() / shape).ln().abs();
    (rect.width() * rect.height()).ln() - (1.0 - STRETCH_WORTH) * stretch
}

/// As `arrange_around`, around walls (the locked tiles, by video), each made
/// a little bigger or smaller where that leaves less of the area empty
/// (upstream `arrange_giving`).
#[allow(clippy::too_many_arguments)]
pub fn arrange_giving(
    width: f64,
    height: f64,
    walls: &[(String, Rect)],
    ids: &[String],
    at: &[(String, Rect)],
    shapes: &std::collections::BTreeMap<String, f64>,
    crop_limit: i64,
    is_reordered: bool,
    cache: Option<&mut ArrangeCache>,
    gives: Option<&[(String, f64)]>,
    is_kept: bool,
) -> Option<(Vec<(String, Box)>, Vec<(String, Rect)>, Vec<(String, f64)>)> {
    let mut given: Vec<(String, Rect)> = walls.to_vec();
    let mut scales: Vec<(String, f64)> = Vec::new();
    let mut laid = LaidCache::default();
    let mut arranged: Vec<(
        Vec<(String, Rect)>,
        Option<Vec<(String, Box)>>,
    )> = Vec::new();

    let mut order: Vec<usize> = (0..walls.len()).collect();
    order.sort_by(|&a, &b| {
        (walls[b].1.width() * walls[b].1.height())
            .total_cmp(&(walls[a].1.width() * walls[a].1.height()))
            .then_with(|| a.cmp(&b))
    });

    let is_clear = |given: &[(String, Rect)], video_id: &str, rect: Rect| -> bool {
        !given
            .iter()
            .any(|(id, wall)| id != video_id && rect.overlaps_near(*wall))
    };

    for &index in &order {
        let (video_id, wall) = &walls[index];
        let had = gives
            .and_then(|gives| gives.iter().find(|(id, _)| id == video_id))
            .map(|(_, scale)| *scale)
            .unwrap_or(1.0);

        if is_kept {
            let mut tried: Vec<f64> = vec![had];
            if !tried.contains(&1.0) {
                tried.push(1.0);
            }
            for scale in tried {
                let rect = given_rect(*wall, scale, width, height);
                if is_clear(&given, video_id, rect) {
                    set_rect_mut(&mut given, video_id, rect);
                    set_scale_mut(&mut scales, video_id, scale);
                    break;
                }
            }
            continue;
        }

        let mut tried: Vec<(f64, f64, Rect)> = Vec::new();
        let mut attempts: Vec<f64> = vec![1.0, had];
        for scale in GIVES {
            if !attempts.contains(&scale) {
                attempts.push(scale);
            }
        }
        for scale in attempts {
            let rect = given_rect(*wall, scale, width, height);
            if !is_clear(&given, video_id, rect) {
                continue;
            }
            let mut trial = given.clone();
            set_rect_mut(&mut trial, video_id, rect);
            let boxes = arranged_around(
                width,
                height,
                &trial,
                ids,
                at,
                shapes,
                crop_limit,
                is_reordered,
                &mut laid,
                &mut arranged,
            )?;
            let walled: f64 = trial
                .iter()
                .map(|(_, wall)| wall.width() * wall.height())
                .sum();
            let empty = 1.0 - covered(&boxes.iter().map(|(_, b)| *b).collect::<Vec<Box>>())
                - walled / (width * height);
            tried.push((empty, scale, rect));
            if empty < GIVE_ENOUGH {
                break;
            }
        }
        if tried.is_empty() {
            continue;
        }
        let mut best = tried[0];
        for candidate in &tried[1..] {
            if candidate.0 < best.0 {
                best = *candidate;
            }
        }
        let chosen = tried
            .iter()
            .find(|(empty, scale, _)| {
                (*scale == 1.0 || *scale == had) && *empty <= best.0 + GIVE_KEEP
            })
            .copied()
            .unwrap_or(best);
        set_rect_mut(&mut given, video_id, chosen.2);
        set_scale_mut(&mut scales, video_id, chosen.1);
    }

    let boxes = arranged_around(
        width,
        height,
        &given,
        ids,
        at,
        shapes,
        crop_limit,
        is_reordered,
        &mut laid,
        &mut arranged,
    )?;
    // The plan kept between live arrangements is the caller's: each trial
    // here starts from the walls it is given (ADR 0022).
    let _ = cache;
    Some((boxes, given, scales))
}

/// A trial's arrangement, worked out once and kept (upstream `arranged`).
#[allow(clippy::too_many_arguments)]
fn arranged_around(
    width: f64,
    height: f64,
    trial: &[(String, Rect)],
    ids: &[String],
    at: &[(String, Rect)],
    shapes: &std::collections::BTreeMap<String, f64>,
    crop_limit: i64,
    is_reordered: bool,
    laid: &mut LaidCache,
    arranged: &mut Vec<(Vec<(String, Rect)>, Option<Vec<(String, Box)>>)>,
) -> Option<Vec<(String, Box)>> {
    if let Some((_, boxes)) = arranged.iter().find(|(kept, _)| kept == trial) {
        return boxes.clone();
    }
    let walls: Vec<Rect> = trial.iter().map(|(_, rect)| *rect).collect();
    let boxes = arrange_around_in(
        width,
        height,
        &walls,
        ids,
        at,
        shapes,
        crop_limit,
        is_reordered,
        None,
        laid,
    );
    arranged.push((trial.to_vec(), boxes.clone()));
    boxes
}

fn set_rect_mut(rects: &mut Vec<(String, Rect)>, video_id: &str, rect: Rect) {
    if let Some(entry) = rects.iter_mut().find(|(id, _)| id == video_id) {
        entry.1 = rect;
    } else {
        rects.push((video_id.to_owned(), rect));
    }
}

fn set_scale_mut(scales: &mut Vec<(String, f64)>, video_id: &str, scale: f64) {
    if let Some(entry) = scales.iter_mut().find(|(id, _)| id == video_id) {
        entry.1 = scale;
    } else {
        scales.push((video_id.to_owned(), scale));
    }
}

/// A tile this much bigger or smaller, about its corner nearest the area's
/// (upstream `given_rect`).
pub fn given_rect(rect: Rect, scale: f64, width: f64, height: f64) -> Rect {
    if scale == 1.0 {
        return rect;
    }
    let tile_width = (rect.width() * scale).min(width);
    let tile_height = (rect.height() * scale).min(height);
    let left = if rect.center_x() < width / 2.0 {
        rect.left
    } else {
        rect.right - tile_width
    };
    let top = if rect.center_y() < height / 2.0 {
        rect.top
    } else {
        rect.bottom - tile_height
    };
    let left = left.clamp(0.0, width - tile_width);
    let top = top.clamp(0.0, height - tile_height);
    Rect::new(left, top, left + tile_width, top + tile_height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_pieces_of_nothing_is_the_whole_area() {
        let area = Rect::page(1000.0, 600.0);
        assert_eq!(open_pieces(area, &[], true), vec![area]);
        assert_eq!(open_pieces(area, &[], false), vec![area]);
    }

    #[test]
    fn a_wall_down_the_middle_cuts_the_room_in_two() {
        let area = Rect::page(1000.0, 600.0);
        let walls = [Rect::new(400.0, 0.0, 600.0, 600.0)];
        let pieces = open_pieces(area, &walls, true);
        assert_eq!(pieces.len(), 2);
        // read row by row: the left piece first
        assert_eq!(pieces[0], Rect::new(0.0, 0.0, 400.0, 600.0));
        assert_eq!(pieces[1], Rect::new(600.0, 0.0, 1000.0, 600.0));
    }

    #[test]
    fn a_tile_given_a_little_grows_about_its_nearest_corner() {
        let rect = Rect::new(10.0, 20.0, 410.0, 245.0);
        assert_eq!(given_rect(rect, 1.0, 1280.0, 720.0), rect);
        let bigger = given_rect(rect, 1.5, 1280.0, 720.0);
        assert_eq!(bigger, Rect::new(10.0, 20.0, 610.0, 357.5));
        let smaller = given_rect(Rect::new(0.0, 0.0, 600.0, 400.0), 0.5, 1280.0, 720.0);
        assert_eq!(smaller, Rect::new(0.0, 0.0, 300.0, 200.0));
    }

    #[test]
    fn shares_give_the_rest_to_the_pieces_with_the_most_left() {
        let pieces = [
            Rect::new(0.0, 0.0, 900.0, 720.0),
            Rect::new(900.0, 0.0, 1280.0, 720.0),
        ];
        let counts = shares(&pieces, 3);
        assert_eq!(counts.iter().sum::<usize>(), 3);
        assert!(counts[0] >= counts[1]);
    }

    #[test]
    fn the_filled_test_is_three_nines() {
        let full = [Box::new(0.0, 0.0, 0.5, 1.0), Box::new(0.5, 0.0, 1.0, 1.0)];
        assert!(is_filled(&full));
        let half = [Box::new(0.0, 0.0, 0.5, 0.5)];
        assert!(!is_filled(&half));
    }
}
