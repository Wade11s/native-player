//! Where a cell goes, as shares of the area it is laid out in.
//!
//! Ported from upstream GridPlayer's `gridplayer/utils/layout/boxes.py`
//! (commit `0d39520`), GPL-3.0-or-later, with the same numbers and the same
//! degenerate cases. A [`Box`] holds its edges as fractions of the area's
//! width and height, so two cells that meet share the very same float and
//! meet with no gap and no overlap at any size. [`box_rect`] turns a box into
//! integer pixels with Python's `round` (half to even), so the golden oracle
//! in `tests/fixtures/layout/` matches to the pixel.
//!
//! Nothing here knows about Qt, mpv or NSH: it is pure arithmetic.

/// Where a cell goes: its edges as shares of the area's width and height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Box {
    /// Left edge, `0..=1` across the area.
    pub left: f64,
    /// Top edge, `0..=1` down the area.
    pub top: f64,
    /// Right edge.
    pub right: f64,
    /// Bottom edge.
    pub bottom: f64,
}

impl Box {
    /// A box from its four edges.
    pub const fn new(left: f64, top: f64, right: f64, bottom: f64) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    /// The whole area.
    pub const fn full() -> Self {
        Self::new(0.0, 0.0, 1.0, 1.0)
    }

    /// The box in an area of this size, as `(x, y, width, height)` pixels.
    pub fn rect(self, width: u32, height: u32) -> Rect {
        let (x, y, w, h) = box_rect(self, width, height);
        Rect { x, y, w, h }
    }
}

/// A pixel rectangle inside the layout's container.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rect {
    /// Left edge in pixels.
    pub x: i64,
    /// Top edge in pixels.
    pub y: i64,
    /// Width in pixels.
    pub w: i64,
    /// Height in pixels.
    pub h: i64,
}

/// How many row lists [`Weights::with_line`] will grow to before it leaves the
/// weights alone.
///
/// This is a hard bound on the *allocation* a line index can ask for, not a
/// grid rule: a `.gpls` file carries at most
/// [`MAX_GRID_DIMENSION`](crate::layout::state::MAX_GRID_DIMENSION) (64) rows,
/// and the state layer refuses a `line` past that, so only a direct caller
/// could ever reach this guard — where an absurd index (`1e9`, `usize::MAX`)
/// would otherwise pad a billion empty vectors, or overflow `line + 1`.
/// 1024 is far more rows than any grid this app draws.
pub const MAX_LINE_SLOTS: usize = 1024;

/// How much of the area's width each column takes, of its height each row,
/// and the lines between the videos of a row whose lines are its own.
///
/// An empty list means even shares. The lists are kept for as many columns,
/// rows or videos as there were when they were set: with another count, they
/// all take the same (see [`line_edges`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Weights {
    /// Each column's share of the width.
    pub cols: Vec<f64>,
    /// Each row's share of the height.
    pub rows: Vec<f64>,
    /// A row's own weights, by row index (see [`Weights::line_weights`]).
    pub lines: Vec<Vec<f64>>,
}

impl Weights {
    /// The even weights: every column and row the same.
    pub fn even() -> Self {
        Self::default()
    }

    /// A row's own weights for as many videos as it has, else those it
    /// shares with the other rows.
    pub fn line_weights(&self, line: usize, count: usize, shared: &[f64]) -> Vec<f64> {
        match self.lines.get(line) {
            Some(own) if own.len() == count => own.clone(),
            _ => shared.to_vec(),
        }
    }

    /// These weights with a row's own weights set.
    ///
    /// A `line` past [`MAX_LINE_SLOTS`] leaves the weights as they are instead
    /// of growing an unbounded list (see the constant: the state layer bounds
    /// the index at its JSON boundary first).
    pub fn with_line(&self, line: usize, weights: Vec<f64>) -> Self {
        if line >= MAX_LINE_SLOTS {
            return self.clone();
        }
        let mut lines = self.lines.clone();
        while lines.len() < line + 1 {
            lines.push(Vec::new());
        }
        lines[line] = weights;
        while lines.last().is_some_and(Vec::is_empty) {
            lines.pop();
        }
        Self {
            cols: self.cols.clone(),
            rows: self.rows.clone(),
            lines,
        }
    }

    /// Whether no line is moved: every share even (upstream `is_even` of the
    /// whole grid, as [`crate::layout::lines::GridLines`] uses it).
    pub fn is_even(&self) -> bool {
        self.cols.is_empty() && self.rows.is_empty() && self.lines.is_empty()
    }
}

/// Where the edges of `count` columns (or rows) are, as shares of the area
/// from `0` to `1`: as the weights have them if there is one for each and all
/// are above zero, else all the same width.
///
/// Upstream `line_edges`: the last edge is exactly `1.0`, and a degenerate
/// weight list (wrong length, a zero or negative entry) falls back to even
/// shares rather than dividing by zero.
pub fn line_edges(count: usize, weights: &[f64]) -> Vec<f64> {
    let count = count.max(1);

    if weights.len() != count || weights.iter().fold(f64::INFINITY, |a, &b| a.min(b)) <= 0.0 {
        return (0..=count).map(|index| index as f64 / count as f64).collect();
    }

    let total: f64 = weights.iter().sum();
    let mut edges = Vec::with_capacity(count + 1);
    edges.push(0.0);
    for weight in &weights[..weights.len() - 1] {
        let last = edges[edges.len() - 1];
        edges.push(last + weight / total);
    }
    edges.push(1.0);
    edges
}

