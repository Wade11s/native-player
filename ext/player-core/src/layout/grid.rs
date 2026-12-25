//! The Fixed grid: cells at exact positions, some covering more than one,
//! with holes kept or filled — the pure part of upstream GridPlayer's
//! `gridplayer/utils/layout/grid_layout.py` (commit `0d39520`),
//! GPL-3.0-or-later.
//!
//! Unlike the Auto flow layout, a Fixed grid can have holes and a cell can
//! span rows and columns. `preallocate` keeps every place in the grid shown,
//! empty ones included; without it the grid shows exactly the cells that
//! have videos (see [`GridLayout::displayed_size`]).
//!
//! Ported exactly: the drop rules (a drop on a cell's middle swaps or
//! replaces, edges insert and push, a hole on the current canvas is filled
//! first), the compaction of empty outer rows and columns, and the movement
//! of the videos a resized or moved cell would cover.
//!
//! Grid templates (`apply_template`/`is_template`, upstream's
//! `GridTemplate`) are P2.x; they are not part of issue #10.

use std::collections::{BTreeMap, BTreeSet};

use crate::layout::boxes::{Box, Weights, grid_box};
use crate::layout::drop_zone::DropZone;

/// Which way a drop pushes (upstream `Direction`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Left.
    Left,
    /// Right.
    Right,
    /// Up.
    Up,
    /// Down.
    Down,
}

/// A zone's direction, for the zones that have one.
pub fn zone_to_direction(zone: DropZone) -> Option<Direction> {
    match zone {
        DropZone::Before => Some(Direction::Left),
        DropZone::After => Some(Direction::Right),
        DropZone::Above => Some(Direction::Up),
        DropZone::Below => Some(Direction::Down),
        DropZone::Center => None,
    }
}

const fn delta(direction: Direction) -> (i64, i64) {
    match direction {
        Direction::Left => (0, -1),
        Direction::Right => (0, 1),
        Direction::Up => (-1, 0),
        Direction::Down => (1, 0),
    }
}

/// The places a cell at (`row`, `col`) of that span covers.
fn area(row: usize, col: usize, rowspan: usize, colspan: usize) -> BTreeSet<(usize, usize)> {
    let mut places = BTreeSet::new();
    for r in row..row + rowspan {
        for c in col..col + colspan {
            places.insert((r, c));
        }
    }
    places
}

/// A video's cell in a Fixed grid: where it starts, and how many rows and
/// columns it covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GridCell {
    /// The video's id.
    pub video_id: String,
    /// The row it starts in.
    pub row: usize,
    /// The column it starts in.
    pub col: usize,
    /// How many rows it takes.
    pub rowspan: usize,
    /// How many columns it takes.
    pub colspan: usize,
}

impl GridCell {
    /// A cell of one place.
    pub fn new(video_id: impl Into<String>, row: usize, col: usize) -> Self {
        Self {
            video_id: video_id.into(),
            row,
            col,
            rowspan: 1,
            colspan: 1,
        }
    }

    /// A cell over this many rows and columns.
    pub fn spanning(
        video_id: impl Into<String>,
        row: usize,
        col: usize,
        rowspan: usize,
        colspan: usize,
    ) -> Self {
        Self {
            video_id: video_id.into(),
            row,
            col,
            rowspan,
            colspan,
        }
    }

    fn covered(&self) -> BTreeSet<(usize, usize)> {
        area(self.row, self.col, self.rowspan, self.colspan)
    }
}

/// A drop of a big cell beside another (upstream `_BigDrop`).
struct BigDrop {
    big: GridCell,
    beside: String,
    direction: Direction,
    hole: (usize, usize),
    spot: (usize, usize),
}

/// The Fixed grid: cells at exact positions, over `max_rows` by `max_cols`
/// places.
#[derive(Debug, Clone, Default)]
pub struct GridLayout {
    /// The row count the grid may grow to.
    pub max_rows: usize,
    /// The column count the grid may grow to.
    pub max_cols: usize,
    /// Whether empty places are shown and kept.
    pub preallocate: bool,
    /// The cells that have videos.
    pub cells: Vec<GridCell>,
    /// Its cells being resized by hand: all of them shown, as with
    /// `preallocate`, and the empty ones kept.
    pub is_editing: bool,
}

impl GridLayout {
    /// A grid of this size.
    pub fn new(max_rows: usize, max_cols: usize, preallocate: bool, cells: Vec<GridCell>) -> Self {
        Self {
            max_rows: max_rows.max(1),
            max_cols: max_cols.max(1),
            preallocate,
            cells,
            is_editing: false,
        }
    }

    /// Whether all of its cells are shown, the empty ones too.
    pub fn shows_every_cell(&self) -> bool {
        self.preallocate || self.is_editing
    }

    /// A deep copy.
    pub fn copy(&self) -> Self {
        self.clone()
    }

    /// The ids of the videos with a cell, in cell order.
    pub fn occupied_ids(&self) -> Vec<String> {
        self.cells.iter().map(|cell| cell.video_id.clone()).collect()
    }

    /// How many columns and rows are actually shown.
    pub fn displayed_size(&self) -> (usize, usize) {
        if self.shows_every_cell() {
            return (self.max_cols.max(1), self.max_rows.max(1));
        }
        if self.cells.is_empty() {
            return (1, 1);
        }
        let rows = self
            .cells
            .iter()
            .map(|cell| cell.row + cell.rowspan)
            .max()
            .unwrap_or(0);
        let cols = self
            .cells
            .iter()
            .map(|cell| cell.col + cell.colspan)
            .max()
            .unwrap_or(0);
        (cols.max(1), rows.max(1))
    }

