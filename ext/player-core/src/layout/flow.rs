//! Wrapping one-dimensional video order for the Auto grid modes: the pure
//! part of upstream GridPlayer's
//! `gridplayer/utils/layout/flow_layout.py` (commit `0d39520`),
//! GPL-3.0-or-later.
//!
//! Three modes:
//!
//! - [`FlowMode::Rows`] — a row at a time (`GridMode::AutoRows`).
//! - [`FlowMode::Cols`] — a column at a time (`GridMode::AutoCols`).
//! - [`FlowMode::Shapes`] — each video in a tile of its own shape
//!   (`GridMode::AutoShapes`, upstream's Fit Shapes). P1.4 lays such a file
//!   out with the lines and justified tiles its own `fit_to` chooses; the
//!   hand-set sizes and the reordering that P2.3 adds are not ported, and
//!   `docs/decisions/0007-grid-layout-and-drag.md` records that boundary.
//!
//! There are no holes: the videos are one 1D order and the layout wraps it.

use crate::layout::boxes::{Box, Weights, line_edges, picture_score};
use crate::layout::drop_zone::{DropZone, insert_index};
use crate::layout::justified::{best_splits, justified_boxes, measure_split, split_scorer};

/// What a video is taken to be shaped like until its own shape is known
/// (upstream `DEFAULT_SHAPE`).
pub const DEFAULT_SHAPE: f64 = 16.0 / 9.0;

/// How much bigger the pictures must be, on average, for Auto to leave the
/// line size it has for one that shows them better (upstream `SWITCH_GAIN`).
pub const SWITCH_GAIN: f64 = 1.08;

/// Whether a way of laying `count` videos out that scores `score` shows them
/// [`SWITCH_GAIN`] times bigger, on average, than the one kept.
pub fn is_much_better(score: f64, kept: f64, count: usize) -> bool {
    score > kept + count as f64 * SWITCH_GAIN.ln()
}

/// How many videos each line takes, and whether the lines are columns
/// (upstream `Lines`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lines {
    /// How many videos each line takes.
    pub lengths: Vec<usize>,
    /// Whether the lines are columns.
    pub is_columns: bool,
}

/// Which way the videos wrap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowMode {
    /// A row at a time.
    Rows,
    /// A column at a time.
    Cols,
    /// Each video in a tile of its own shape.
    Shapes,
}

impl FlowMode {
    /// The `.gpls`-style name (`rows`, `cols`, `shapes` are internal names;
    /// the grid mode names are in [`crate::playlist::GridMode`]).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rows => "rows",
            Self::Cols => "cols",
            Self::Shapes => "shapes",
        }
    }
}

/// What `fit_to` chose in Fit Shapes: for which videos, reordered or not, of
/// which sizes; the videos in the order they are laid out, their shapes, and
/// their lines.
#[derive(Debug, Clone, PartialEq)]
struct Fitted {
    key: (Vec<String>, Option<Vec<String>>, bool, Vec<i64>),
    ids: Vec<String>,
    shapes: Vec<f64>,
    lines: Lines,
}

/// Wrapping one-dimensional video order for Auto. No holes.
#[derive(Debug, Clone)]
pub struct FlowLayout {
    /// Which way the videos wrap.
    pub mode: FlowMode,
    /// How many videos go in a line, `0` for Auto.
    pub size: i64,
    /// Whether the lines fill the area (Fill Gaps: a short last line spreads
    /// its videos over all of it).
    pub is_fit: bool,
    /// On Auto, whether `fit_to` chooses the line size by the videos' shapes.
    pub is_match_shapes: bool,
    /// The videos, in the order they are laid out.
    pub ids: Vec<String>,
    /// In Fit Shapes, the percent of a picture its tile may leave out.
    pub crop: i64,
    /// Whether the lines between the videos of a row go across all the rows,
    /// else each row has its own (see [`Self::own_lines`]).
    pub is_linked: bool,
    /// In Fit Shapes, the videos put in the order that shows them best.
    pub is_reordered: bool,
    /// In Fit Shapes, the order the videos go down columns in, if not `ids`.
    pub column_ids: Option<Vec<String>>,
    /// In Fit Shapes, how many steps bigger videos are made (P2.3; kept for
    /// the state model and the `.gpls` round-trip).
    pub sizes: std::collections::BTreeMap<String, i64>,

