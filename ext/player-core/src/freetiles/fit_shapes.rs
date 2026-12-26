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

use std::collections::BTreeMap;

use crate::layout::boxes::Box;
use crate::layout::flow::DEFAULT_SHAPE;
use crate::layout::justified::{best_splits, measure_split, Split, STRETCH_WORTH};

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
}