    /// Shift occupied cells so empty rows and columns on the outside
    /// disappear. Interior holes are kept. Nothing when `preallocate` is on,
    /// or while the cells are edited.
    pub fn compact_edges(&mut self) {
        if self.shows_every_cell() {
            return;
        }
        if self.cells.is_empty() {
            return;
        }

        let min_row = self.cells.iter().map(|cell| cell.row).min().unwrap_or(0);
        let min_col = self.cells.iter().map(|cell| cell.col).min().unwrap_or(0);
        if min_row == 0 && min_col == 0 {
            return;
        }

        for cell in &mut self.cells {
            cell.row -= min_row;
            cell.col -= min_col;
        }
        self.sort_cells();
    }

    /// The empty places the grid shows.
    pub fn empty_positions(&self) -> Vec<(usize, usize)> {
        let (cols, rows) = self.displayed_size();
        let occupied = self.occupied_map();
        let mut places = Vec::new();
        for row in 0..rows {
            for col in 0..cols {
                if !occupied.contains_key(&(row, col)) {
                    places.push((row, col));
                }
            }
        }
        places
    }

    /// Where each video's cell goes, over all the cells it spans, the lines
    /// between them where the weights have them.
    pub fn boxes(&self, weights: &Weights) -> Vec<(GridCell, Box)> {
        let (cols, rows) = self.displayed_size();
        self.cells
            .iter()
            .map(|cell| {
                (
                    cell.clone(),
                    grid_box(
                        cell.row,
                        cell.col,
                        rows,
                        cols,
                        cell.rowspan,
                        cell.colspan,
                        weights,
                    ),
                )
            })
            .collect()
    }

    /// The places no video covers, over the whole maximum grid.
    pub fn free_capacity(&self) -> usize {
        let occupied: usize = self
            .cells
            .iter()
            .map(|cell| cell.rowspan * cell.colspan)
            .sum();
        (self.max_rows * self.max_cols).saturating_sub(occupied)
    }

    /// The video at a place, if any.
    pub fn id_at(&self, row: usize, col: usize) -> Option<&str> {
        self.occupied_map()
            .get(&(row, col))
            .map(|index| self.cells[*index].video_id.as_str())
    }

    /// The videos, in the order the grid reads them (row by row).
    pub fn order(&self) -> Vec<String> {
        let occupied = self.occupied_map();
        let mut ids: Vec<String> = Vec::new();
        for (row, col) in self.fill_positions(true) {
            if let Some(index) = occupied.get(&(row, col)) {
                let id = &self.cells[*index].video_id;
                if !ids.contains(id) {
                    ids.push(id.clone());
                }
            }
        }
        ids
    }

    /// Where a video's cell starts.
    pub fn position_of(&self, video_id: &str) -> Option<(usize, usize)> {
        self.find_cell(video_id)
            .map(|index| (self.cells[index].row, self.cells[index].col))
    }

    /// Whether the grid holds a video.
    pub fn contains(&self, video_id: &str) -> bool {
        self.find_cell(video_id).is_some()
    }

    /// How many rows and columns a video's cell covers.
    pub fn span_of(&self, video_id: &str) -> Option<(usize, usize)> {
        self.find_cell(video_id)
            .map(|index| (self.cells[index].rowspan, self.cells[index].colspan))
    }

    /// Make a video's cell cover `rowspan` x `colspan` places, over where it
    /// is: where it covers the fewest other videos, then as near its top left
    /// corner as it can (upstream `set_span`).
    pub fn set_span(&mut self, video_id: &str, rowspan: usize, colspan: usize) -> bool {
        let Some(index) = self.find_cell(video_id) else {
            return false;
        };
        if rowspan == 0
            || colspan == 0
            || rowspan > self.max_rows
            || colspan > self.max_cols
        {
            return false;
        }

        let cell = self.cells[index].clone();
        let big = GridCell::spanning(
            video_id,
            cell.row.min(self.max_rows - rowspan),
            cell.col.min(self.max_cols - colspan),
            rowspan,
            colspan,
        );

        let mut spots = self.spots_over(&cell, &big);
        spots.sort_by_key(|spot| self.in_the_way(video_id, &area(spot.0, spot.1, rowspan, colspan)));
        for (row, col) in spots {
            if self.place(video_id, row, col, rowspan, colspan) {
                return true;
            }
        }

        match self.flowed_after(&big) {
            None => false,
            Some(placed) => {
                self.cells = placed;
                self.sort_cells();
                self.compact_edges();
                true
            }
        }
    }

    /// Whether another video's cell covers any of this area (upstream
    /// `_in_the_way`).
    fn in_the_way(&self, video_id: &str, places: &BTreeSet<(usize, usize)>) -> usize {
        self.cells
            .iter()
            .filter(|cell| cell.video_id != video_id && !cell.covered().is_disjoint(places))
            .count()
    }

    /// The cells with `big` in, the videos from its place on moved along in
    /// their order; `None` where they do not all fit.
    fn flowed_after(&mut self, big: &GridCell) -> Option<Vec<GridCell>> {
        let start = self.index(big);
        let moving: Vec<GridCell> = self
            .others(big)
            .into_iter()
            .filter(|other| self.index(other) >= start || !other.covered().is_disjoint(&big.covered()))
            .collect();
        let (max_rows, max_cols) = (self.max_rows, self.max_cols);
        self.resettled(big, &moving, |occupied, other| {
            Self::first_fit_static(occupied, other, start, max_rows, max_cols)
        })
    }

    /// Every other video's cell.
    fn others(&self, big: &GridCell) -> Vec<GridCell> {
        self.cells
            .iter()
            .filter(|cell| cell.video_id != big.video_id)
            .cloned()
            .collect()
    }