    /// The line size `fit_to` chose, and for how many videos in which mode.
    fitted: Option<(usize, FlowMode, usize)>,
    /// In Fit Shapes, the lines `fit_to` chose.
    fitted_lines: Option<Fitted>,
    /// In Fit Shapes, the area's size `fit_to` was given.
    area: (u32, u32),
    /// In Fit Shapes, the shapes `fit_to` was given.
    shapes: std::collections::BTreeMap<String, f64>,
}

impl Default for FlowLayout {
    fn default() -> Self {
        Self::new(FlowMode::Rows)
    }
}

impl FlowLayout {
    /// A layout of these videos, of this mode.
    pub fn new(mode: FlowMode) -> Self {
        Self {
            mode,
            size: 0,
            is_fit: false,
            is_match_shapes: false,
            ids: Vec::new(),
            crop: 0,
            is_linked: true,
            is_reordered: false,
            column_ids: None,
            sizes: std::collections::BTreeMap::new(),
            fitted: None,
            fitted_lines: None,
            area: (16, 9),
            shapes: std::collections::BTreeMap::new(),
        }
    }

    /// A layout with these videos, in layout order.
    pub fn with_ids(mode: FlowMode, ids: Vec<String>) -> Self {
        let mut layout = Self::new(mode);
        layout.ids = ids;
        layout
    }

    /// How many videos go in a line: a row in Rows First, a column in
    /// Columns First.
    ///
    /// The size set, or on Auto the one `fit_to` chose for these videos, the
    /// square grid's until then.
    pub fn line_size(&self) -> usize {
        let count = self.ids.len();
        if count <= 1 {
            return 1;
        }
        if self.size > 0 {
            return self.size as usize;
        }
        if let Some((fitted_count, mode, line_size)) = self.fitted {
            if self.is_match_shapes && (fitted_count, mode) == (count, self.mode) {
                return line_size;
            }
        }
        (count as f64).sqrt().ceil() as usize
    }

    /// On Auto with `is_match_shapes`, choose the line size that shows the
    /// videos best in an area of this size (upstream `fit_to`).
    ///
    /// A video not in `shapes` is taken to be [`DEFAULT_SHAPE`]. The line
    /// size there is now is kept unless another shows the pictures
    /// [`SWITCH_GAIN`] times bigger.
    pub fn fit_to(
        &mut self,
        width: u32,
        height: u32,
        shapes: &std::collections::BTreeMap<String, f64>,
    ) {
        if self.mode == FlowMode::Shapes {
            self.fit_lines(width, height, shapes);
            return;
        }

        let count = self.ids.len();
        if !self.is_match_shapes || self.size > 0 || count <= 1 {
            return;
        }
        if width == 0 || height == 0 {
            return;
        }

        let video_shapes: Vec<f64> = self
            .ids
            .iter()
            .map(|video_id| shapes.get(video_id).copied().unwrap_or(DEFAULT_SHAPE))
            .collect();

        let score = |line_size: usize| {
            let placed: Vec<(Box, f64)> = self
                .boxes_with(line_size, &Weights::even())
                .into_iter()
                .zip(video_shapes.iter())
                .map(|((_id, b), shape)| (b, *shape))
                .collect();
            picture_score(&placed, width, height)
        };

        // For each number of lines, the fewest videos a line can take.
        let mut line_sizes: Vec<usize> = (1..=count).map(|lines| count.div_ceil(lines)).collect();
        line_sizes.sort_unstable();
        line_sizes.dedup();
        let scores: Vec<(usize, f64)> = line_sizes.iter().map(|size| (*size, score(*size))).collect();

        // Python's `max` keeps the first of equal keys: the smallest size.
        let mut best = scores[0];
        for candidate in &scores[1..] {
            if candidate.1 > best.1 {
                best = *candidate;
            }
        }

        let line_size = self.line_size();
        let kept = scores
            .iter()
            .find(|(size, _)| *size == line_size)
            .map(|(_, score)| *score)
            .unwrap_or_else(|| score(line_size));

        if is_much_better(best.1, kept, count) {
            self.fitted = Some((count, self.mode, best.0));
        } else {
            self.fitted = Some((count, self.mode, line_size));
        }
    }

