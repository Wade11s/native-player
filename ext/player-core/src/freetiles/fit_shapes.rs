//! Fit Shapes inside a piece of the page: the lines that show the videos
//! best, and the boxes they take.
//!
//! This is upstream GridPlayer's `FlowLayout` in `FlowMode.SHAPES`
//! (`gridplayer/utils/layout/flow_layout.py`, commit `0d39520`),
//! GPL-3.0-or-later, as `arrange.py` uses it: built for a piece of the page
//! with the videos' ids and a crop limit, then `fit_to` and its lines,
//! order and boxes read off. The floats are the piece's pixels, never
//! rounded to integers, so a piece cut at a locked tile's edge lays out
//! exactly as upstream's does.
//!
//! P1.4's [`crate::layout::flow::FlowLayout`] is the same algorithm for the
//! whole window with integer cells; Arrange needs the float version, and the
//! split search is the one P1.4 ported ([`best_splits`],
//! [`measure_split`], [`split_scorer`]).
//!
//! **Sizes.** P1.4's `FlowLayout` has no [`worth`](ShapesFitter::worth): its
//! `flow.rs` `worth()` returns `None`, so setting `FlowLayout::sizes` there
//! changes neither the chosen lines nor the boxes. Fit Shapes' `sizes` (a
//! video's tile made a step bigger or smaller, upstream `FlowLayout.sizes`)
//! therefore live here, in [`ShapesFitter`]: it computes the real worth
//! (`SIZE_WORTH` per step) and hands it to P1.4's own split search, which
//! takes it as a parameter, so `crate::layout` stays untouched. Upstream's
//! `size_step` / `_find_size_step` / `sized` / `sizes` search is ported with
//! it, and `tests/freetiles_size_step.rs` replays the golden oracle generated
//! from real upstream `FlowLayout` against this code.

use std::collections::BTreeMap;

use crate::layout::boxes::Box;
use crate::layout::flow::DEFAULT_SHAPE;
use crate::layout::justified::{
    Split, STRETCH_WORTH, best_splits, justified_boxes as justified_boxes_px, measure_split,
    split_scorer as split_scorer_px,
};

/// In Fit Shapes, how many times more a video's picture counts for each step
/// it is made bigger (upstream `SIZE_WORTH`).
pub const SIZE_WORTH: f64 = 1.5;

/// How many steps bigger or smaller a video may be made, each way (upstream
/// `MAX_SIZE_STEPS`).
pub const MAX_SIZE_STEPS: i64 = 8;

/// How much bigger, or smaller, a step must make a video's tile, at least
/// (upstream `SIZE_STEP_GAIN`).
pub const SIZE_STEP_GAIN: f64 = 1.02;

/// How much better another way of laying the videos out must show them, on
/// average, before Fit Shapes leaves the lines it has (upstream
/// `SWITCH_GAIN`).
pub const SWITCH_GAIN: f64 = 1.08;

/// Whether a way of laying `count` videos out that scores this shows them
/// `SWITCH_GAIN` times bigger, on average, than the one kept (upstream
/// `is_much_better`).
pub fn is_much_better(score: f64, kept: f64, count: usize) -> bool {
    score > kept + count as f64 * SWITCH_GAIN.ln()
}

/// The videos made bigger or smaller, by their sizes: the nonzero steps of
/// videos the layout holds (upstream `FlowLayout.sized`).
pub fn sized(sizes: &BTreeMap<String, i64>, ids: &[String]) -> BTreeMap<String, i64> {
    sizes
        .iter()
        .filter(|(video_id, size)| **size != 0 && ids.iter().any(|id| id == *video_id))
        .map(|(video_id, size)| (video_id.clone(), *size))
        .collect()
}

/// A row is as long as its tiles' shapes add up to, a column as tall as
/// their heights for their widths do (upstream `_line_weights`).
pub fn line_weights(shapes: &[f64], is_columns: bool) -> Vec<f64> {
    if is_columns {
        shapes.iter().map(|shape| 1.0 / shape).collect()
    } else {
        shapes.to_vec()
    }
}