    /// The cells with `big` in, those moving each put, in their order, where
    /// `find_spot` finds.
    fn resettled<F>(&self, big: &GridCell, moving: &[GridCell], find_spot: F) -> Option<Vec<GridCell>>
    where
        F: Fn(&BTreeSet<(usize, usize)>, &GridCell) -> Option<(usize, usize)>,
    {
        let mut placed: Vec<GridCell> = self
            .others(big)
            .into_iter()
            .filter(|cell| !moving.contains(cell))
            .collect();
        placed.push(big.clone());

        let mut occupied: BTreeSet<(usize, usize)> =
            placed.iter().flat_map(GridCell::covered).collect();
        let mut ordered = moving.to_vec();
        ordered.sort_by_key(|cell| self.index(cell));
        for other in ordered {
            let spot = find_spot(&occupied, &other)?;
            let mut moved = other.clone();
            moved.row = spot.0;
            moved.col = spot.1;
            occupied.extend(moved.covered());
            placed.push(moved);
        }
        Some(placed)
    }

    /// Where `big`'s corner can go with it over some of the cell, nearest
    /// where it would be first.
    fn spots_over(&self, cell: &GridCell, big: &GridCell) -> Vec<(usize, usize)> {
        let mut spots = Vec::new();
        for row in 0..=self.max_rows - big.rowspan {
            for col in 0..=self.max_cols - big.colspan {
                if !area(row, col, big.rowspan, big.colspan).is_disjoint(&cell.covered()) {
                    spots.push((row, col));
                }
            }
        }
        spots.sort_by_key(|spot| {
            spot.0.abs_diff(big.row) + spot.1.abs_diff(big.col)
        });
        spots
    }

    /// Put a video's cell at (`row`, `col`) over `rowspan` x `colspan`
    /// places: moved, resized, or both. The videos it then covers go to the
    /// free places nearest where they were, those it left first, so that one
    /// moved onto another of its size swaps with it.
    pub fn place(
        &mut self,
        video_id: &str,
        row: usize,
        col: usize,
        rowspan: usize,
        colspan: usize,
    ) -> bool {
        let Some(index) = self.find_cell(video_id) else {
            return false;
        };
        if !self.fits(row, col, rowspan, colspan) {
            return false;
        }

        let cell = self.cells[index].clone();
        let big = GridCell::spanning(video_id, row, col, rowspan, colspan);
        let left: BTreeSet<(usize, usize)> = cell
            .covered()
            .difference(&big.covered())
            .copied()
            .collect();

        let displaced: Vec<GridCell> = self
            .others(&big)
            .into_iter()
            .filter(|other| !other.covered().is_disjoint(&big.covered()))
            .collect();
        let max_rows = self.max_rows;
        let max_cols = self.max_cols;
        let Some(placed) = self.resettled(&big, &displaced, |occupied, other| {
            Self::nearest_fit_static(occupied, other, &left, max_rows, max_cols)
        }) else {
            return false;
        };

        self.cells = placed;
        self.sort_cells();
        self.compact_edges();
        true
    }

    /// Whether a video's cell could be put there, on a copy.
    pub fn can_place(
        &self,
        video_id: &str,
        row: usize,
        col: usize,
        rowspan: usize,
        colspan: usize,
    ) -> bool {
        let mut copy = self.copy();
        copy.place(video_id, row, col, rowspan, colspan)
    }

    /// The span a video's cell has with this many rows and columns more
    /// (fewer, if negative), from one to as many as the grid has.
    pub fn stepped(&self, video_id: &str, rows: i64, cols: i64) -> Option<(usize, usize)> {
        let (rowspan, colspan) = self.span_of(video_id)?;
        let stepped = (
            (rowspan as i64 + rows).clamp(1, self.max_rows as i64) as usize,
            (colspan as i64 + cols).clamp(1, self.max_cols as i64) as usize,
        );
        (stepped != (rowspan, colspan)).then_some(stepped)
    }

    /// The spans to try for a video's cell made a step bigger or smaller,
    /// the first there is room for.
    pub fn steps(&self, video_id: &str, rows: i64, cols: i64) -> Vec<(usize, usize)> {
        let Some(first) = self.stepped(video_id, rows, cols) else {
            return Vec::new();
        };
        let mut spans = vec![first];
        if rows != 0 && cols != 0 {
            let (rowspan, colspan) = self.span_of(video_id).unwrap_or((1, 1));
            let by_rows = self.stepped(video_id, rows, 0);
            let by_cols = self.stepped(video_id, 0, cols);
            let ways = if colspan <= rowspan {
                [by_cols, by_rows]
            } else {
                [by_rows, by_cols]
            };
            for span in ways.into_iter().flatten() {
                if !spans.contains(&span) {
                    spans.push(span);
                }
            }
        }
        spans
    }

    /// The first of the spans for the step there is room for.
    pub fn step_span(&self, video_id: &str, rows: i64, cols: i64) -> Option<(usize, usize)> {
        let (rowspan, colspan) = self.span_of(video_id).unwrap_or((1, 1));
        let free = self.free_capacity() as i64;
        self.steps(video_id, rows, cols).into_iter().find(|span| {
            (span.0 * span.1) as i64 - (rowspan * colspan) as i64 <= free && {
                let mut copy = self.copy();
                copy.set_span(video_id, span.0, span.1)
            }
        })
    }

    /// The videos' cells that cover more than one place.
    pub fn big_cells(&self) -> Vec<&GridCell> {
        self.cells
            .iter()
            .filter(|cell| (cell.rowspan, cell.colspan) != (1, 1))
            .collect()
    }

    /// Where the cell's top left corner comes, going row by row.
    fn index(&self, cell: &GridCell) -> usize {
        cell.row * self.max_cols + cell.col
    }

    /// The free place for a cell of its span, all of it in `preferred` if
    /// there is one, else nearest where it is: of those as near, one further
    /// on, row by row, so that its order stays.
    fn nearest_fit_static(
        occupied: &BTreeSet<(usize, usize)>,
        cell: &GridCell,
        preferred: &BTreeSet<(usize, usize)>,
        max_rows: usize,
        max_cols: usize,
    ) -> Option<(usize, usize)> {
        let mut spots: Vec<(bool, usize, bool, usize, usize)> = Vec::new();
        for row in 0..=max_rows - cell.rowspan {
            for col in 0..=max_cols - cell.colspan {
                let places = area(row, col, cell.rowspan, cell.colspan);
                if !places.is_disjoint(occupied) {
                    continue;
                }
                let distance = row.abs_diff(cell.row) + col.abs_diff(cell.col);
                let is_before = (row, col) < (cell.row, cell.col);
                spots.push((!places.is_subset(preferred), distance, is_before, row, col));
            }
        }
        spots.into_iter().min().map(|(_, _, _, row, col)| (row, col))
    }