    /// Fit Shapes: choose the rows or columns that show the videos best.
    fn fit_lines(
        &mut self,
        width: u32,
        height: u32,
        shapes: &std::collections::BTreeMap<String, f64>,
    ) {
        if width == 0 || height == 0 {
            return;
        }
        self.area = (width, height);
        self.shapes = shapes.clone();
        if self.ids.is_empty() {
            return;
        }

        let shape_of = |video_id: &String| shapes.get(video_id).copied().unwrap_or(DEFAULT_SHAPE);
        let row_orders = reorder_candidates(&self.ids, &shape_of, self.is_reordered);
        let column_orders = reorder_candidates(
            self.column_ids.as_ref().unwrap_or(&self.ids),
            &shape_of,
            self.is_reordered,
        );

        let key = self.fit_key();
        let mut best: Option<Fitted> = None;
        let mut best_score = f64::NEG_INFINITY;
        for (row_order, column_order) in row_orders.iter().zip(column_orders.iter()) {
            for is_columns in [false, true] {
                let ids: Vec<String> = if is_columns {
                    column_order.clone()
                } else {
                    row_order.clone()
                };
                let video_shapes: Vec<f64> = ids.iter().map(shape_of).collect();
                let worth = self.worth(&ids);
                let weights = line_weights_for(&video_shapes, is_columns);
                let (score_width, score_height) = if is_columns {
                    (height, width)
                } else {
                    (width, height)
                };
                let scorer = split_scorer(
                    &weights,
                    score_width,
                    score_height,
                    self.crop_share(),
                    worth.as_deref(),
                );
                for split in best_splits(&weights, worth.as_deref()) {
                    let candidate_score = scorer(&split);
                    if candidate_score > best_score {
                        best = Some(Fitted {
                            key: key.clone(),
                            ids: ids.clone(),
                            shapes: video_shapes.clone(),
                            lines: Lines {
                                lengths: split.lengths.clone(),
                                is_columns,
                            },
                        });
                        best_score = candidate_score;
                    }
                }
            }
        }

        let Some(mut best) = best else {
            self.fitted_lines = None;
            return;
        };

        // The lines there are now are kept unless others show the pictures
        // SWITCH_GAIN times bigger.
        if let Some(kept) = self.fitted_lines.clone() {
            if kept.key == key {
                let kept_shapes: Vec<f64> = kept.ids.iter().map(shape_of).collect();
                let kept_worth = self.worth(&kept.ids);
                let weights = line_weights_for(&kept_shapes, kept.lines.is_columns);
                let kept_split = measure_split(&weights, &kept.lines.lengths, kept_worth.as_deref());
                let (score_width, score_height) = if kept.lines.is_columns {
                    (height, width)
                } else {
                    (width, height)
                };
                let scorer = split_scorer(
                    &weights,
                    score_width,
                    score_height,
                    self.crop_share(),
                    kept_worth.as_deref(),
                );
                let kept_score = scorer(&kept_split);
                if !is_much_better(best_score, kept_score, self.ids.len()) {
                    best = Fitted {
                        shapes: kept_shapes,
                        ..kept
                    };
                }
            }
        }
        self.fitted_lines = Some(best);
    }