/// How well a split of these videos shows them, in an area of this size
/// (upstream `split_scorer`, with the area's size as floats).
pub fn split_scorer(
    weights: &[f64],
    width: f64,
    height: f64,
    crop: f64,
    worth: Option<&[f64]>,
) -> impl Fn(&Split) -> f64 {
    let default_worth = vec![1.0; weights.len()];
    let worth = worth.unwrap_or(&default_worth).to_vec();
    let count: f64 = worth.iter().sum();
    let log_weights: f64 = worth
        .iter()
        .zip(weights.iter())
        .map(|(item, weight)| item * weight.ln())
        .sum();
    let log_width = width.ln();
    let log_height = height.ln();
    let most_stretch = -(1.0 - crop).ln();

    move |split: &Split| {
        let log_lines_height = split.height.ln();
        let shown_width = log_width.min(log_height - log_lines_height);
        let shown = log_weights + 2.0 * split.log_heights + 2.0 * count * shown_width;
        let log_leftover = (log_height - log_lines_height - log_width).abs();
        shown + STRETCH_WORTH * count * log_leftover.min(most_stretch)
    }
}

/// Reorder to Fit's orders of the videos to try: their own, by shape, and
/// the widest in the middle, the narrowest out to the ends (upstream
/// `reorder_candidates`).
pub fn reorder_candidates(ids: &[String], shape_of: &dyn Fn(&str) -> f64) -> Vec<Vec<String>> {
    if ids.len() <= 2 {
        return vec![ids.to_vec()];
    }

    let mut by_shape = ids.to_vec();
    by_shape.sort_by(|a, b| shape_of(a).total_cmp(&shape_of(b)));
    let mut widest_in_middle: Vec<String> = by_shape.iter().step_by(2).cloned().collect();
    let mut narrowest_out: Vec<String> = by_shape
        .iter()
        .skip(1)
        .step_by(2)
        .cloned()
        .collect();
    narrowest_out.reverse();
    widest_in_middle.extend(narrowest_out);
    vec![ids.to_vec(), by_shape, widest_in_middle]
}

/// Tiles of these shapes (`width / height`), in lines that end flush
/// (upstream `justified_boxes`, with the area's size as floats).
pub fn justified_boxes(
    shapes: &[f64],
    lines: &[usize],
    is_columns: bool,
    width: f64,
    height: f64,
    crop: f64,
) -> Vec<Box> {
    if is_columns {
        let boxes = justified_rows(
            &shapes.iter().map(|shape| 1.0 / shape).collect::<Vec<_>>(),
            lines,
            height,
            width,
            crop,
        );
        return boxes
            .into_iter()
            .map(|b| Box::new(b.top, b.left, b.bottom, b.right))
            .collect();
    }
    justified_rows(shapes, lines, width, height, crop)
}

fn justified_rows(
    shapes: &[f64],
    lines: &[usize],
    width: f64,
    height: f64,
    crop: f64,
) -> Vec<Box> {
    let lines_height = measure_split(shapes, lines, None).height;
    let lines_width = width.min(height / lines_height);

    // one of the two is not stretched: the lines fill the area that way
    let most_stretch = 1.0 / (1.0 - crop);
    let shown_width = width.min(lines_width * most_stretch);
    let shown_height = height.min(lines_width * lines_height * most_stretch);
    let stretch_width = shown_width / lines_width;
    let stretch_height = shown_height / (lines_width * lines_height);

    let left = (width - shown_width) / 2.0;
    let mut top = (height - shown_height) / 2.0;

    let mut boxes = Vec::new();
    let mut start = 0;
    for length in lines {
        if *length == 0 {
            continue;
        }
        let row = &shapes[start..start + length];
        start += length;

        let unit = lines_width / row.iter().sum::<f64>();
        let row_height = unit * stretch_height;
        let mut x = left;
        for (place, shape) in row.iter().enumerate() {
            let right = if place + 1 == *length {
                left + shown_width
            } else {
                x + unit * shape * stretch_width
            };
            boxes.push(Box::new(
                x / width,
                top / height,
                right / width,
                (top + row_height) / height,
            ));
            x = right;
        }
        top += row_height;
    }
    boxes
}