    /// The first place from `start` on, row by row, a cell of its span fits
    /// in, none of it occupied.
    fn first_fit_static(
        occupied: &BTreeSet<(usize, usize)>,
        cell: &GridCell,
        start: usize,
        max_rows: usize,
        max_cols: usize,
    ) -> Option<(usize, usize)> {
        for index in start..max_rows * max_cols {
            let (row, col) = (index / max_cols, index % max_cols);
            if row + cell.rowspan <= max_rows
                && col + cell.colspan <= max_cols
                && area(row, col, cell.rowspan, cell.colspan).is_disjoint(occupied)
            {
                return Some((row, col));
            }
        }
        None
    }

    /// Add videos into the displayed holes first, then grow within the
    /// maximum grid. Returns the ids left over.
    pub fn add(&mut self, video_ids: &[String]) -> Vec<String> {
        self.place_in_empties(video_ids, true, None)
    }

    /// Remove a video's cell.
    pub fn remove(&mut self, video_id: &str) {
        self.remove_video(video_id);
    }

    /// Shuffle the videos between their cells (deterministically, so tests
    /// reproduce).
    pub fn shuffle(&mut self) {
        let occupied_ids = self.occupied_ids();
        if occupied_ids.len() <= 1 {
            return;
        }
        let mut shuffled = occupied_ids.clone();
        crate::layout::flow::deterministic_shuffle(&mut shuffled);
        if shuffled == occupied_ids {
            shuffled.rotate_left(1);
        }
        self.shuffle_occupied(&shuffled);
    }

    /// Give the videos these ids, in cell order.
    pub fn shuffle_occupied(&mut self, order: &[String]) {
        let actual = self.cells.len();
        assert_eq!(
            order.len(),
            actual,
            "shuffle order must match the video cell count"
        );
        for (cell, id) in self.cells.iter_mut().zip(order) {
            cell.video_id = id.clone();
        }
    }

    /// Rename a video.
    pub fn replace_id(&mut self, old_id: &str, new_id: &str) {
        for cell in &mut self.cells {
            if cell.video_id == old_id {
                cell.video_id = new_id.to_owned();
            }
        }
    }

    /// Drop videos, or an internal drag of a video, on a target (upstream
    /// `drop`). Returns the ids left over.
    #[allow(clippy::too_many_arguments)]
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
        let (row, col) = self.resolve_pos(row, col, dst_id);

        if let Some(src_id) = src_id {
            return self.drop_internal(src_id, row, col, zone, is_replace);
        }

        let (Some(row), Some(col), Some(zone)) = (row, col, zone) else {
            return self.place_in_empties(video_ids, true, None);
        };

        if zone == DropZone::Center {
            return self.drop_on_center(row, col, video_ids, is_replace, false);
        }

        let Some(direction) = zone_to_direction(zone) else {
            return self.place_in_empties(video_ids, true, None);
        };