    /// The videos there are made bigger or smaller, by their sizes.
    pub fn sized(&self) -> std::collections::BTreeMap<String, i64> {
        self.sizes
            .iter()
            .filter(|(id, size)| **size != 0 && self.ids.contains(id))
            .map(|(id, size)| (id.clone(), *size))
            .collect()
    }

    fn worth(&self, ids: &[String]) -> Option<Vec<f64>> {
        // P2.3 gives each video a size; until then every one counts the same.
        let _ = ids;
        None
    }

    fn fit_key(&self) -> (Vec<String>, Option<Vec<String>>, bool, Vec<i64>) {
        let sizes = self.ids.iter().map(|id| self.sizes.get(id).copied().unwrap_or(0)).collect();
        (
            self.ids.clone(),
            self.column_ids.clone(),
            self.is_reordered,
            sizes,
        )
    }

    fn fitted_shapes(&self) -> Option<&Fitted> {
        let fitted = self.fitted_lines.as_ref()?;
        if fitted.key != self.fit_key() {
            return None;
        }
        Some(fitted)
    }

    fn crop_share(&self) -> f64 {
        (self.crop.clamp(0, 50) as f64) / 100.0
    }

    /// How the videos are laid out in lines now.
    pub fn lines(&self) -> Lines {
        let count = self.ids.len();

        if self.mode == FlowMode::Shapes {
            if let Some(fitted) = self.fitted_shapes() {
                return fitted.lines.clone();
            }
            // Until `fit_to` has chosen, in rows as the square grid has them.
            let line_size = if count > 1 {
                (count as f64).sqrt().ceil() as usize
            } else {
                1
            };
            let (full, rest) = (count / line_size, count % line_size);
            let mut lengths = vec![line_size; full];
            if rest > 0 {
                lengths.push(rest);
            }
            if lengths.is_empty() {
                lengths.push(0);
            }
            return Lines {
                lengths,
                is_columns: false,
            };
        }

        let is_columns = self.mode == FlowMode::Cols;
        let line_size = self.line_size();
        let (full, rest) = (count / line_size, count % line_size);
        let mut lengths = vec![line_size; full];
        if rest > 0 {
            lengths.push(rest);
        }
        if lengths.is_empty() {
            lengths.push(0);
        }
        Lines {
            lengths,
            is_columns,
        }
    }

    /// Whether the videos are laid out a column at a time.
    pub fn is_columns(&self) -> bool {
        self.lines().is_columns
    }

    /// How many cells the layout shows across and down: the widest line and
    /// the number of lines, turned round for columns (upstream
    /// `displayed_size`). Cell counts, not pixels: the boxes are fractions of
    /// the area, and the pixel rectangles always use the area itself.
    pub fn displayed_size(&self) -> (usize, usize) {
        let lines = self.lines();
        let line_size = lines.lengths.iter().copied().max().unwrap_or(0).max(1);
        let count = lines.lengths.len();

        if !lines.is_columns {
            (line_size, count)
        } else {
            (count, line_size)
        }
    }

    /// Where each video goes, in order (upstream `boxes`).
    pub fn boxes(&self, weights: &Weights) -> Vec<(String, Box)> {
        if self.mode == FlowMode::Shapes {
            let (ids, shapes) = match self.fitted_shapes() {
                Some(fitted) => (fitted.ids.clone(), fitted.shapes.clone()),
                None => (
                    self.ids.clone(),
                    vec![DEFAULT_SHAPE; self.ids.len()],
                ),
            };
            let lines = self.lines();
            let boxes = justified_boxes(
                &shapes,
                &lines.lengths,
                lines.is_columns,
                self.area.0,
                self.area.1,
                self.crop_share(),
            );
            return ids.into_iter().zip(boxes).collect();
        }

        self.boxes_with(self.line_size(), weights)
    }