/// The lines `fit_to` chose for these videos, and the area it chose them for.
#[derive(Debug, Clone, PartialEq)]
pub struct FittedLines {
    /// The videos, in the order they are laid out.
    pub ids: Vec<String>,
    /// How many videos each line takes.
    pub lines: Vec<usize>,
    /// Whether the lines are columns.
    pub is_columns: bool,
    /// The videos' shapes, in the same order.
    pub shapes: Vec<f64>,
    /// The area's size.
    pub area: (f64, f64),
    /// The percent of a picture its tile may leave out.
    pub crop: i64,
}

/// Fit Shapes: choose the rows or columns that show the videos best, in an
/// area of this size (upstream `FlowLayout.fit_to` in `SHAPES`).
pub fn fit_lines(
    ids: &[String],
    column_ids: &[String],
    area: (f64, f64),
    shapes: &BTreeMap<String, f64>,
    crop: i64,
    is_reordered: bool,
) -> FittedLines {
    let shape_of = |video_id: &str| shapes.get(video_id).copied().unwrap_or(DEFAULT_SHAPE);
    let crop_share = (crop.clamp(0, 50) as f64) / 100.0;

    let row_orders = if is_reordered {
        reorder_candidates(ids, &shape_of)
    } else {
        vec![ids.to_vec()]
    };
    let column_orders = if is_reordered {
        reorder_candidates(column_ids, &shape_of)
    } else {
        vec![column_ids.to_vec()]
    };

    let mut best: Option<FittedLines> = None;
    let mut best_score = f64::NEG_INFINITY;
    let mut splits_cache: Vec<(Vec<f64>, Vec<Split>)> = Vec::new();
    for (row_order, column_order) in row_orders.iter().zip(column_orders.iter()) {
        for is_columns in [false, true] {
            let order = if is_columns { column_order } else { row_order };
            let video_shapes: Vec<f64> = order.iter().map(|id| shape_of(id)).collect();
            let weights = line_weights(&video_shapes, is_columns);
            let (score_width, score_height) = if is_columns {
                (area.1, area.0)
            } else {
                (area.0, area.1)
            };
            let scorer = split_scorer(&weights, score_width, score_height, crop_share, None);
            let splits: Vec<Split> = match splits_cache
                .iter()
                .find(|(kept, _)| kept == &weights)
            {
                Some((_, splits)) => splits.clone(),
                None => {
                    let splits = best_splits(&weights, None);
                    splits_cache.push((weights.clone(), splits.clone()));
                    splits
                }
            };
            for split in splits {
                let candidate_score = scorer(&split);
                if candidate_score > best_score {
                    best_score = candidate_score;
                    best = Some(FittedLines {
                        ids: order.clone(),
                        lines: split.lengths.clone(),
                        is_columns,
                        shapes: video_shapes.clone(),
                        area,
                        crop,
                    });
                }
            }
        }
    }

    best.unwrap_or_else(|| FittedLines {
        ids: ids.to_vec(),
        lines: vec![0],
        is_columns: false,
        shapes: Vec::new(),
        area,
        crop,
    })
}

impl FittedLines {
    /// The crop share, as `justified_boxes` takes it.
    pub fn crop_share(&self) -> f64 {
        (self.crop.clamp(0, 50) as f64) / 100.0
    }

    /// The boxes the videos take, in order.
    pub fn boxes(&self) -> Vec<(String, Box)> {
        let boxes = justified_boxes(
            &self.shapes,
            &self.lines,
            self.is_columns,
            self.area.0,
            self.area.1,
            self.crop_share(),
        );
        self.ids.iter().cloned().zip(boxes).collect()
    }