        let (leftover, rejected) = self.drop_on_edge(row, col, direction, video_ids);
        if !rejected {
            return leftover;
        }
        self.place_in_empties(video_ids, true, None)
    }

    fn drop_internal(
        &mut self,
        src_id: &str,
        row: Option<usize>,
        col: Option<usize>,
        zone: Option<DropZone>,
        is_replace: bool,
    ) -> Vec<String> {
        let (Some(row), Some(col)) = (row, col) else {
            return Vec::new();
        };

        if is_replace {
            let Some(dst_id) = self.id_at(row, col).map(str::to_owned) else {
                return Vec::new();
            };
            if dst_id == src_id {
                return Vec::new();
            }
            self.remove_video(src_id);
            self.occupy(row, col, src_id);
            self.compact_edges();
            return Vec::new();
        }

        if zone == Some(DropZone::Center) {
            if !self.trade_places(src_id, row, col) {
                self.drop_on_center(row, col, &[src_id.to_owned()], false, true);
            }
            return Vec::new();
        }

        let Some(direction) = zone.and_then(zone_to_direction) else {
            return vec![src_id.to_owned()];
        };

        let snapshot = self.cells.clone();
        let is_dropped = if self.span_of(src_id) != Some((1, 1)) {
            self.drop_big_beside(src_id, row, col, direction)
        } else {
            self.remove_video(src_id);
            let (_leftover, rejected) = self.drop_on_edge(row, col, direction, &[src_id.to_owned()]);
            !rejected
        };
        if !is_dropped {
            self.cells = snapshot;
            return vec![src_id.to_owned()];
        }
        Vec::new()
    }

    /// A video dropped on the one at (`row`, `col`), their cells of other
    /// sizes: the bigger moves to the other's place, as near its corner as
    /// the grid lets it, keeping its size, and the videos it then covers go
    /// to where it was. False for cells of a size, which swap their videos.
    fn trade_places(&mut self, video_id: &str, row: usize, col: usize) -> bool {
        let Some(index) = self.find_cell(video_id) else {
            return false;
        };
        let cell = self.cells[index].clone();
        let Some(other_index) = self.occupied_map().get(&(row, col)).copied() else {
            return false;
        };
        let other = self.cells[other_index].clone();
        if other.video_id == video_id {
            return false;
        }
        if (cell.rowspan, cell.colspan) == (other.rowspan, other.colspan) {
            return false;
        }

        let (mover, there) = if cell.rowspan * cell.colspan > 1 {
            (cell, other)
        } else {
            (other, cell)
        };
        self.place(
            &mover.video_id,
            there.row.min(self.max_rows - mover.rowspan),
            there.col.min(self.max_cols - mover.colspan),
            mover.rowspan,
            mover.colspan,
        )
    }

    /// A big cell dropped on a side of the cell at (`row`, `col`), keeping
    /// its size (upstream `_drop_big_beside`).
    fn drop_big_beside(&mut self, video_id: &str, row: usize, col: usize, direction: Direction) -> bool {
        let Some(index) = self.find_cell(video_id) else {
            return false;
        };
        let big = self.cells[index].clone();
        let (rowspan, colspan) = (big.rowspan, big.colspan);

        let beside_index = self.occupied_map().get(&(row, col)).copied();
        let Some(beside_index) = beside_index else {
            let spot_row = row.min(self.max_rows.saturating_sub(rowspan));
            let spot_col = col.min(self.max_cols.saturating_sub(colspan));
            return self.place(video_id, spot_row, spot_col, rowspan, colspan);
        };
        let beside = self.cells[beside_index].clone();
        if beside.video_id == video_id {
            let spot_row = row.min(self.max_rows.saturating_sub(rowspan));
            let spot_col = col.min(self.max_cols.saturating_sub(colspan));
            return self.place(video_id, spot_row, spot_col, rowspan, colspan);
        }

        let (top, left) = (beside.row, beside.col);
        let (bottom, right) = (top + beside.rowspan, left + beside.colspan);
        let across_row = top.min(self.max_rows.saturating_sub(rowspan));
        let across_col = left.min(self.max_cols.saturating_sub(colspan));
        let (hole, spot) = match direction {
            Direction::Up => (
                (top.wrapping_sub(rowspan), across_col),
                (top, across_col),
            ),
            Direction::Down => ((bottom, across_col), (bottom, across_col)),
            Direction::Left => (
                (across_row, left.wrapping_sub(colspan)),
                (across_row, left),
            ),
            Direction::Right => ((across_row, right), (across_row, right)),
        };
        let drop = BigDrop {
            big,
            beside: beside.video_id.clone(),
            direction,
            hole,
            spot,
        };

        for way in 0..3 {
            let mut grid = self.copy();
            grid.remove_video(video_id);
            let done = match way {
                0 => grid.into_hole(&drop),
                1 => grid.pushing_in(&drop),
                _ => grid.nearest_beside(&drop),
            };
            if done {
                self.cells = grid.cells;
                return true;
            }
        }
        false
    }

    fn into_hole(&mut self, drop: &BigDrop) -> bool {
        let (row, col) = drop.hole;
        if !self.is_free(row, col, drop.big.rowspan, drop.big.colspan) {
            return false;
        }
        self.put(&drop.big, row, col);
        true
    }

    fn pushing_in(&mut self, drop: &BigDrop) -> bool {
        let (row, col) = drop.spot;
        let mut big = drop.big.clone();
        big.row = row;
        big.col = col;
        if !self.fits(row, col, big.rowspan, big.colspan) {
            return false;
        }

        let push = delta(match drop.direction {
            Direction::Up | Direction::Down => Direction::Down,
            _ => Direction::Right,
        });
        loop {
            let mut taken: Vec<(usize, usize)> = big
                .covered()
                .intersection(&self.occupied_map().keys().copied().collect())
                .copied()
                .collect();
            if taken.is_empty() {
                break;
            }
            taken.sort();
            let last = *taken.last().expect("not empty");
            if !self.shift_line(last.0, last.1, push.0, push.1) {
                return false;
            }
        }
        self.put(&drop.big, row, col);
        true
    }

    fn nearest_beside(&mut self, drop: &BigDrop) -> bool {
        let (rowspan, colspan) = (drop.big.rowspan, drop.big.colspan);
        let row = drop.hole.0.min(self.max_rows.saturating_sub(rowspan));
        let col = drop.hole.1.min(self.max_cols.saturating_sub(colspan));
        self.cells.push(drop.big.clone());
        if !self.place(&drop.big.video_id, row, col, rowspan, colspan) {
            return false;
        }

        let Some(big_index) = self.find_cell(&drop.big.video_id) else {
            return false;
        };
        let big = self.cells[big_index].clone();
        let Some(beside_index) = self.find_cell(&drop.beside) else {
            return false;
        };
        let beside = self.cells[beside_index].clone();
        match drop.direction {
            Direction::Up => beside.row >= big.row + big.rowspan,
            Direction::Down => beside.row + beside.rowspan <= big.row,
            Direction::Left => beside.col >= big.col + big.colspan,
            Direction::Right => beside.col + beside.colspan <= big.col,
        }
    }

    fn is_free(&self, row: usize, col: usize, rowspan: usize, colspan: usize) -> bool {
        self.fits(row, col, rowspan, colspan)
            && area(row, col, rowspan, colspan).is_disjoint(&self.occupied_map().keys().copied().collect())
    }

    fn fits(&self, row: usize, col: usize, rowspan: usize, colspan: usize) -> bool {
        rowspan >= 1
            && colspan >= 1
            && rowspan <= self.max_rows.saturating_sub(row)
            && colspan <= self.max_cols.saturating_sub(col)
    }

    fn put(&mut self, cell: &GridCell, row: usize, col: usize) {
        let mut placed = cell.clone();
        placed.row = row;
        placed.col = col;
        self.cells.push(placed);
        self.sort_cells();
        self.compact_edges();
    }

    fn resolve_pos(
        &self,
        row: Option<usize>,
        col: Option<usize>,
        dst_id: Option<&str>,
    ) -> (Option<usize>, Option<usize>) {
        if row.is_some() && col.is_some() {
            return (row, col);
        }
        if let Some(dst_id) = dst_id {
            if let Some(position) = self.position_of(dst_id) {
                return (Some(position.0), Some(position.1));
            }
        }
        (row, col)
    }

    /// Keep the cells that still fit, moving clipped ones into the remaining
    /// empties. Returns the ids that do not fit in the new grid.
    pub fn resize(
        &mut self,
        max_rows: usize,
        max_cols: usize,
        preallocate: Option<bool>,
    ) -> Vec<String> {
        self.max_rows = max_rows.max(1);
        self.max_cols = max_cols.max(1);
        if let Some(preallocate) = preallocate {
            self.preallocate = preallocate;
        }

        let mut kept: Vec<GridCell> = Vec::new();
        let mut cut: Vec<GridCell> = Vec::new();
        for cell in &self.cells {
            if cell.row < self.max_rows && cell.col < self.max_cols {
                let mut fitted = cell.clone();
                fitted.rowspan = cell.rowspan.min(self.max_rows - cell.row);
                fitted.colspan = cell.colspan.min(self.max_cols - cell.col);
                kept.push(fitted);
            } else {
                cut.push(cell.clone());
            }
        }
        cut.sort_by_key(|cell| (cell.row, cell.col));

        self.cells = kept;
        let cut_ids: Vec<String> = cut.into_iter().map(|cell| cell.video_id).collect();
        self.place_in_empties(&cut_ids, false, None)
    }

    /// Remove a video's cell.
    pub fn remove_video(&mut self, video_id: &str) {
        self.cells.retain(|cell| cell.video_id != video_id);
    }

    /// A cell where it was, of the span it was, if all of that is in the grid
    /// and free; whether it went.
    pub fn put_back(&mut self, cell: &GridCell) -> bool {
        if !self.fits(cell.row, cell.col, cell.rowspan, cell.colspan) {
            return false;
        }
        if !cell.covered().is_disjoint(&self.occupied_map().keys().copied().collect()) {
            return false;
        }
        self.cells.push(cell.clone());
        true
    }

    /// Put a video at (`row`, `col`), in place of the one there: in the whole
    /// of its cell, should it be a big one.
    pub fn occupy(&mut self, row: usize, col: usize, video_id: &str) {
        self.remove_video(video_id);
        match self.occupied_map().get(&(row, col)).copied() {
            None => self.cells.push(GridCell::new(video_id, row, col)),
            Some(index) => self.cells[index].video_id = video_id.to_owned(),
        }
    }

    /// Fill displayed holes first, then grow within the maximum grid. Returns
    /// the ids left over.
    pub fn place_in_empties(
        &mut self,
        video_ids: &[String],
        compact: bool,
        along: Option<Direction>,
    ) -> Vec<String> {
        if video_ids.is_empty() {
            return Vec::new();
        }
        for video_id in video_ids {
            self.remove_video(video_id);
        }

        let mut occupied = self.occupied_map();
        let mut leftover = video_ids.to_vec();

        for (row, col) in self.place_positions(along) {
            if leftover.is_empty() {
                break;
            }
            if occupied.contains_key(&(row, col)) {
                continue;
            }
            let video_id = leftover.remove(0);
            self.cells.push(GridCell::new(&video_id, row, col));
            occupied.insert((row, col), self.cells.len() - 1);
        }

        if compact {
            self.compact_edges();
        }
        leftover
    }

    /// Swap two videos between their cells.
    pub fn swap_videos(&mut self, id_a: &str, id_b: &str) {
        if id_a == id_b {
            return;
        }
        if self.find_cell(id_a).is_none() || self.find_cell(id_b).is_none() {
            return;
        }
        for cell in &mut self.cells {
            if cell.video_id == id_a {
                cell.video_id = id_b.to_owned();
            } else if cell.video_id == id_b {
                cell.video_id = id_a.to_owned();
            }
        }
    }

    /// Drop videos on the cell at (`row`, `col`): inside it when there is
    /// one, on its left edge when it is empty (upstream `drop_on_center`).
    pub fn drop_on_center(
        &mut self,
        row: usize,
        col: usize,
        video_ids: &[String],
        is_replace: bool,
        is_internal: bool,
    ) -> Vec<String> {
        if video_ids.is_empty() {
            return Vec::new();
        }

        let existing = self
            .occupied_map()
            .get(&(row, col))
            .copied()
            .map(|index| self.cells[index].clone());

        if is_internal && !is_replace {
            if let Some(existing) = &existing {
                if existing.video_id == video_ids[0] {
                    return video_ids[1..].to_vec();
                }
                self.swap_videos(&existing.video_id, &video_ids[0]);
                self.compact_edges();
                return video_ids[1..].to_vec();
            }
        }

        if existing.is_none() {
            let (leftover, rejected) = self.drop_on_edge(row, col, Direction::Right, video_ids);
            if rejected {
                return self.place_in_empties(video_ids, true, None);
            }
            return leftover;
        }

        if is_replace {
            // Filling an existing cell's place: the `None` case returned above.
            self.occupy(row, col, &video_ids[0]);
            let leftover = self.place_in_empties(&video_ids[1..], true, None);
            self.compact_edges();
            return leftover;
        }

        let (leftover, rejected) = self.drop_on_edge(row, col, Direction::Left, video_ids);
        let leftover = if rejected {
            self.place_in_empties(video_ids, true, None)
        } else {
            leftover
        };
        self.compact_edges();
        leftover
    }

    /// Drop videos beside the cell at (`row`, `col`), on this side: into a
    /// hole there, else pushed in, else placed in the nearest empties.
    pub fn drop_on_edge(
        &mut self,
        row: usize,
        col: usize,
        direction: Direction,
        video_ids: &[String],
    ) -> (Vec<String>, bool) {
        if video_ids.is_empty() {
            return (Vec::new(), false);
        }

        let snapshot = self.cells.clone();
        let (ok, last_pos) = self.drop_one_edge(row, col, direction, &video_ids[0]);
        let Some(last_pos) = last_pos.filter(|_| ok) else {
            self.cells = snapshot;
            return (video_ids.to_vec(), true);
        };

        let remaining = &video_ids[1..];
        let (d_row, d_col) = delta(direction);
        let (mut cur_r, mut cur_c) = last_pos;

        let mut still: Vec<String> = Vec::new();
        let mut chain = true;
        for video_id in remaining {
            if !chain {
                still.push(video_id.clone());
                continue;
            }
            let next = (
                (cur_r as i64 + d_row) as usize,
                (cur_c as i64 + d_col) as usize,
            );
            let in_max = (cur_r as i64 + d_row) >= 0
                && (cur_c as i64 + d_col) >= 0
                && next.0 < self.max_rows
                && next.1 < self.max_cols;
            let occupied = self.occupied_map();
            if in_max && !occupied.contains_key(&next) {
                self.occupy(next.0, next.1, video_id);
                cur_r = next.0;
                cur_c = next.1;
            } else {
                still.push(video_id.clone());
                chain = false;
            }
        }

        let leftover = self.place_in_empties(&still, true, Some(direction));
        self.compact_edges();
        (leftover, false)
    }

    /// Put one video on the edge of a cell (upstream `_drop_one_edge`).
    fn drop_one_edge(
        &mut self,
        row: usize,
        col: usize,
        direction: Direction,
        video_id: &str,
    ) -> (bool, Option<(usize, usize)>) {
        self.remove_video(video_id);
        let occupied = self.occupied_map();

        // Dropping on an empty cell fills it, regardless of edge zone.
        if row < self.max_rows && col < self.max_cols && !occupied.contains_key(&(row, col)) {
            self.occupy(row, col, video_id);
            return (true, Some((row, col)));
        }

        let cell = occupied.get(&(row, col)).copied().map(|index| self.cells[index].clone());
        let (top, left) = match &cell {
            Some(cell) => (cell.row, cell.col),
            None => (row, col),
        };
        let bottom = match &cell {
            Some(cell) => top + cell.rowspan,
            // `saturating_add`: an index from an action may be `usize::MAX`,
            // and this arithmetic must not overflow (a value that large is not
            // a cell, so only the bounds checks below matter).
            None => row.saturating_add(1),
        };
        let right = match &cell {
            Some(cell) => left + cell.colspan,
            None => col.saturating_add(1),
        };

        let (n_r, n_c) = match direction {
            Direction::Left => (row, left.wrapping_sub(1)),
            Direction::Right => (row, right),
            Direction::Up => (top.wrapping_sub(1), col),
            Direction::Down => (bottom, col),
        };
        // Fill a hole in the current canvas.
        if self.in_displayed(n_r, n_c)
            && !occupied.contains_key(&(n_r, n_c))
            && n_r < self.max_rows
            && n_c < self.max_cols
        {
            self.occupy(n_r, n_c, video_id);
            return (true, Some((n_r, n_c)));
        }

        let (dest_r, dest_c, push) = if matches!(direction, Direction::Left | Direction::Right) {
            let dest_r = row;
            let dest_c = if direction == Direction::Left { left } else { right };
            if self.can_insert_col() && dest_r < self.max_rows && dest_c < self.max_cols {
                self.insert_grid_col(dest_c);
                self.occupy(dest_r, dest_c, video_id);
                return (true, Some((dest_r, dest_c)));
            }
            (dest_r, dest_c, (0, 1))
        } else {
            let dest_r = if direction == Direction::Up { top } else { bottom };
            let dest_c = col;
            if self.can_insert_row() && dest_r < self.max_rows && dest_c < self.max_cols {
                self.insert_grid_row(dest_r);
                self.occupy(dest_r, dest_c, video_id);
                return (true, Some((dest_r, dest_c)));
            }
            (dest_r, dest_c, (1, 0))
        };

        if dest_r >= self.max_rows || dest_c >= self.max_cols {
            return (false, None);
        }
        if !self.shift_line(dest_r, dest_c, push.0, push.1) {
            return (false, None);
        }
        self.occupy(dest_r, dest_c, video_id);
        (true, Some((dest_r, dest_c)))
    }

    /// The video cells by the place they cover (`(row, col)` -> index).
    fn occupied_map(&self) -> BTreeMap<(usize, usize), usize> {
        let mut mapping = BTreeMap::new();
        for (index, cell) in self.cells.iter().enumerate() {
            for row in cell.row..cell.row + cell.rowspan {
                for col in cell.col..cell.col + cell.colspan {
                    mapping.insert((row, col), index);
                }
            }
        }
        mapping
    }

    fn find_cell(&self, video_id: &str) -> Option<usize> {
        self.cells.iter().position(|cell| cell.video_id == video_id)
    }

    fn fill_positions(&self, rows_first: bool) -> Vec<(usize, usize)> {
        let mut positions = Vec::new();
        if rows_first {
            for row in 0..self.max_rows {
                for col in 0..self.max_cols {
                    positions.push((row, col));
                }
            }
        } else {
            for col in 0..self.max_cols {
                for row in 0..self.max_rows {
                    positions.push((row, col));
                }
            }
        }
        positions
    }

    /// Interior holes of the current canvas, then unused maximum-grid cells.
    fn place_positions(&self, along: Option<Direction>) -> Vec<(usize, usize)> {
        let rows_first = !matches!(along, Some(Direction::Up | Direction::Down));
        let (disp_cols, disp_rows) = self.displayed_size();
        let mut positions = Vec::new();
        for (row, col) in self.fill_positions(rows_first) {
            if row < disp_rows && col < disp_cols {
                positions.push((row, col));
            }
        }
        if !self.shows_every_cell() {
            for (row, col) in self.fill_positions(rows_first) {
                if row >= disp_rows || col >= disp_cols {
                    positions.push((row, col));
                }
            }
        }
        positions
    }

    fn in_displayed(&self, row: usize, col: usize) -> bool {
        let (cols, rows) = self.displayed_size();
        row < rows && col < cols
    }

    /// A big cell a new row goes through gets a row more.
    fn insert_grid_row(&mut self, at_row: usize) {
        for cell in &mut self.cells {
            if cell.row >= at_row {
                cell.row += 1;
            } else if cell.row + cell.rowspan > at_row {
                cell.rowspan += 1;
            }
        }
    }

    /// A big cell a new column goes through gets a column more.
    fn insert_grid_col(&mut self, at_col: usize) {
        for cell in &mut self.cells {
            if cell.col >= at_col {
                cell.col += 1;
            } else if cell.col + cell.colspan > at_col {
                cell.colspan += 1;
            }
        }
    }

    fn can_insert_row(&self) -> bool {
        if self.cells.is_empty() {
            return self.max_rows > 0;
        }
        self.cells
            .iter()
            .map(|cell| cell.row + cell.rowspan)
            .max()
            .unwrap_or(0)
            < self.max_rows
    }

    fn can_insert_col(&self) -> bool {
        if self.cells.is_empty() {
            return self.max_cols > 0;
        }
        self.cells
            .iter()
            .map(|cell| cell.col + cell.colspan)
            .max()
            .unwrap_or(0)
            < self.max_cols
    }

    /// Make (`row`, `col`) empty by pushing the cell there one step along,
    /// and each cell in its way, and in theirs, as far as the first holes.
    /// A big cell moves as one, pushing all it comes up against.
    fn shift_line(&mut self, row: usize, col: usize, d_row: i64, d_col: i64) -> bool {
        let occupied = self.occupied_map();
        let Some(first) = occupied.get(&(row, col)).copied() else {
            return true;
        };

        let mut pushed: Vec<usize> = vec![first];
        let mut cursor = 0;
        while cursor < pushed.len() {
            let cell_index = pushed[cursor];
            cursor += 1;
            for (cur_r, cur_c) in self.cells[cell_index].covered() {
                let to = (cur_r as i64 + d_row, cur_c as i64 + d_col);
                if to.0 < 0 || to.1 < 0 || to.0 as usize >= self.max_rows || to.1 as usize >= self.max_cols {
                    return false;
                }
                if let Some(other) = occupied.get(&(to.0 as usize, to.1 as usize)).copied() {
                    if !pushed.contains(&other) {
                        pushed.push(other);
                    }
                }
            }
        }

        for (index, cell) in self.cells.iter_mut().enumerate() {
            if pushed.contains(&index) {
                cell.row = (cell.row as i64 + d_row) as usize;
                cell.col = (cell.col as i64 + d_col) as usize;
            }
        }
        true
    }

    fn sort_cells(&mut self) {
        self.cells.sort_by_key(|cell| cell.row * self.max_cols + cell.col);
    }
}