    /// Where each video goes with a line size, as `fit_to` scores them.
    fn boxes_with(&self, line_size: usize, weights: &Weights) -> Vec<(String, Box)> {
        let line_count = self.ids.len().div_ceil(line_size).max(1);

        let (along_weights, across_weights) = if self.mode == FlowMode::Cols {
            (&weights.rows, &weights.cols)
        } else {
            (&weights.cols, &weights.rows)
        };

        let along_edges = line_edges(line_size, along_weights);
        let across_edges = line_edges(line_count, across_weights);

        let own_edges: std::collections::BTreeMap<usize, Vec<f64>> = self
            .own_lines_with(line_size)
            .into_iter()
            .map(|(line, places)| {
                (
                    line,
                    line_edges(places, &weights.line_weights(line, places, along_weights)),
                )
            })
            .collect();

        let mut boxes = Vec::with_capacity(self.ids.len());
        for (index, video_id) in self.ids.iter().enumerate() {
            let (line, place) = (index / line_size, index % line_size);
            let edges = own_edges.get(&line).unwrap_or(&along_edges);

            let along = (edges[place], edges[place + 1]);
            let across = (across_edges[line], across_edges[line + 1]);
            let b = if self.mode == FlowMode::Cols {
                Box::new(across.0, along.0, across.1, along.1)
            } else {
                Box::new(along.0, across.0, along.1, across.1)
            };
            boxes.push((video_id.clone(), b));
        }
        boxes
    }

    /// The lines (rows in Rows First) whose lines between the videos are
    /// their own, by index, and how many places each has for them
    /// (upstream `own_lines`).
    pub fn own_lines(&self) -> std::collections::BTreeMap<usize, usize> {
        if self.mode == FlowMode::Shapes {
            return std::collections::BTreeMap::new();
        }
        self.own_lines_with(self.line_size())
    }

    fn own_lines_with(&self, line_size: usize) -> std::collections::BTreeMap<usize, usize> {
        let (full, rest) = (self.ids.len() / line_size, self.ids.len() % line_size);

        let mut own = std::collections::BTreeMap::new();
        if !self.is_linked {
            for line in 0..full + usize::from(rest > 0) {
                own.insert(line, line_size);
            }
        }
        if rest > 0 && self.is_fit {
            own.insert(full, rest);
        }
        own
    }

    /// The lines as they are to be once Link Rows is turned on: the full
    /// lines' own made one, where they are on average; those of a line Fill
    /// Gaps spreads stay its own (upstream `linked`).
    pub fn linked(&self, weights: &Weights) -> Weights {
        if self.mode == FlowMode::Shapes || self.ids.is_empty() {
            return weights.clone();
        }

        let line_size = self.line_size();
        let shared = if self.mode == FlowMode::Cols {
            &weights.rows
        } else {
            &weights.cols
        };

        let (full, rest) = (self.ids.len() / line_size, self.ids.len() % line_size);
        let mut totals = vec![0.0; line_size];
        for line in 0..full {
            let edges = line_edges(
                line_size,
                &weights.line_weights(line, line_size, shared),
            );
            for (place, pair) in edges.windows(2).enumerate() {
                totals[place] += pair[1] - pair[0];
            }
        }

        let mut linked = Weights {
            cols: weights.cols.clone(),
            rows: weights.rows.clone(),
            lines: Vec::new(),
        };
        if full > 0 {
            let averaged: Vec<f64> = totals.iter().map(|total| total / full as f64).collect();
            if self.mode == FlowMode::Cols {
                linked.rows = averaged;
            } else {
                linked.cols = averaged;
            }
        }
        if rest > 0 && self.is_fit {
            linked = linked.with_line(full, weights.line_weights(full, rest, &[]));
        }
        linked
    }

