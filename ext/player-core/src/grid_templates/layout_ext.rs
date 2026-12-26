//! The two template operations the grid itself needed and issue #10 left out
//! (upstream `grid_layout.py:380-410`, commit `0d39520`), GPL-3.0-or-later.
//!
//! Issue #10 ported `GridLayout` in full — `set_span`, `place`, `resize`,
//! `step_span`, `compact_edges`, `big_cells`, `order` — and says in its header
//! that `apply_template`/`is_template` are P2.x. They are added here as an
//! **extension trait**, so `ext/player-core/src/layout/` stays untouched
//! (0 diff): the same grid object, two more methods, no copy of the geometry.
//!
//! Neither method reimplements anything: `apply_template` builds the cells the
//! template's [`GridTemplate::places`] names and hands them to the grid's own
//! stable top-left sort and `compact_edges`; `is_template` compares the size
//! and the big-cell set with the grid's own [`GridLayout::big_cells`].

use std::collections::BTreeSet;

use crate::layout::grid::{GridCell, GridLayout};

use super::template::GridTemplate;

/// The template operations, on the grid issue #10 already built.
pub trait GridTemplateLayoutExt {
    /// The grid made the template, the videos put in its cells in their order,
    /// as many as it has cells for (upstream `GridLayout.apply_template`).
    ///
    /// The size becomes the template's, the cells are the first `video_ids`
    /// in [`GridTemplate::places`] order, sorted by their top-left place, and
    /// empty outer rows and columns are compacted away — unless the grid shows
    /// every cell, exactly as the grid does everywhere else.
    fn apply_template(&mut self, template: &GridTemplate, video_ids: &[String]);

    /// Whether the grid is the template: its size, and its big cells where the
    /// template has them (upstream `GridLayout.is_template`).
    ///
    /// Empty cells are not videos and never count as big cells, as upstream's
    /// `big_cells` filters them out.
    fn is_template(&self, template: &GridTemplate) -> bool;

    /// The videos' cells that cover more than one place, empty ones left out —
    /// upstream's `big_cells` itself, which the `#10` grid answers only for
    /// occupied cells.
    fn video_big_cells(&self) -> Vec<GridCell>;
}

impl GridTemplateLayoutExt for GridLayout {
    fn apply_template(&mut self, template: &GridTemplate, video_ids: &[String]) {
        self.max_rows = template.rows.max(1) as usize;
        self.max_cols = template.cols.max(1) as usize;

        let places = template.places();
        let mut cells: Vec<GridCell> = video_ids
            .iter()
            .zip(places.iter())
            .map(|(video_id, place)| {
                GridCell::spanning(
                    video_id.clone(),
                    place[0].max(0) as usize,
                    place[1].max(0) as usize,
                    place[2].max(1) as usize,
                    place[3].max(1) as usize,
                )
            })
            .collect();
        let max_cols = self.max_cols;
        cells.sort_by_key(|cell| cell.row * max_cols + cell.col);
        self.cells = cells;
        self.compact_edges();
    }

    fn is_template(&self, template: &GridTemplate) -> bool {
        let big: BTreeSet<[i64; 4]> = self
            .video_big_cells()
            .iter()
            .map(|cell| {
                [
                    cell.row as i64,
                    cell.col as i64,
                    cell.rowspan as i64,
                    cell.colspan as i64,
                ]
            })
            .collect();

        (self.max_cols as i64, self.max_rows as i64) == (template.cols, template.rows)
            && big == template.big_set()
    }

    fn video_big_cells(&self) -> Vec<GridCell> {
        self.cells
            .iter()
            .filter(|cell| {
                !cell.video_id.is_empty() && (cell.rowspan, cell.colspan) != (1, 1)
            })
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid_templates::template::built_in;

    fn grid(rows: usize, cols: usize, cells: Vec<GridCell>) -> GridLayout {
        GridLayout::new(rows, cols, false, cells)
    }

    fn ids(count: usize) -> Vec<String> {
        (1..=count).map(|index| format!("v{index}")).collect()
    }

    #[test]
    fn applying_the_one_plus_five_template_puts_the_first_video_in_the_big_cell() {
        let template = built_in("1 + 5").expect("1 + 5");
        let mut grid = grid(
            3,
            3,
            vec![
                GridCell::new("v1", 0, 0),
                GridCell::new("v2", 0, 1),
                GridCell::new("v3", 1, 0),
                GridCell::new("v4", 1, 1),
            ],
        );

        grid.apply_template(template, &ids(6));

        assert_eq!((grid.max_rows, grid.max_cols), (3, 3));
        assert_eq!(
            grid.cells,
            vec![
                GridCell::spanning("v1", 0, 0, 2, 2),
                GridCell::spanning("v2", 0, 2, 1, 1),
                GridCell::spanning("v3", 1, 2, 1, 1),
                GridCell::spanning("v4", 2, 0, 1, 1),
                GridCell::spanning("v5", 2, 1, 1, 1),
                GridCell::spanning("v6", 2, 2, 1, 1),
            ]
        );
        assert!(grid.is_template(template));

        // Fewer videos than places: the remaining places stay empty.
        grid.apply_template(template, &ids(3));
        assert_eq!(grid.cells.len(), 3);
        assert!(grid.is_template(template));

        // More videos than places: only as many as fit.
        grid.apply_template(template, &ids(9));
        assert_eq!(grid.cells.len(), 6);
    }

    #[test]
    fn a_grid_that_shows_every_cell_keeps_its_outer_rows_and_columns() {
        let template = built_in("2 + 8").expect("2 + 8");
        let mut grid = GridLayout::new(4, 4, true, vec![]);
        grid.apply_template(template, &ids(3));
        // Preallocated: the four rows and columns stay, the cells are where the
        // template puts them.
        assert_eq!((grid.max_rows, grid.max_cols), (4, 4));
        assert_eq!(grid.cells[0], GridCell::spanning("v1", 0, 0, 2, 2));
        assert_eq!(grid.cells[1], GridCell::spanning("v2", 0, 2, 2, 2));
        assert_eq!(grid.cells[2], GridCell::spanning("v3", 2, 0, 1, 1));
    }

    #[test]
    fn is_template_compares_the_size_and_the_big_cells() {
        let template = built_in("1 + 2").expect("1 + 2");

        let mut made = grid(2, 3, vec![]);
        made.apply_template(template, &ids(3));
        assert!(made.is_template(template));

        // The same shape at another size is not the template.
        let bigger = GridLayout::new(3, 4, false, made.cells.clone());
        assert!(!bigger.is_template(template));

        // A plain 2x3 grid is not "1 + 2": it has no big cell.
        let plain = grid(
            2,
            3,
            vec![
                GridCell::new("v1", 0, 0),
                GridCell::new("v2", 1, 0),
                GridCell::new("v3", 0, 1),
            ],
        );
        assert!(!plain.is_template(template));
    }

    #[test]
    fn an_empty_cell_is_never_a_big_cell() {
        let grid = grid(
            2,
            2,
            vec![
                GridCell::spanning("", 0, 0, 2, 2),
                GridCell::new("v1", 0, 0),
            ],
        );
        assert!(grid.video_big_cells().is_empty());
    }
}
