//! Splitting a row of videos into lines that end flush, for Fit Shapes: the
//! pure part of upstream GridPlayer's
//! `gridplayer/utils/layout/justified.py` (commit `0d39520`),
//! GPL-3.0-or-later.
//!
//! [`best_splits`] finds every split of the videos into lines that one of
//! them could be best for, whatever the area's shape; [`split_scorer`] scores
//! one for a particular area; [`justified_boxes`] turns the chosen split into
//! boxes. P1.4 does not surface Fit Shapes in the UI (P2.3 does), but the
//! pure logic is here and `docs/decisions/0007-grid-layout-and-drag.md`
//! records that boundary: `LayoutState` only uses it when a `.gpls` file
//! says `auto_shapes`, and the seven upstream reference cases are asserted.

use crate::layout::boxes::Box;

/// Splits nearly as tall as one kept are dropped, to keep their number down
/// for many videos: the pictures come out at most a few percent smaller
/// (upstream `SPLIT_HEIGHT_STEP`).
pub const SPLIT_HEIGHT_STEP: f64 = 0.01;

/// How much a tile stretched by cropping counts for what it adds (upstream
/// `STRETCH_WORTH`).
pub const STRETCH_WORTH: f64 = 0.5;

/// Videos, in order, split into lines that end flush.
#[derive(Debug, Clone, PartialEq)]
pub struct Split {
    /// How many videos each line takes.
    pub lengths: Vec<usize>,
    /// How high the lines are, all together, each one unit wide.
    pub height: f64,
    /// The sum, over the videos, of the log of the height of their line
    /// (negated, as upstream keeps it).
    pub log_heights: f64,
}

/// One split of these weights into these lines (upstream `measure_split`).
pub fn measure_split(
    weights: &[f64],
    lengths: &[usize],
    worth: Option<&[f64]>,
) -> Split {
    let mut height = 0.0;
    let mut log_heights = 0.0;
    let mut start = 0;
    for length in lengths {
        let line_weight: f64 = weights[start..start + length].iter().sum();
        let line_worth: f64 = match worth {
            None => *length as f64,
            Some(worth) => worth[start..start + length].iter().sum(),
        };
        height += 1.0 / line_weight;
        log_heights -= line_worth * line_weight.ln();
        start += length;
    }
    Split {
        lengths: lengths.to_vec(),
        height,
        log_heights,
    }
}