    /// How wide the whole layout is covered, for Arrange's "filled" test.
    pub fn covered(&self) -> f64 {
        self.boxes()
            .iter()
            .map(|(_, b)| (b.right - b.left) * (b.bottom - b.top))
            .sum()
    }
}

/// What a Fit Shapes fit was for: the videos, whether they are reordered,
/// and their sizes in the videos' own order (upstream `_fit_key`).
#[derive(Debug, Clone, PartialEq)]
pub struct ShapesKey {
    /// The videos, in their own order.
    pub ids: Vec<String>,
    /// Whether Fit Shapes may reorder them.
    pub is_reordered: bool,
    /// Each video's size step, in the same order.
    pub sizes: Vec<i64>,
}

/// What `fit` chose in Fit Shapes: for which videos, reordered or not, of
/// which sizes; the videos in the order they are laid out, their shapes, and
/// their lines (upstream `_Fitted`).
#[derive(Debug, Clone, PartialEq)]
pub struct FittedShapes {
    /// What the fit was for.
    pub key: ShapesKey,
    /// The videos, in the order they are laid out.
    pub ids: Vec<String>,
    /// Their shapes, in the same order.
    pub shapes: Vec<f64>,
    /// How many videos each line takes.
    pub lengths: Vec<usize>,
    /// Whether the lines are columns.
    pub is_columns: bool,
}

/// Fit Shapes in an area: the lines that show the videos best, their boxes,
/// and the size steps that make a tile bigger or smaller.
///
/// This is upstream GridPlayer's `FlowLayout` in `FlowMode.SHAPES`
/// (`gridplayer/utils/layout/flow_layout.py`, commit `0d39520`),
/// GPL-3.0-or-later, with the two things P1.4's `FlowLayout` does not carry:
/// the worth each video's picture counts for by its size, and the size-step
/// search that decides whether a step changes anything at all.
#[derive(Debug, Clone)]
pub struct ShapesFitter {
    /// The videos, in their own order.
    pub ids: Vec<String>,
    /// The area's size, in whole pixels (upstream fits boxes to whole
    /// pixels; the shares it answers with are what a tile is drawn at).
    pub area: (u32, u32),
    /// Each video's shape; a video not here is taken to be
    /// [`DEFAULT_SHAPE`].
    pub shapes: BTreeMap<String, f64>,
    /// How much of a picture its tile may leave out, in percent.
    pub crop: i64,
    /// Whether the videos may be reordered to show them better.
    pub is_reordered: bool,
    /// How many steps bigger each video is made (smaller, less than nought).
    pub sizes: BTreeMap<String, i64>,
    /// The lines the last fit chose, if they were for this layout.
    pub fitted: Option<FittedShapes>,
}

impl ShapesFitter {
    /// A fitter for these videos in an area of this size.
    pub fn new(
        ids: &[String],
        shapes: &BTreeMap<String, f64>,
        width: f64,
        height: f64,
        crop: i64,
        is_reordered: bool,
        sizes: &BTreeMap<String, i64>,
    ) -> Self {
        Self {
            ids: ids.to_vec(),
            area: (width.max(1.0) as u32, height.max(1.0) as u32),
            shapes: shapes.clone(),
            crop,
            is_reordered,
            sizes: sizes.clone(),
            fitted: None,
        }
    }

    /// A video's shape, or [`DEFAULT_SHAPE`] (upstream `shape_of`).
    pub fn shape_of(&self, video_id: &str) -> f64 {
        match self.shapes.get(video_id).copied() {
            Some(shape) if shape != 0.0 && shape.is_finite() => shape,
            _ => DEFAULT_SHAPE,
        }
    }