#[cfg(test)]
mod self_tests {
    use super::*;

    fn grid_of(cells: Vec<GridCell>, rows: usize, cols: usize) -> GridLayout {
        GridLayout::new(rows, cols, false, cells)
    }

    /// Upstream `_flowed_after`: a big cell grows over other videos, which go
    /// to the free places after it, in their order — never overlapping.
    #[test]
    fn growing_a_cell_flows_the_videos_it_covers_along() {
        let mut grid = grid_of(
            vec![
                GridCell::new("a", 0, 0),
                GridCell::new("b", 1, 0),
                GridCell::new("c", 2, 0),
                GridCell::new("d", 3, 0),
            ],
            4,
            2,
        );
        // Two rows tall over 'b': 'b' goes to the free place nearest where it
        // was (upstream `_nearest_fit`), and the others stay.
        assert!(grid.set_span("a", 2, 1));
        assert_eq!(grid.span_of("a"), Some((2, 1)));
        assert_eq!(grid.position_of("b"), Some((1, 1)));
        assert_eq!(grid.position_of("c"), Some((2, 0)));
        assert_eq!(grid.position_of("d"), Some((3, 0)));
        assert_eq!(grid.order(), vec!["a", "b", "c", "d"]);
        let mut places = BTreeSet::new();
        for (cell, _) in grid.boxes(&Weights::even()) {
            for place in cell.covered() {
                assert!(
                    places.insert(place),
                    "({}, {}) is covered twice",
                    place.0,
                    place.1
                );
            }
        }
    }