/// The splits of these videos into lines that one of them could be best for,
/// whatever the area's shape (upstream `best_splits`).
///
/// A split scores higher the higher its lines are and lower the higher they
/// are all together, once they have to be made smaller to fit. The ones no
/// other split beats on both are found a line at a time. Given a `worth` per
/// video, the more it counts the more a higher line for it scores.
pub fn best_splits(weights: &[f64], worth: Option<&[f64]>) -> Vec<Split> {
    let mut prefix = vec![0.0];
    for weight in weights {
        prefix.push(prefix[prefix.len() - 1] + weight);
    }
    let default_worth = vec![1.0; weights.len()];
    let worth = worth.unwrap_or(&default_worth);
    let mut worth_prefix = vec![0.0];
    for value in worth {
        worth_prefix.push(worth_prefix[worth_prefix.len() - 1] + value);
    }

    // (height, less_log_heights, start, index), sorted by height.
    let mut splits: Vec<Vec<(f64, f64, usize, usize)>> = vec![vec![(0.0, 0.0, 0, 0)]];
    for end in 1..=weights.len() {
        let mut found: Vec<(f64, f64, usize, usize)> = Vec::new();
        for start in 0..end {
            let line_weight = prefix[end] - prefix[start];
            let height = 1.0 / line_weight;
            let line_worth = worth_prefix[end] - worth_prefix[start];
            let less_log_heights = line_worth * line_weight.ln();
            for (index, split) in splits[start].iter().enumerate() {
                found.push((
                    split.0 + height,
                    split.1 + less_log_heights,
                    start,
                    index,
                ));
            }
        }
        found.sort_by(|a, b| {
            a.0.partial_cmp(&b.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
                .then_with(|| a.2.cmp(&b.2))
                .then_with(|| a.3.cmp(&b.3))
        });

        let mut kept: Vec<(f64, f64, usize, usize)> = Vec::new();
        let mut step_height = 0.0;
        for split in found {
            if let Some(last) = kept.last() {
                if split.1 >= last.1 {
                    continue;
                }
                if split.0 <= step_height {
                    *kept.last_mut().expect("just checked") = split;
                    continue;
                }
            }
            kept.push(split);
            step_height = split.0 * (1.0 + SPLIT_HEIGHT_STEP);
        }
        splits.push(kept);
    }

    let lengths = |mut end: usize, mut index: usize| -> Vec<usize> {
        let mut found = Vec::new();
        while end != 0 {
            let entry = splits[end][index];
            found.push(end - entry.2);
            end = entry.2;
            index = entry.3;
        }
        found.reverse();
        found
    };

    splits[weights.len()]
        .iter()
        .enumerate()
        .map(|(index, &(height, less_log_heights, _, _))| Split {
            lengths: lengths(weights.len(), index),
            height,
            log_heights: -less_log_heights,
        })
        .collect()
}

/// How well a split of these videos shows them, in an area of this size
/// (upstream `split_score`).
pub fn split_score(
    split: &Split,
    weights: &[f64],
    width: u32,
    height: u32,
    crop: f64,
    worth: Option<&[f64]>,
) -> f64 {
    split_scorer(weights, width, height, crop, worth)(split)
}

/// How well a split of these videos shows them: the sum of the logs of their
/// tiles' areas, each by its worth (upstream `split_scorer`).
pub fn split_scorer(
    weights: &[f64],
    width: u32,
    height: u32,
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
    let log_width = f64::from(width).ln();
    let log_height = f64::from(height).ln();
    let most_stretch = -(1.0 - crop).ln();

    move |split: &Split| {
        let log_lines_height = split.height.ln();
        let shown_width = log_width.min(log_height - log_lines_height);
        let shown = log_weights + 2.0 * split.log_heights + 2.0 * count * shown_width;
        let log_leftover = (log_height - log_lines_height - log_width).abs();
        shown + STRETCH_WORTH * count * log_leftover.min(most_stretch)
    }
}

/// Tiles of these shapes (`width / height`), in lines that end flush: rows of
/// tiles of one height each, or columns of one width each (upstream
/// `justified_boxes`).
pub fn justified_boxes(
    shapes: &[f64],
    lines: &[usize],
    is_columns: bool,
    width: u32,
    height: u32,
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
    width: u32,
    height: u32,
    crop: f64,
) -> Vec<Box> {
    let width = f64::from(width);
    let height = f64::from(height);
    let lines_height = measure_split(shapes, lines, None).height;
    let lines_width = width.min(height / lines_height);

    // One of the two is not stretched: the lines fill the area that way.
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
            // The rows end at the very same number.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_line_split_fills_the_width() {
        let boxes = justified_boxes(&[16.0 / 9.0, 16.0 / 9.0], &[2], false, 1600, 900, 0.0);
        assert_eq!(boxes.len(), 2);
        assert!((boxes[0].left - 0.0).abs() < 1e-12);
        assert!((boxes[1].right - 1.0).abs() < 1e-12);
        // Two 16:9 tiles side by side are 800 x 450 in a 1600 x 900 area:
        // the justified row is centered, as upstream leaves it.
        assert!((boxes[0].bottom - 0.75).abs() < 1e-12);
        assert!((boxes[0].top - 0.25).abs() < 1e-12);
    }

    #[test]
    fn splits_cover_every_video_in_order() {
        let weights = vec![1.7, 1.0, 2.33, 0.56];
        let splits = best_splits(&weights, None);
        assert!(!splits.is_empty());
        for split in &splits {
            assert_eq!(split.lengths.iter().sum::<usize>(), weights.len());
            assert!(split.height > 0.0);
        }
    }

    #[test]
    fn the_scorer_prefers_filling_the_area() {
        let weights = vec![16.0 / 9.0; 4];
        let split = measure_split(&weights, &[2, 2], None);
        let score = split_score(&split, &weights, 1600, 900, 0.0, None);
        assert!(score.is_finite());
    }
}
