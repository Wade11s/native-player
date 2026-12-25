//! The lines between a grid's cells, and moving one by hand: the pure part of
//! upstream GridPlayer's `gridplayer/utils/layout/lines.py` (commit
//! `0d39520`), GPL-3.0-or-later.
//!
//! A [`Line`] is a divider between columns (`is_column`) or rows, named by a
//! **zero-based internal index**: the line after the column (or row) of that
//! index, i.e. its position is `edges[index + 1]`. The column count's line
//! `0` is the one between the first and the second column; there is no line
//! before the first or after the last.
//!
//! Ported exactly: [`GridLines::moved`] clamps a moved line to the room the
//! cells on either side can give (`MIN_CELL`), [`GridLines::snaps`] lists the
//! places it snaps to (a video just fitting its cell, an alignment with a row
//! whose lines are its own, or the cells either side even), and [`LineDrag`]
//! adds [`Snap`]'s reach/hold hysteresis so a line near a target stays on it
//! until the pointer pulls clearly away.

use crate::layout::boxes::{Box, Weights, line_edges};

/// A cell is never made narrower or shorter than this by a line moved, in
/// pixels, unless the cells next to the line have not that much between them
/// (upstream `MIN_CELL`).
pub const MIN_CELL: f64 = 48.0;

/// How near a line the pointer takes it, in pixels (upstream `LINE_REACH`).
pub const LINE_REACH: f64 = 4.0;

/// How near a line moved comes to where it snaps before it does, in pixels
/// (upstream `SNAP_REACH`).
pub const SNAP_REACH: f64 = 8.0;

/// How far it then has to go to let go, in pixels: further, or it would
/// flicker at the edge (upstream `SNAP_HOLD`).
pub const SNAP_HOLD: f64 = 12.0;

/// Two edges are the same line if they are this near, as shares (upstream
/// `_SAME`).
const SAME: f64 = 1e-9;

/// A line between the columns (or the rows) of a grid: the one after the
/// column (row) of this index. `own` is the row whose own lines it is between
/// (`Weights.lines`), or `None` for a line of the whole grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line {
    /// Whether it is a column divider (else a row divider).
    pub is_column: bool,
    /// Its zero-based internal index: its position is `edges[index + 1]`.
    pub index: usize,
    /// The row (column, in Columns First) whose own lines they are, if any.
    pub own: Option<usize>,
}

impl Line {
    /// A line of the whole grid.
    pub const fn grid(is_column: bool, index: usize) -> Self {
        Self {
            is_column,
            index,
            own: None,
        }
    }

    /// A line between the videos of a row (column) whose lines are its own.
    pub const fn own_line(is_column: bool, index: usize, own: usize) -> Self {
        Self {
            is_column,
            index,
            own: Some(own),
        }
    }

    /// The stable key TSX uses for the divider's hit target and test id:
    /// `col-divider-0`, `row-divider-1`, `row0-divider-1` for a row's own.
    pub fn key(self) -> String {
        let axis = if self.is_column { "col" } else { "row" };
        match self.own {
            Some(own) => format!("{axis}{own}-divider-{}", self.index),
            None => format!("{axis}-divider-{}", self.index),
        }
    }
}

/// Why a line snaps to a place (upstream `SnapKind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapKind {
    /// A video next to the line just fits its cell, no bars.
    Fits,
    /// In line with one in the row (column) before or after, of a row whose
    /// lines are its own.
    Aligned,
    /// The cells on either side of the line the same size.
    Even,
}

impl SnapKind {
    /// The lowercase name the action JSON and the TSX overlay use.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fits => "fits",
            Self::Aligned => "aligned",
            Self::Even => "even",
        }
    }
}

/// A place a line being moved snaps to, in pixels, and why. For
/// [`SnapKind::Fits`], `side` is the side of the line the video that fits is
/// on: before it (`-1`), after it (`1`), or both (`0`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Target {
    /// Where the line would be, in pixels from the area's left (top).
    pub position: f64,
    /// Why it snaps there.
    pub kind: SnapKind,
    /// The side of the line the fitting video is on (`0` for both sides).
    pub side: i32,
}

impl Target {
    /// A target at a position.
    pub const fn new(position: f64, kind: SnapKind, side: i32) -> Self {
        Self {
            position,
            kind,
            side,
        }
    }
}