/// A cell's box in a grid of `rows` by `cols`, from (`row`, `col`) over
/// `rowspan` rows and `colspan` columns, with the lines where the weights
/// have them.
pub fn grid_box(
    row: usize,
    col: usize,
    rows: usize,
    cols: usize,
    rowspan: usize,
    colspan: usize,
    weights: &Weights,
) -> Box {
    let col_edges = line_edges(cols, &weights.cols);
    let row_edges = line_edges(rows, &weights.rows);
    Box::new(
        col_edges[col.min(col_edges.len() - 1)],
        row_edges[row.min(row_edges.len() - 1)],
        col_edges[(col + colspan).min(col_edges.len() - 1)],
        row_edges[(row + rowspan).min(row_edges.len() - 1)],
    )
}

/// Python's `round` for a non-negative product: half to even.
///
/// Upstream `box_rect` uses `round(left * width)`; Python rounds an exact
/// `.5` to the nearest even integer, where Rust's `f64::round` rounds half
/// away from zero. Byte-identical pixel output needs the same rule, and the
/// golden oracle asserts it exactly.
pub fn python_round(value: f64) -> i64 {
    let floor = value.floor();
    let fraction = value - floor;
    let rounded = if fraction > 0.5 {
        floor + 1.0
    } else if fraction < 0.5 {
        floor
    } else if (floor / 2.0).fract() == 0.0 {
        // An even floor keeps the tie.
        floor
    } else {
        floor + 1.0
    };
    rounded as i64
}

/// The box in an area of this size, as `(x, y, width, height)` pixels, exactly
/// as upstream's `box_rect` returns them (the third and fourth numbers are
/// widths, not edges).
pub fn box_rect(b: Box, width: u32, height: u32) -> (i64, i64, i64, i64) {
    let width = f64::from(width);
    let height = f64::from(height);
    let left = python_round(b.left * width);
    let top = python_round(b.top * height);
    let right = python_round(b.right * width);
    let bottom = python_round(b.bottom * height);
    (left, top, right - left, bottom - top)
}

/// How well pictures of these shapes (`width / height`) show in their boxes,
/// in an area of this size (upstream `picture_score`): the sum of the logs of
/// the pictures' areas, each fitted whole into its box.
pub fn picture_score(placed: &[(Box, f64)], width: u32, height: u32) -> f64 {
    let width = f64::from(width);
    let height = f64::from(height);
    let mut score = 0.0;
    for (b, shape) in placed {
        let box_width = (b.right - b.left) * width;
        let box_height = (b.bottom - b.top) * height;
        let picture_width = box_width.min(box_height * shape);
        score += (picture_width * picture_width / shape).ln();
    }
    score
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn even_edges_divide_the_area() {
        assert_eq!(line_edges(3, &[]), vec![0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0]);
        assert_eq!(line_edges(1, &[]), vec![0.0, 1.0]);
    }

    #[test]
    fn weights_share_the_area_and_end_exactly_at_one() {
        let edges = line_edges(3, &[1.0, 2.0, 1.0]);
        assert_eq!(edges, vec![0.0, 0.25, 0.75, 1.0]);
        assert_eq!(edges[3], 1.0);
    }

    #[test]
    fn degenerate_weights_fall_back_to_even() {
        // Wrong length, a zero and a negative entry: upstream's exact rule.
        assert_eq!(line_edges(2, &[1.0]), vec![0.0, 0.5, 1.0]);
        assert_eq!(
            line_edges(3, &[2.0, 0.0, 5.0]),
            vec![0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0]
        );
        assert_eq!(line_edges(2, &[1.0, -1.0]), vec![0.0, 0.5, 1.0]);
    }

    #[test]
    fn a_box_at_the_half_of_a_1280_by_720_area_is_640_by_360() {
        let b = grid_box(0, 0, 2, 2, 1, 1, &Weights::even());
        assert_eq!(b, Box::new(0.0, 0.0, 0.5, 0.5));
        assert_eq!(box_rect(b, 1280, 720), (0, 0, 640, 360));
    }

    #[test]
    fn rounding_is_python_half_to_even() {
        // Python: round(2.5) == 2, round(3.5) == 4, round(0.5) == 0.
        assert_eq!(python_round(2.5), 2);
        assert_eq!(python_round(3.5), 4);
        assert_eq!(python_round(0.5), 0);
        assert_eq!(python_round(1.5), 2);
        assert_eq!(python_round(2.4), 2);
        assert_eq!(python_round(2.6), 3);
    }

    #[test]
    fn a_row_keeps_its_own_weights_only_for_its_count() {
        let weights = Weights {
            cols: vec![2.0, 1.0],
            rows: Vec::new(),
            lines: vec![vec![1.0, 1.0, 2.0]],
        };
        assert_eq!(
            weights.line_weights(0, 3, &weights.cols),
            vec![1.0, 1.0, 2.0]
        );
        // A different count takes the shared weights.
        assert_eq!(weights.line_weights(0, 2, &weights.cols), vec![2.0, 1.0]);
        assert_eq!(weights.line_weights(1, 2, &weights.cols), vec![2.0, 1.0]);
    }

    #[test]
    fn trailing_empty_line_weights_are_trimmed() {
        let weights = Weights::even()
            .with_line(0, vec![1.0, 2.0])
            .with_line(1, Vec::new());
        assert_eq!(weights.lines, vec![vec![1.0, 2.0]]);
    }
}