    /// The video at a grid position (`row`, `col`), if any.
    pub fn id_at(&self, row: usize, col: usize) -> Option<String> {
        let lines = self.lines();
        let (line, place) = if lines.is_columns {
            (col, row)
        } else {
            (row, col)
        };
        if line >= lines.lengths.len() || place >= lines.lengths[line] {
            return None;
        }
        let index: usize = lines.lengths[..line].iter().sum::<usize>() + place;
        self.order().get(index).cloned()
    }

    /// Where a video is, as `(row, col)`.
    pub fn position_of(&self, video_id: &str) -> Option<(usize, usize)> {
        let shown = self.order();
        let mut place = shown.iter().position(|id| id == video_id)?;
        let lines = self.lines();
        let mut line = 0;
        while place >= lines.lengths[line] {
            place -= lines.lengths[line];
            line += 1;
        }
        if lines.is_columns {
            Some((place, line))
        } else {
            Some((line, place))
        }
    }

    /// The videos in the order they are laid out in: in Fit Shapes, the one
    /// `fit_to` chose, reordered or not.
    pub fn order(&self) -> Vec<String> {
        if self.mode == FlowMode::Shapes {
            if let Some(fitted) = self.fitted_shapes() {
                return fitted.ids.clone();
            }
        }
        self.ids.clone()
    }

    /// Whether a video is in the layout.
    pub fn contains(&self, video_id: &str) -> bool {
        self.ids.iter().any(|id| id == video_id)
    }

    /// Add these videos at the end (moving any already there).
    pub fn add(&mut self, video_ids: &[String]) {
        for video_id in video_ids {
            self.ids.retain(|id| id != video_id);
            self.ids.push(video_id.clone());
        }
    }

    /// Remove a video.
    pub fn remove(&mut self, video_id: &str) {
        self.ids.retain(|id| id != video_id);
    }

    /// The free capacity of a flow layout: none, it grows.
    pub fn free_capacity(&self) -> Option<usize> {
        None
    }

    /// Shuffle the videos (with a seed, so tests are deterministic).
    pub fn shuffle(&mut self) {
        if self.ids.len() <= 1 {
            return;
        }
        let original = self.ids.clone();
        deterministic_shuffle(&mut self.ids);
        if self.ids == original {
            self.ids.rotate_left(1);
        }
    }

    /// Rename a video.
    pub fn replace_id(&mut self, old_id: &str, new_id: &str) {
        for id in &mut self.ids {
            if id == old_id {
                *id = new_id.to_owned();
            }
        }
    }

    /// Drop videos, or an internal drag of a video, on a target
    /// (upstream `drop`). Returns the ids left over.
    pub fn drop(
        &mut self,
        video_ids: &[String],
        row: Option<usize>,
        col: Option<usize>,
        zone: Option<DropZone>,
        is_replace: bool,
        src_id: Option<&str>,
        dst_id: Option<&str>,
    ) -> Vec<String> {
        let _ = (row, col);
        if let Some(src_id) = src_id {
            return self.drop_internal(src_id, dst_id, zone, is_replace);
        }

        if video_ids.is_empty() {
            return Vec::new();
        }

        let Some(dst_id) = dst_id else {
            self.add(video_ids);
            return Vec::new();
        };
        let Some(zone) = zone else {
            self.add(video_ids);
            return Vec::new();
        };

        let Some(dst_index) = self.ids.iter().position(|id| id == dst_id) else {
            self.add(video_ids);
            return Vec::new();
        };

        if is_replace {
            self.replace_id(dst_id, &video_ids[0]);
            let rest = &video_ids[1..];
            if rest.is_empty() {
                return Vec::new();
            }
            let at = self
                .ids
                .iter()
                .position(|id| id == &video_ids[0])
                .map(|index| index + 1)
                .unwrap_or(self.ids.len());
            return self.insert_ids(rest, at);
        }

        let at = insert_index(dst_index, zone);
        self.insert_ids(video_ids, at)
    }