    /// How much each video's picture counts, by its size; `None` where none
    /// is made bigger or smaller (upstream `_worth`).
    pub fn worth(&self, ids: &[String]) -> Option<Vec<f64>> {
        let steps: Vec<i64> = ids
            .iter()
            .map(|video_id| self.sizes.get(video_id).copied().unwrap_or(0))
            .collect();
        if steps.iter().all(|step| *step == 0) {
            return None;
        }
        Some(
            steps
                .iter()
                .map(|step| SIZE_WORTH.powf(*step as f64))
                .collect(),
        )
    }

    /// The percent of a picture its tile may leave out, as the split search
    /// takes it (upstream `_crop_share`).
    pub fn crop_share(&self) -> f64 {
        (self.crop.clamp(0, 50) as f64) / 100.0
    }

    /// The videos made bigger or smaller, and present (upstream `sized`).
    pub fn sized(&self) -> BTreeMap<String, i64> {
        sized(&self.sizes, &self.ids)
    }

    fn shapes_of(&self, ids: &[String]) -> Vec<f64> {
        ids.iter().map(|id| self.shape_of(id)).collect()
    }

    fn orders_of(&self, ids: &[String]) -> Vec<Vec<String>> {
        if self.is_reordered {
            reorder_candidates(ids, &|video_id| self.shape_of(video_id))
        } else {
            vec![ids.to_vec()]
        }
    }

    fn fit_key(&self) -> ShapesKey {
        ShapesKey {
            ids: self.ids.clone(),
            is_reordered: self.is_reordered,
            sizes: self
                .ids
                .iter()
                .map(|video_id| self.sizes.get(video_id).copied().unwrap_or(0))
                .collect(),
        }
    }

    /// The split scorer for these videos: a column is laid out as a row of
    /// the area turned on its side (upstream `_fit_lines`'s `scorer`).
    fn area_for(&self, is_columns: bool) -> (u32, u32) {
        if is_columns {
            (self.area.1, self.area.0)
        } else {
            (self.area.0, self.area.1)
        }
    }

    /// Choose the rows or columns that show the videos best (upstream
    /// `FlowLayout._fit_lines`). The lines there now are kept unless others
    /// show the pictures `SWITCH_GAIN` times bigger.
    pub fn fit(&mut self) {
        let (width, height) = self.area;
        if width == 0 || height == 0 {
            return;
        }
        if self.ids.is_empty() {
            return;
        }

        let key = self.fit_key();
        let row_orders = self.orders_of(&self.ids);
        let column_orders = self.orders_of(&self.ids);

        let mut best: Option<FittedShapes> = None;
        let mut best_score = f64::NEG_INFINITY;
        for (row_order, column_order) in row_orders.iter().zip(column_orders.iter()) {
            for is_columns in [false, true] {
                let order = if is_columns { column_order } else { row_order };
                let video_shapes = self.shapes_of(order);
                let worth = self.worth(order);
                let weights = line_weights(&video_shapes, is_columns);
                let (width, height) = self.area_for(is_columns);
                let score = split_scorer_px(
                    &weights,
                    width,
                    height,
                    self.crop_share(),
                    worth.as_deref(),
                );
                for split in best_splits(&weights, worth.as_deref()) {
                    let candidate_score = score(&split);
                    // Strictly better only: a tie keeps the earlier way.
                    if candidate_score > best_score {
                        best_score = candidate_score;
                        best = Some(FittedShapes {
                            key: key.clone(),
                            ids: order.clone(),
                            shapes: video_shapes.clone(),
                            lengths: split.lengths.clone(),
                            is_columns,
                        });
                    }
                }
            }
        }

        let mut chosen = best;
        if let Some(kept) = self.fitted.clone() {
            if kept.key == key {
                let kept_shapes = self.shapes_of(&kept.ids);
                let kept_worth = self.worth(&kept.ids);
                let weights = line_weights(&kept_shapes, kept.is_columns);
                let kept_split =
                    measure_split(&weights, &kept.lengths, kept_worth.as_deref());
                let (width, height) = self.area_for(kept.is_columns);
                let score = split_scorer_px(
                    &weights,
                    width,
                    height,
                    self.crop_share(),
                    kept_worth.as_deref(),
                );
                let kept_score = score(&kept_split);
                if !is_much_better(best_score, kept_score, self.ids.len()) {
                    chosen = Some(FittedShapes {
                        shapes: kept_shapes,
                        ..kept
                    });
                }
            }
        }
        self.fitted = chosen;
    }