/// A set of lines: the grid's columns or rows, or a row's own by its index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LineSet {
    /// The grid's column dividers.
    Cols,
    /// The grid's row dividers.
    Rows,
    /// A row's own line dividers, by row index.
    Own(usize),
}

impl LineSet {
    /// The `.gpls`-style name (`cols`, `rows`, or a row's index as text).
    pub fn as_key(self) -> String {
        match self {
            Self::Cols => "cols".to_owned(),
            Self::Rows => "rows".to_owned(),
            Self::Own(row) => row.to_string(),
        }
    }
}

/// A cell in a [`GridLines`]: its box and its picture's width for its height
/// (`None` for one with no picture).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinesCell {
    /// Where the cell goes.
    pub box_: Box,
    /// Its picture's shape (`width / height`), or `None` while unknown.
    pub shape: Option<f64>,
}

impl LinesCell {
    /// A cell with a box and a shape.
    pub const fn new(box_: Box, shape: Option<f64>) -> Self {
        Self { box_, shape }
    }
}

/// The lines between the cells of a grid laid out in an area, as they are
/// and as they can be moved (upstream `GridLines`).
#[derive(Debug, Clone)]
pub struct GridLines {
    /// The column count (at least one).
    pub cols: usize,
    /// The row count (at least one).
    pub rows: usize,
    /// The rows (columns, when `is_columns`) whose lines between the videos
    /// are their own, by index, and how many places each has.
    pub own: std::collections::BTreeMap<usize, usize>,
    /// The area's width in pixels.
    pub width: u32,
    /// The area's height in pixels.
    pub height: u32,
    weights: Weights,
    is_columns: bool,
    along: LineSet,
    across: LineSet,
    counts: std::collections::BTreeMap<LineSet, usize>,
    edges: std::collections::BTreeMap<LineSet, Vec<f64>>,
    /// The cells, grouped by the own set they go between (`None` for the
    /// others), in the order the cells were given.
    cells_by_own: Vec<(Option<usize>, Vec<LinesCell>)>,
}

impl GridLines {
    /// The lines of a grid of `cols` by `rows` cells in an area of this size,
    /// with these weights and these rows having lines of their own.
    pub fn new(
        cells: &[LinesCell],
        cols: usize,
        rows: usize,
        weights: &Weights,
        width: u32,
        height: u32,
        own: &std::collections::BTreeMap<usize, usize>,
        is_columns: bool,
    ) -> Self {
        let cols = cols.max(1);
        let rows = rows.max(1);
        let (along, across) = if is_columns {
            (LineSet::Rows, LineSet::Cols)
        } else {
            (LineSet::Cols, LineSet::Rows)
        };

        let mut counts = std::collections::BTreeMap::new();
        counts.insert(LineSet::Cols, cols);
        counts.insert(LineSet::Rows, rows);
        if (0..counts[&across]).all(|line| own.contains_key(&line)) {
            // Every row's are its own: the grid has none along them.
            counts.remove(&along);
        }
        for (line, count) in own {
            counts.insert(LineSet::Own(*line), *count);
        }

        let mut lines = Self {
            cols,
            rows,
            own: own.clone(),
            width,
            height,
            weights: weights.clone(),
            is_columns,
            along,
            across,
            counts,
            edges: std::collections::BTreeMap::new(),
            cells_by_own: Vec::new(),
        };
        lines.edges = lines.edges_for(weights);

        let across_edges = lines.edges[&across].clone();
        let mut cells_by_own: Vec<(Option<usize>, Vec<LinesCell>)> = vec![(None, Vec::new())];
        for cell in cells {
            let start = if is_columns { cell.box_.left } else { cell.box_.top };
            let row = own.iter().find_map(|(row, _count)| {
                (row < &(across_edges.len() - 1) && (across_edges[*row] - start).abs() < SAME)
                    .then_some(*row)
            });
            match cells_by_own.iter_mut().find(|(key, _)| *key == row) {
                Some((_, group)) => group.push(*cell),
                None => cells_by_own.push((row, vec![*cell])),
            }
        }
        lines.cells_by_own = cells_by_own;
        lines
    }