    /// Upstream `step_span`: the first span it tries that the grid has room
    /// for, else none.
    #[test]
    fn a_span_step_finds_the_first_span_with_room() {
        let grid = grid_of(
            vec![
                GridCell::new("a", 0, 0),
                GridCell::new("b", 0, 1),
                GridCell::new("c", 1, 0),
                GridCell::new("d", 1, 1),
            ],
            2,
            2,
        );
        // A full 2x2 grid has no room for a bigger cell.
        assert_eq!(grid.step_span("a", 1, 0), None);
        assert_eq!(grid.steps("a", 1, 0), vec![(2, 1)]);

        let roomy = grid_of(
            vec![GridCell::new("a", 0, 0), GridCell::new("b", 0, 1)],
            2,
            2,
        );
        assert_eq!(roomy.step_span("a", 1, 0), Some((2, 1)));
    }

    /// Upstream `place` paints nothing over anything: the videos a moved cell
    /// leaves go to the nearest free places, and a cell can be moved without
    /// resizing.
    #[test]
    fn moving_a_cell_keeps_the_grid_consistent() {
        let mut grid = grid_of(
            vec![
                GridCell::new("a", 0, 0),
                GridCell::new("b", 1, 1),
                GridCell::new("c", 2, 0),
            ],
            3,
            3,
        );
        assert!(grid.place("c", 0, 2, 1, 1));
        assert_eq!(grid.position_of("c"), Some((0, 2)));
        assert_eq!(grid.cells.len(), 3);
        // The grid's rows and columns shrink to what the videos cover.
        assert_eq!(grid.displayed_size(), (3, 2));
    }
}