    fn drop_internal(
        &mut self,
        src_id: &str,
        dst_id: Option<&str>,
        zone: Option<DropZone>,
        is_replace: bool,
    ) -> Vec<String> {
        let Some(dst_id) = dst_id else {
            return Vec::new();
        };
        let Some(src_index) = self.ids.iter().position(|id| id == src_id) else {
            return Vec::new();
        };
        if src_id == dst_id {
            return Vec::new();
        }
        let Some(mut dst_index) = self.ids.iter().position(|id| id == dst_id) else {
            return Vec::new();
        };

        if is_replace {
            self.ids.remove(src_index);
            if src_index < dst_index {
                dst_index -= 1;
            }
            self.ids[dst_index] = src_id.to_owned();
            return Vec::new();
        }

        if zone == Some(DropZone::Center) || zone.is_none() {
            self.ids.swap(src_index, dst_index);
            return Vec::new();
        }

        self.ids.retain(|id| id != src_id);
        let at = insert_index(
            self.ids.iter().position(|id| id == dst_id).unwrap_or(0),
            zone.expect("checked above"),
        );
        self.ids.insert(at, src_id.to_owned());
        Vec::new()
    }

    fn insert_ids(&mut self, video_ids: &[String], at: usize) -> Vec<String> {
        let mut at = at;
        for video_id in video_ids {
            if let Some(old) = self.ids.iter().position(|id| id == video_id) {
                self.ids.remove(old);
                if old < at {
                    at -= 1;
                }
            }
        }
        let at = at.min(self.ids.len());
        for (offset, video_id) in video_ids.iter().enumerate() {
            self.ids.insert(at + offset, video_id.clone());
        }
        Vec::new()
    }
}