    /// Every set of lines, with its count and whether its lines are column
    /// dividers: the grid's columns and rows, and each row whose lines are
    /// its own (upstream `_counts`).
    pub fn line_sets(&self) -> Vec<(LineSet, usize, bool)> {
        self.counts
            .iter()
            .map(|(set, count)| (*set, *count, self.is_column(*set)))
            .collect()
    }

    /// The lines as they are, whether moved or not.
    pub fn weights(&self) -> Weights {
        let mut weights = self.weights.clone();
        for (name, edges) in &self.edges {
            match *name {
                LineSet::Cols => weights.cols = shares(edges),
                LineSet::Rows => weights.rows = shares(edges),
                LineSet::Own(_) => {}
            }
        }
        for (row, _count) in &self.own {
            if let Some(edges) = self.edges.get(&LineSet::Own(*row)) {
                weights = weights.with_line(*row, shares(edges));
            }
        }
        weights
    }

    /// Whether this line is one of the grid's dividers: its set exists, the
    /// axis matches that set, and the line is internal to it (there is an edge
    /// on either side). The action layer checks this before taking a line for
    /// a drag, so an index that came from JSON can never reach the lookups
    /// below out of range.
    pub fn has_line(&self, line: Line) -> bool {
        let name = self.set_of(line);
        if !self.counts.contains_key(&name) || line.is_column != self.is_column(name) {
            return false;
        }
        self.line_edges(line).is_some()
    }

    /// The edge list of this line's set when it really holds an *internal*
    /// line: `edges[index]`, `edges[index + 1]` and `edges[index + 2]` all
    /// exist. `None` for an index the set does not have, so a direct call with
    /// a wrong index falls back safely instead of panicking.
    fn line_edges(&self, line: Line) -> Option<&[f64]> {
        let edges = self.edges.get(&self.set_of(line))?;
        (line.index.checked_add(2)? < edges.len()).then_some(edges.as_slice())
    }

    /// Whether every line is even.
    pub fn is_even(&self) -> bool {
        self.edges
            .values()
            .all(|edges| *edges == line_edges(edges.len() - 1, &[]))
    }

    /// Whether every line is where these weights have it, to the pixel.
    pub fn is_at(&self, weights: &Weights) -> bool {
        for (name, other) in self.edges_for(weights) {
            let size = if self.is_column(name) {
                self.width
            } else {
                self.height
            };
            for (edge, moved) in self.edges[&name].iter().zip(other.iter()) {
                if python_round_to_int(edge * f64::from(size))
                    != python_round_to_int(moved * f64::from(size))
                {
                    return false;
                }
            }
        }
        true
    }

    /// The lines with all those the way of this one even: of the grid, or of
    /// the row whose own it is.
    pub fn evened(&self, line: Line) -> Weights {
        let name = self.set_of(line);
        let mut weights = self.weights();
        match name {
            LineSet::Own(row) => {
                // A row whose lines are not its own has no own set: leave the
                // weights as they are rather than indexing a missing key.
                let Some(count) = self.counts.get(&name).copied() else {
                    return weights;
                };
                weights.with_line(row, vec![1.0 / count as f64; count])
            }
            LineSet::Cols => {
                weights.cols = Vec::new();
                weights
            }
            LineSet::Rows => {
                weights.rows = Vec::new();
                weights
            }
        }
    }

    /// Where the line is, in pixels from the area's left (top), as the
    /// cells' edges are; or where it is with the lines as `weights` has
    /// them. `0` for an index the line's set does not have (the action layer
    /// validates first; a direct call must not panic).
    pub fn position(&self, line: Line, weights: Option<&Weights>) -> i64 {
        let computed;
        let edges = match weights {
            None => &self.edges,
            Some(weights) => {
                computed = self.edges_for(weights);
                &computed
            }
        };
        let Some(edges) = edges.get(&self.set_of(line)) else {
            return 0;
        };
        let Some(&position) = edges.get(line.index.saturating_add(1)) else {
            return 0;
        };
        python_round_to_int(position * f64::from(self.size(line)))
    }