    /// The lines the fit chose, if they were for this layout (upstream
    /// `_fitted_shapes`).
    pub fn fitted_shapes(&self) -> Option<&FittedShapes> {
        self.fitted
            .as_ref()
            .filter(|fitted| fitted.key == self.fit_key())
    }

    /// How the videos are laid out in lines now (upstream `lines`).
    pub fn lines(&self) -> (Vec<usize>, bool) {
        if let Some(fitted) = self.fitted_shapes() {
            return (fitted.lengths.clone(), fitted.is_columns);
        }
        // Until the fit has chosen, in rows as the square grid has them.
        let count = self.ids.len();
        let line_size = if count > 1 {
            (count as f64).sqrt().ceil() as usize
        } else {
            1
        };
        let (full, rest) = (count / line_size, count % line_size);
        let mut lengths = vec![line_size; full];
        if rest != 0 {
            lengths.push(rest);
        }
        if lengths.is_empty() {
            lengths.push(0);
        }
        (lengths, false)
    }

    /// Where each video goes, in order (upstream `boxes`).
    pub fn boxes(&self) -> Vec<(String, Box)> {
        let (ids, shapes) = match self.fitted_shapes() {
            Some(fitted) => (fitted.ids.clone(), fitted.shapes.clone()),
            None => (
                self.ids.clone(),
                vec![DEFAULT_SHAPE; self.ids.len()],
            ),
        };
        let (lengths, is_columns) = self.lines();
        let boxes = justified_boxes_px(
            &shapes,
            &lengths,
            is_columns,
            self.area.0,
            self.area.1,
            self.crop_share(),
        );
        ids.into_iter().zip(boxes).collect()
    }

    /// How much of the area a video's tile takes (upstream `_tile_area`).
    pub fn tile_area(&self, video_id: &str) -> f64 {
        let Some((_, b)) = self.boxes().into_iter().find(|(id, _)| id == video_id) else {
            return 0.0;
        };
        (b.right - b.left) * (b.bottom - b.top)
    }