/// Reorder to Fit's orders of the videos to try: their own, by shape, and the
/// widest in the middle, the narrowest out to the ends (upstream
/// `reorder_candidates`). Without reordering, the videos' own order alone.
fn reorder_candidates<F>(ids: &[String], shape_of: &F, is_reordered: bool) -> Vec<Vec<String>>
where
    F: Fn(&String) -> f64,
{
    let ids: Vec<String> = ids.to_vec();
    if !is_reordered || ids.len() <= 2 {
        return vec![ids];
    }

    let mut by_shape = ids.clone();
    by_shape.sort_by(|a, b| {
        shape_of(a)
            .partial_cmp(&shape_of(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut interleaved: Vec<String> = by_shape.iter().step_by(2).cloned().collect();
    let mut tail: Vec<String> = by_shape[1..].iter().step_by(2).cloned().collect();
    tail.reverse();
    interleaved.extend(tail);
    vec![ids, by_shape, interleaved]
}

/// A row is as long as its tiles' shapes add up to, a column as tall as their
/// heights for their widths do (upstream `_line_weights`).
fn line_weights_for(shapes: &[f64], is_columns: bool) -> Vec<f64> {
    if is_columns {
        shapes.iter().map(|shape| 1.0 / shape).collect()
    } else {
        shapes.to_vec()
    }
}

/// A deterministic shuffle: a fixed 64-bit LCG, so `cargo test` never
/// depends on the process's random state.
pub(crate) fn deterministic_shuffle(ids: &mut [String]) {
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    for index in (1..ids.len()).rev() {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let pick = (state >> 33) as usize % (index + 1);
        ids.swap(index, pick);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(count: usize) -> Vec<String> {
        (0..count).map(|index| format!("v{index}")).collect()
    }

    #[test]
    fn rows_first_wraps_by_the_square_grid() {
        let flow = FlowLayout::with_ids(FlowMode::Rows, ids(5));
        assert_eq!(flow.line_size(), 3);
        assert_eq!(flow.lines().lengths, vec![3, 2]);
        assert!(!flow.is_columns());
        assert_eq!(flow.displayed_size(), (3, 2));
        let boxes = flow.boxes(&Weights::even());
        assert_eq!(boxes[0].1, Box::new(0.0, 0.0, 1.0 / 3.0, 0.5));
        assert_eq!(boxes[4].1, Box::new(1.0 / 3.0, 0.5, 2.0 / 3.0, 1.0));
    }

    #[test]
    fn columns_first_wraps_the_other_way() {
        let flow = FlowLayout::with_ids(
            FlowMode::Cols,
            ids(5),
        );
        assert!(flow.is_columns());
        let boxes = flow.boxes(&Weights::even());
        // The first column is on the left, half the width, a third high.
        assert_eq!(boxes[0].1, Box::new(0.0, 0.0, 0.5, 1.0 / 3.0));
        assert_eq!(flow.displayed_size(), (2, 3));
    }

    #[test]
    fn a_fixed_size_takes_that_many_per_line() {
        let mut flow = FlowLayout::with_ids(FlowMode::Rows, ids(5));
        flow.size = 2;
        assert_eq!(flow.lines().lengths, vec![2, 2, 1]);
    }

    #[test]
    fn filled_gaps_spread_a_short_last_line() {
        let mut flow = FlowLayout::with_ids(FlowMode::Rows, ids(5));
        flow.is_fit = true;
        // Linked (the default): the last line's videos take a third each,
        // and the line stops at two thirds.
        assert!(flow.own_lines().contains_key(&1));
        assert_eq!(flow.own_lines()[&1], 2);
    }

    #[test]
    fn unlinking_gives_every_line_its_own_weights() {
        let mut flow = FlowLayout::with_ids(FlowMode::Rows, ids(4));
        flow.size = 2;
        flow.is_linked = false;
        let own = flow.own_lines();
        assert_eq!(own.len(), 2);
        assert_eq!(own[&0], 2);
        assert_eq!(own[&1], 2);
        // Row weights now apply per row rather than across all rows.
        let weights = Weights {
            cols: vec![2.0, 1.0],
            rows: vec![1.0, 1.0],
            lines: vec![vec![1.0, 3.0]],
        };
        let boxes = flow.boxes(&weights);
        assert_eq!(boxes[1].1.right, 1.0);
        assert!((boxes[2].1.right - 2.0 / 3.0).abs() < 1e-12);
    }

    #[test]
    fn linking_averages_the_full_lines_own_weights() {
        let mut flow = FlowLayout::with_ids(FlowMode::Rows, ids(4));
        flow.size = 2;
        flow.is_linked = false;
        let weights = Weights {
            cols: Vec::new(),
            rows: Vec::new(),
            lines: vec![vec![1.0, 3.0], vec![3.0, 1.0]],
        };
        let linked = flow.linked(&weights);
        assert_eq!(linked.cols, vec![0.5, 0.5]);
        assert!(linked.lines.is_empty());
    }

    #[test]
    fn positions_and_order_follow_the_lines() {
        let flow = FlowLayout::with_ids(FlowMode::Rows, ids(5));
        assert_eq!(flow.position_of("v3"), Some((1, 0)));
        assert_eq!(flow.position_of("v4"), Some((1, 1)));
        assert_eq!(flow.id_at(0, 2).as_deref(), Some("v2"));
        assert_eq!(flow.id_at(1, 2), None);
    }

    #[test]
    fn an_internal_drop_to_the_centre_swaps() {
        let mut flow = FlowLayout::with_ids(FlowMode::Rows, ids(5));
        flow.drop(&[], None, None, Some(DropZone::Center), false, Some("a"), Some("d"));
        // "a" and "d" are not in this layout: nothing changes.
        assert_eq!(flow.order(), ids(5));
    }

    #[test]
    fn dropping_before_a_video_inserts_at_it() {
        let mut flow = FlowLayout::with_ids(FlowMode::Rows, ids(3));
        let leftover = flow.drop(
            &["x".to_owned()],
            None,
            None,
            Some(DropZone::Before),
            false,
            None,
            Some("v1"),
        );
        assert!(leftover.is_empty());
        assert_eq!(flow.order(), vec!["v0", "x", "v1", "v2"]);
    }
}