    /// Where the line goes from and to, across its cells, in pixels. `(0, 0)`
    /// when no cell is on it (an index its set does not have: see
    /// [`Self::position`]).
    pub fn span(&self, line: Line) -> (i64, i64) {
        let mut starts: Vec<f64> = Vec::new();
        let mut ends: Vec<f64> = Vec::new();
        for cell in self.next_to(line) {
            let (start, end) = if line.is_column {
                (cell.box_.top, cell.box_.bottom)
            } else {
                (cell.box_.left, cell.box_.right)
            };
            starts.push(start);
            ends.push(end);
        }
        let across = if line.is_column {
            f64::from(self.height)
        } else {
            f64::from(self.width)
        };
        if starts.is_empty() {
            // No cell on the line (an index its set does not have): a
            // zero-length span at the area's start, never a cast of infinity.
            return (0, 0);
        }
        let start = starts.iter().fold(f64::INFINITY, |a, &b| a.min(b));
        let end = ends.iter().fold(f64::NEG_INFINITY, |a, &b| a.max(b));
        (
            python_round_to_int(start * across),
            python_round_to_int(end * across),
        )
    }

    /// The line that a point in the area is this near, in pixels, the nearest
    /// if there are two.
    pub fn line_at(&self, x: f64, y: f64, reach: f64) -> Option<Line> {
        let mut found: Vec<(f64, Line)> = Vec::new();
        for (name, edges) in &self.edges {
            let is_column = self.is_column(*name);
            let (along, across) = if is_column { (x, y) } else { (y, x) };
            let across_size = if is_column {
                f64::from(self.height)
            } else {
                f64::from(self.width)
            };
            let own = match name {
                LineSet::Own(row) => Some(*row),
                _ => None,
            };

            for index in 0..edges.len().saturating_sub(2) {
                let line = Line {
                    is_column,
                    index,
                    own,
                };
                let distance = (along - edges[index + 1] * f64::from(self.size(line))).abs();
                if distance > reach {
                    continue;
                }

                for cell in self.next_to(line) {
                    let (start, end) = if is_column {
                        (cell.box_.top, cell.box_.bottom)
                    } else {
                        (cell.box_.left, cell.box_.right)
                    };
                    if start * across_size <= across && across <= end * across_size {
                        found.push((distance, line));
                        break;
                    }
                }
            }
        }

        if found.is_empty() {
            return None;
        }
        // Python's `min` keeps the first of equal keys.
        let mut best = found[0];
        for candidate in &found[1..] {
            if candidate.0 < best.0 {
                best = *candidate;
            }
        }
        Some(best.1)
    }

    /// The lines with this one moved to a position, in pixels, as far as the
    /// cells on either side of it can give. The weights unchanged for an index
    /// its set does not have (see [`Self::position`]).
    pub fn moved(&self, line: Line, position: f64) -> Weights {
        let Some(current) = self.line_edges(line) else {
            return self.weights();
        };
        let mut edges = current.to_vec();
        let (low, high) = self.room(line);
        let size = f64::from(self.size(line));
        edges[line.index + 1] = (position / size).clamp(low, high);

        let name = self.set_of(line);
        if let LineSet::Own(row) = name {
            return self.weights().with_line(row, shares(&edges));
        }
        let mut weights = self.weights();
        match name {
            LineSet::Cols => weights.cols = shares(&edges),
            LineSet::Rows => weights.rows = shares(&edges),
            LineSet::Own(_) => unreachable!("handled above"),
        }
        weights
    }