    /// The size a video's tile is made a step bigger (`way` 1) or smaller
    /// (`way` -1) by: the nearest that makes it bigger, or smaller, in the
    /// area it was fit to; of those that make it the same, the nearest nought.
    /// `None` where none does (upstream `FlowLayout.size_step` /
    /// `_find_size_step`).
    ///
    /// A query: it never changes this fitter's sizes or lines.
    pub fn size_step(&self, video_id: &str, way: i64) -> Option<i64> {
        if way != 1 && way != -1 {
            return None;
        }
        if !self.ids.iter().any(|id| id == video_id) {
            return None;
        }
        let area = self.tile_area(video_id);
        if area <= 0.0 {
            return None;
        }

        let step = self.sizes.get(video_id).copied().unwrap_or(0);
        // Python's `range(step + way, way * MAX_SIZE_STEPS + way, way)`.
        let stop = way * MAX_SIZE_STEPS + way;
        let mut sizes = Vec::new();
        let mut size = step + way;
        while (way > 0 && size < stop) || (way < 0 && size > stop) {
            sizes.push(size);
            size += way;
        }
        if sizes.is_empty() {
            return None;
        }

        // A fresh fit per candidate, not one cached: every candidate's key
        // differs from the layout's own (`step + way` is never `step`), so
        // upstream's keep-previous rule never applies inside the search.
        let area_at = |candidate: i64| -> f64 {
            let mut fitted = self.clone();
            fitted.fitted = None;
            fitted.sizes.insert(video_id.to_owned(), candidate);
            fitted.fit();
            fitted.tile_area(video_id)
        };

        // The more a video counts, the bigger its tile, so the first size far
        // enough is found by halves.
        let mut areas: Vec<Option<f64>> = vec![None; sizes.len()];
        let (mut low, mut high) = (0usize, sizes.len());
        while low < high {
            let middle = (low + high) / 2;
            let found = area_at(sizes[middle]);
            areas[middle] = Some(found);
            if (found / area).powi(way as i32) < SIZE_STEP_GAIN {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        if low == sizes.len() {
            return None;
        }

        // On towards nought, as far as the tile stays as it is.
        let mut size = sizes[low];
        let found = areas[low]?;
        while size * way < 0 && ((area_at(size + way) / found) - 1.0).abs() < 1e-6 {
            size += way;
        }
        Some(size)
    }

    /// Apply the step upstream `grid.py`'s `_set_shapes_size` applies: the
    /// sizes filtered to the videos present and their nonzero steps, the
    /// video's own taken out, and put back at the new step unless it is zero.
    /// `None` where no step changes anything: nothing is touched then.
    pub fn apply_size_step(&mut self, video_id: &str, way: i64) -> Option<i64> {
        let size = self.size_step(video_id, way)?;
        let mut sizes = self.sized();
        sizes.remove(video_id);
        if size != 0 {
            sizes.insert(video_id.to_owned(), size);
        }
        self.sizes = sizes;
        self.fit();
        Some(size)
    }
}

/// The videos of a piece laid out in it: the ids in the order they go, the
/// lines, whether they are columns, and their boxes.
pub fn laid_out(fitted: &FittedLines) -> (Vec<String>, Vec<usize>, bool, Vec<Box>, Vec<f64>) {
    let boxes: Vec<Box> = fitted.boxes().into_iter().map(|(_, b)| b).collect();
    let shapes = fitted.shapes.clone();
    (
        fitted.ids.clone(),
        fitted.lines.clone(),
        fitted.is_columns,
        boxes,
        shapes,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shapes() -> BTreeMap<String, f64> {
        let mut map = BTreeMap::new();
        map.insert("a".to_owned(), 16.0 / 9.0);
        map.insert("b".to_owned(), 4.0 / 3.0);
        map
    }

    #[test]
    fn a_piece_lays_its_videos_out_in_lines_that_end_flush() {
        let ids = vec!["a".to_owned(), "b".to_owned()];
        let fitted = fit_lines(&ids, &ids, (800.0, 450.0), &shapes(), 0, false);
        let boxes = fitted.boxes();
        assert_eq!(boxes.len(), 2);
        assert!((boxes[0].1.left - 0.0).abs() < 1e-12);
        assert!((boxes[1].1.right - 1.0).abs() < 1e-12);
    }

    #[test]
    fn columns_are_rows_turned_on_their_side() {
        let ids = vec!["a".to_owned(), "b".to_owned()];
        let rows = justified_boxes(&[16.0 / 9.0, 4.0 / 3.0], &[2], false, 800.0, 450.0, 0.0);
        let columns = justified_boxes(&[16.0 / 9.0, 4.0 / 3.0], &[2], true, 450.0, 800.0, 0.0);
        assert_eq!(rows.len(), columns.len());
        assert!(columns.iter().all(|b| b.left.is_finite() && b.bottom.is_finite()));
        let fitted = fit_lines(&ids, &ids, (800.0, 450.0), &shapes(), 0, true);
        assert!(!fitted.boxes().is_empty());
    }

    #[test]
    fn the_orders_are_the_videos_own_then_by_shape() {
        let ids: Vec<String> = ["c", "a", "b"].iter().map(|id| (*id).to_owned()).collect();
        let orders = reorder_candidates(&ids, &|id| match id {
            "a" => 1.0,
            "b" => 2.0,
            _ => 3.0,
        });
        assert_eq!(orders.len(), 3);
        assert_eq!(orders[0], ids);
        assert_eq!(orders[1], vec!["a", "b", "c"]);
    }

    fn fitter(sizes: &[(&str, i64)], ids: &[&str]) -> ShapesFitter {
        let ids: Vec<String> = ids.iter().map(|id| (*id).to_owned()).collect();
        let sizes: BTreeMap<String, i64> = sizes
            .iter()
            .map(|(id, size)| ((*id).to_owned(), *size))
            .collect();
        let shapes: BTreeMap<String, f64> = ids
            .iter()
            .map(|id| (id.clone(), 16.0 / 9.0))
            .collect();
        let mut fitter = ShapesFitter::new(&ids, &shapes, 1280.0, 720.0, 0, false, &sizes);
        fitter.fit();
        fitter
    }

    #[test]
    fn sized_keeps_the_nonzero_steps_of_videos_the_layout_holds() {
        let ids: Vec<String> = ["a", "b"].iter().map(|id| (*id).to_owned()).collect();
        let sizes = BTreeMap::from([
            ("a".to_owned(), 2),
            ("b".to_owned(), 0),
            ("gone".to_owned(), -3),
        ]);
        assert_eq!(sized(&sizes, &ids), BTreeMap::from([("a".to_owned(), 2)]));
    }

    #[test]
    fn worth_is_none_until_a_video_is_made_bigger_or_smaller() {
        let ids: Vec<String> = ["a", "b"].iter().map(|id| (*id).to_owned()).collect();
        let none = fitter(&[], &["a", "b"]);
        assert_eq!(none.worth(&ids), None, "all zero: no worth at all");

        let some = fitter(&[("a", 2), ("b", -1)], &["a", "b"]);
        let worth = some.worth(&ids).expect("a step makes a worth");
        assert!((worth[0] - SIZE_WORTH.powi(2)).abs() < 1e-12);
        assert!((worth[1] - SIZE_WORTH.powi(-1)).abs() < 1e-12);
    }

    #[test]
    fn a_size_step_is_a_query_that_never_moves_the_layout() {
        let fitted = fitter(&[("a", 2)], &["a", "b", "c"]);
        let boxes_before = fitted.boxes();
        let sizes_before = fitted.sizes.clone();

        let smaller = fitted.size_step("a", -1);
        assert!(
            smaller.is_none() || smaller.is_some_and(|size| size < 2),
            "smaller, or nothing: {smaller:?}"
        );
        assert_eq!(fitted.boxes(), boxes_before, "the query changed no box");
        assert_eq!(fitted.sizes, sizes_before, "the query changed no size");
    }

    #[test]
    fn a_step_is_unavailable_where_it_is_off_the_page_or_at_the_cap() {
        let fitted = fitter(&[], &["a", "b"]);
        assert_eq!(fitted.size_step("missing", 1), None, "no such video");
        assert_eq!(fitted.size_step("a", 2), None, "only a step each way");

        let capped = fitter(&[("a", MAX_SIZE_STEPS)], &["a", "b"]);
        assert_eq!(capped.size_step("a", 1), None, "no room above the cap");
        let floored = fitter(&[("a", -MAX_SIZE_STEPS)], &["a", "b"]);
        assert_eq!(floored.size_step("a", -1), None, "no room below it");
    }

    #[test]
    fn applying_a_step_writes_the_sized_map_the_file_keeps() {
        let mut fitted = fitter(&[("gone", 4)], &["a", "b", "c"]);
        let stepped = fitted.apply_size_step("c", 1).expect("one more step");
        assert_eq!(stepped, 1, "the nearest step that makes the tile bigger");
        assert_eq!(fitted.sized().get("gone"), None, "a stale id is dropped");
        assert_eq!(fitted.sized().get("c"), Some(&stepped));
    }
}