    /// Where the line snaps to: where a video next to it just fits its cell;
    /// for one of a row whose lines are its own, in line with one of the row
    /// before or after; and where the cells on either side are the same size.
    /// No targets for an index its set does not have (see [`Self::position`]).
    pub fn snaps(&self, line: Line) -> Vec<Target> {
        let size = f64::from(self.size(line));
        let Some(edges) = self.line_edges(line) else {
            return Vec::new();
        };
        let edge = edges[line.index + 1];

        let mut fits: Vec<(f64, i32)> = Vec::new();
        for cell in self.next_to(line) {
            let Some(shape) = cell.shape else {
                continue;
            };
            if line.is_column {
                let start = cell.box_.left * size;
                let end = cell.box_.right * size;
                let fitting = (cell.box_.bottom - cell.box_.top) * f64::from(self.height) * shape;
                if (cell.box_.right - edge).abs() < SAME {
                    fits.push((start + fitting, -1));
                }
                if (cell.box_.left - edge).abs() < SAME {
                    fits.push((end - fitting, 1));
                }
            } else {
                let start = cell.box_.top * size;
                let end = cell.box_.bottom * size;
                let fitting = (cell.box_.right - cell.box_.left) * f64::from(self.width) / shape;
                if (cell.box_.bottom - edge).abs() < SAME {
                    fits.push((start + fitting, -1));
                }
                if (cell.box_.top - edge).abs() < SAME {
                    fits.push((end - fitting, 1));
                }
            }
        }

        let mut aligned: Vec<f64> = Vec::new();
        if let Some(own) = line.own {
            for row in [own.wrapping_sub(1), own + 1] {
                let set = if self.own.contains_key(&row) {
                    LineSet::Own(row)
                } else {
                    self.along
                };
                if row < self.counts[&self.across] {
                    if let Some(row_edges) = self.edges.get(&set) {
                        aligned.extend(
                            row_edges[1..row_edges.len() - 1]
                                .iter()
                                .map(|edge| edge * size),
                        );
                    }
                }
            }
        }

        let even = (edges[line.index] + edges[line.index + 2]) / 2.0 * size;

        let mut places: Vec<(f64, SnapKind, i32)> = fits
            .iter()
            .map(|(position, side)| (*position, SnapKind::Fits, *side))
            .collect();
        places.extend(aligned.iter().map(|p| (*p, SnapKind::Aligned, 0)));
        places.push((even, SnapKind::Even, 0));

        let (low, high) = self.room(line);
        let mut targets: Vec<Target> = merged_targets(&places)
            .into_iter()
            .filter(|t| low * size <= t.position && t.position <= high * size)
            .collect();
        targets.sort_by(|a, b| a.position.partial_cmp(&b.position).unwrap_or(std::cmp::Ordering::Equal));
        targets
    }

    fn edges_for(&self, weights: &Weights) -> std::collections::BTreeMap<LineSet, Vec<f64>> {
        let along = match self.along {
            LineSet::Cols => &weights.cols,
            LineSet::Rows => &weights.rows,
            LineSet::Own(_) => unreachable!("the along set is never a row's own"),
        };
        let mut edges = std::collections::BTreeMap::new();
        for (name, count) in &self.counts {
            let shares = match name {
                LineSet::Own(row) => weights.line_weights(*row, *count, along),
                LineSet::Cols => weights.cols.clone(),
                LineSet::Rows => weights.rows.clone(),
            };
            edges.insert(*name, line_edges(*count, &shares));
        }
        edges
    }

    fn set_of(&self, line: Line) -> LineSet {
        match line.own {
            Some(own) => LineSet::Own(own),
            None => {
                if line.is_column {
                    LineSet::Cols
                } else {
                    LineSet::Rows
                }
            }
        }
    }

    fn is_column(&self, name: LineSet) -> bool {
        match name {
            LineSet::Own(_) => !self.is_columns,
            LineSet::Cols => true,
            LineSet::Rows => false,
        }
    }

    fn next_to(&self, line: Line) -> Vec<LinesCell> {
        let name = self.set_of(line);
        let Some(&edge) = self
            .edges
            .get(&name)
            .and_then(|edges| edges.get(line.index.saturating_add(1)))
        else {
            return Vec::new();
        };

        let empty: Vec<LinesCell> = Vec::new();
        let cells: &[LinesCell] = match line.own {
            Some(own) => self
                .cells_by_own
                .iter()
                .find(|(key, _)| *key == Some(own))
                .map(|(_, group)| group.as_slice())
                .unwrap_or(&empty),
            None if name == self.along => self
                .cells_by_own
                .iter()
                .find(|(key, _)| key.is_none())
                .map(|(_, group)| group.as_slice())
                .unwrap_or(&empty),
            None => {
                // Every group's cells, in the order they were given.
                return self
                    .cells_by_own
                    .iter()
                    .flat_map(|(_, group)| group.iter().copied())
                    .filter(|cell| is_on(cell, line, edge))
                    .collect();
            }
        };

        cells
            .iter()
            .copied()
            .filter(|cell| is_on(cell, line, edge))
            .collect()
    }

    fn room(&self, line: Line) -> (f64, f64) {
        let Some(edges) = self.line_edges(line) else {
            // No such line: it may move anywhere in the area.
            return (0.0, 1.0);
        };
        let low = edges[line.index];
        let high = edges[line.index + 2];
        let size = self.size(line).max(1) as f64;
        let least = (MIN_CELL / size).min((high - low) / 4.0);
        (low + least, high - least)
    }

    fn size(&self, line: Line) -> u32 {
        if line.is_column {
            self.width
        } else {
            self.height
        }
    }
}

/// Whether a cell has an edge on the line.
fn is_on(cell: &LinesCell, line: Line, edge: f64) -> bool {
    let sides = if line.is_column {
        (cell.box_.left, cell.box_.right)
    } else {
        (cell.box_.top, cell.box_.bottom)
    };
    (sides.0 - edge).abs() < SAME || (sides.1 - edge).abs() < SAME
}

/// A line being moved: it goes to a place it snaps to once near enough, and
/// from it only once far enough (upstream `Snap`).
#[derive(Debug, Clone)]
pub struct Snap {
    /// How near a target the line comes to snap, in pixels.
    pub reach: f64,
    /// How far from the target it has to go to let go, in pixels.
    pub hold: f64,
    /// The target it holds, if any.
    pub target: Option<Target>,
}

impl Default for Snap {
    fn default() -> Self {
        Self {
            reach: SNAP_REACH,
            hold: SNAP_HOLD,
            target: None,
        }
    }
}

impl Snap {
    /// A snap with these reaches.
    pub fn new(reach: f64, hold: f64) -> Self {
        Self {
            reach,
            hold,
            target: None,
        }
    }

    /// The position the line takes when moved to `position` with these
    /// targets: the held target while within `hold`, else the nearest target
    /// within `reach`, else the position itself.
    pub fn apply(&mut self, position: f64, targets: &[Target]) -> f64 {
        if let Some(target) = self.target {
            if (position - target.position).abs() <= self.hold {
                return target.position;
            }
        }

        let mut near: Option<Target> = None;
        for target in targets {
            if (position - target.position).abs() <= self.reach {
                let closer = near
                    .map(|best| {
                        (position - target.position).abs() < (position - best.position).abs()
                    })
                    .unwrap_or(true);
                if closer {
                    near = Some(*target);
                }
            }
        }
        if let Some(target) = near {
            self.target = Some(target);
            return target.position;
        }

        self.target = None;
        position
    }

    /// Let go of the target.
    pub fn let_go(&mut self) {
        self.target = None;
    }
}

/// A line being dragged: the lines as they were when it was taken, and the
/// places it snaps to (upstream `LineDrag`).
#[derive(Debug, Clone)]
pub struct LineDrag {
    /// The line being dragged.
    pub line: Line,
    /// The weights before the drag started (what Escape restores).
    pub before: Weights,
    targets: Vec<Target>,
    snap: Snap,
}

impl LineDrag {
    /// Take the line for a drag over these lines.
    pub fn new(line: Line, lines: &GridLines) -> Self {
        Self {
            line,
            before: lines.weights(),
            targets: lines.snaps(line),
            snap: Snap::default(),
        }
    }

    /// What it snapped to, if it has.
    pub fn target(&self) -> Option<Target> {
        self.snap.target
    }

    /// The places it snaps to.
    pub fn targets(&self) -> &[Target] {
        &self.targets
    }

    /// The lines with the line moved to `position` pixels from the area's
    /// edge, or to where it snaps near there when `is_snapping`.
    pub fn moved(&mut self, lines: &GridLines, position: f64, is_snapping: bool) -> Weights {
        let position = if is_snapping {
            self.snap.apply(position, &self.targets)
        } else {
            self.snap.let_go();
            position
        };
        lines.moved(self.line, position)
    }

    /// Where it is with the lines at these weights (see [`Self::moved`]).
    pub fn position(&self, lines: &GridLines, weights: &Weights) -> i64 {
        lines.position(self.line, Some(weights))
    }

    /// Let go of the current target (Escape during a drag and re-press).
    pub fn let_go(&mut self) {
        self.snap.let_go();
    }
}

/// Targets of these places, `(position, kind, side)` in order, the first kept
/// of those at the same place; but where videos either side fit there, one
/// [`SnapKind::Fits`] on both sides (`side` `0`).
pub fn merged_targets(places: &[(f64, SnapKind, i32)]) -> Vec<Target> {
    let mut targets: Vec<Target> = Vec::new();
    for (position, kind, side) in places {
        let same = targets
            .iter()
            .position(|t| (t.position - position).abs() < 0.5);
        match same {
            None => targets.push(Target::new(*position, *kind, *side)),
            Some(index) => {
                if *kind == SnapKind::Fits && targets[index].side != *side {
                    targets[index].side = 0;
                }
            }
        }
    }
    targets
}

/// Python's `round` to an integer, half to even (see
/// [`crate::layout::boxes::python_round`]).
fn python_round_to_int(value: f64) -> i64 {
    crate::layout::boxes::python_round(value)
}

/// The shares between consecutive edges.
fn shares(edges: &[f64]) -> Vec<f64> {
    edges.windows(2).map(|pair| pair[1] - pair[0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::boxes::grid_box;

    fn six_cells() -> Vec<LinesCell> {
        let mut cells = Vec::new();
        for row in 0..2 {
            for col in 0..3 {
                cells.push(LinesCell::new(
                    grid_box(row, col, 2, 3, 1, 1, &Weights::even()),
                    Some(16.0 / 9.0),
                ));
            }
        }
        cells
    }

    fn lines() -> GridLines {
        GridLines::new(
            &six_cells(),
            3,
            2,
            &Weights {
                cols: vec![1.0, 1.0, 1.0],
                rows: vec![1.0, 1.0],
                lines: Vec::new(),
            },
            1200,
            800,
            &std::collections::BTreeMap::new(),
            false,
        )
    }

    #[test]
    fn a_line_position_is_the_edge_after_its_index() {
        let lines = lines();
        assert_eq!(lines.position(Line::grid(true, 0), None), 400);
        assert_eq!(lines.position(Line::grid(true, 1), None), 800);
        assert_eq!(lines.position(Line::grid(false, 0), None), 400);
    }

    #[test]
    fn a_line_moved_updates_the_column_weights() {
        let lines = lines();
        let mut drag = LineDrag::new(Line::grid(true, 0), &lines);
        let weights = drag.moved(&lines, 250.0, false);
        assert!((weights.cols[0] - 250.0 / 1200.0).abs() < 1e-12);
        assert_eq!(drag.position(&lines, &weights), 250);
        // The other lines stay where they were.
        assert_eq!(weights.cols[2], lines.weights().cols[2]);
    }

    #[test]
    fn moving_a_line_beyond_its_room_is_clamped() {
        let lines = lines();
        let mut drag = LineDrag::new(Line::grid(true, 0), &lines);
        let weights = drag.moved(&lines, -500.0, false);
        assert!(weights.cols[0] > 0.0);
        assert!(weights.cols[0] < 1.0 / 3.0);
        let weights = drag.moved(&lines, 5000.0, false);
        assert!(weights.cols[0] < 2.0 / 3.0);
    }

    #[test]
    fn a_line_snaps_to_an_even_neighbour_and_holds() {
        let lines = lines();
        let mut drag = LineDrag::new(Line::grid(true, 0), &lines);
        // The even target of the first column is its own place: 400 px.
        assert!(drag.targets().iter().any(|t| t.kind == SnapKind::Even));
        let weights = drag.moved(&lines, 404.0, true);
        assert_eq!(drag.position(&lines, &weights), 400);
        assert_eq!(drag.target().map(|t| t.kind), Some(SnapKind::Even));
        // Inside the hold distance it stays on the target...
        let weights = drag.moved(&lines, 410.0, true);
        assert_eq!(drag.position(&lines, &weights), 400);
        // ...and past it lets go.
        let weights = drag.moved(&lines, 430.0, true);
        assert_eq!(drag.position(&lines, &weights), 430);
        assert_eq!(drag.target(), None);
    }

    #[test]
    fn the_line_nearest_a_point_is_taken() {
        let lines = lines();
        assert_eq!(lines.line_at(402.0, 100.0, LINE_REACH), Some(Line::grid(true, 0)));
        assert_eq!(lines.line_at(410.0, 100.0, LINE_REACH), None);
    }

    #[test]
    fn line_keys_are_stable() {
        assert_eq!(Line::grid(true, 0).key(), "col-divider-0");
        assert_eq!(Line::grid(false, 1).key(), "row-divider-1");
        assert_eq!(Line::own_line(false, 1, 2).key(), "row2-divider-1");
    }
}
