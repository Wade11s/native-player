//! `GridTemplate`: a Fixed Grid with big cells, as upstream keeps the built-in
//! presets (`gridplayer/params/static.py:197-252`, commit `0d39520`),
//! GPL-3.0-or-later.
//!
//! A template is a size and the big cells in it: `cols` by `rows` places, and
//! for each big cell its row, column, rowspan and colspan. The videos go into
//! the **big cells first**, in the template's own order, then into the others
//! row by row ([`GridTemplate::places`]) — which is why `"1 + 5"` puts the
//! first video in its 2×2 cell and the next five along the edges.
//!
//! Geometry is pure `i64` arithmetic on purpose. Upstream is Python, so a
//! hand-written or stale template can carry `0`, `-1` or a negative span, and
//! [`GridTemplate::fits`] has to answer `false` for those without any cast into
//! an unsigned type ([`crate::layout::grid::GridLayout`] is `usize`-based, so
//! the command layer in [`super::controller`] is the one place that guards the
//! boundary — see the module comment there).
//!
//! It can also carry **any** `i64` — a hand-edited store entry or a request
//! body is not this module's to trust — so no span is ever added without
//! `saturating_add` and no coverage walk is ever proportional to a span: the
//! walk stops at [`COVERED_LIMIT`], which is past the last place
//! [`GridTemplate::places`] can ask about, so a `rowspan` of `i64::MAX` costs
//! at most `COVERED_LIMIT` rows instead of `2^63` and a place of `i64::MAX`
//! costs nothing at all (the range is empty).
//!
//! Issue #10 deliberately left this out: it says in
//! `ext/player-core/src/layout/grid.rs:16-17` that templates are P2.x. The
//! extension trait in [`super::layout_ext`] adds the two template methods to
//! that grid without changing it.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

/// The largest rows or columns a Fixed Grid may have (upstream
/// `MAX_FIXED_SIZE`, `params/static.py:195`).
pub const MAX_FIXED_SIZE: i64 = 100;

/// The settings key the user's own templates live under (upstream
/// `managers/grid_templates.py:18`, `SETTING`).
pub const TEMPLATE_SETTING: &str = "player/grid_templates";

/// A video's cell made a step bigger or smaller: rows and columns more
/// (upstream `managers/grid.py:74-81`, `CELL_STEPS`).
///
/// The order is upstream's dict order, which is the order the Cell Size menu
/// lists them in.
pub const CELL_STEPS: &[(&str, i64, i64)] = &[
    ("bigger", 1, 1),
    ("smaller", -1, -1),
    ("wider", 0, 1),
    ("narrower", 0, -1),
    ("taller", 1, 0),
    ("shorter", -1, 0),
];

/// A step's rows and columns, by its name.
pub fn cell_step(name: &str) -> Option<(i64, i64)> {
    CELL_STEPS
        .iter()
        .find(|(step, _, _)| *step == name)
        .map(|(_, rows, cols)| (*rows, *cols))
}

/// A big cell's place as the template keeps it: row, column, rowspan,
/// colspan.
pub type BigCell = [i64; 4];

/// The first unit coordinate a caller can no longer ask about.
///
/// [`GridTemplate::places`] walks `0..min(size, MAX_FIXED_SIZE + 1)`, so the
/// largest coordinate it ever queries is `MAX_FIXED_SIZE` (`100`); this limit
/// is strictly past it, so covering `0..COVERED_LIMIT` on both axes covers
/// **every** place any caller can ask about.
const COVERED_LIMIT: i64 = MAX_FIXED_SIZE + 2;

/// The places one big cell covers, as far as a caller can ask about them.
///
/// Upstream's `covered` is
/// `{(row + r, col + c) for r in range(rowspan) for c in range(colspan)}` —
/// the rectangle `[row, row + rowspan) x [col, col + colspan)`. That rectangle
/// intersected with `0..COVERED_LIMIT` squared is what this returns, and it is
/// **exactly** upstream's set for every non-negative coordinate a caller can
/// query: a queried `(r, c)` lies in it iff `row <= r < row + rowspan` and
/// `col <= c < col + colspan`, which is the only membership test upstream's
/// set is ever asked, and every queried `r`/`c` is below the limit. Negative
/// coordinates (which nothing queries, and which a hand-edited template can
/// only reach with a negative place) are never walked, and `saturating_add`
/// keeps a span of `i64::MAX` from overflowing — it stops at the limit instead
/// of walking `2^63` places.
fn covered_places([row, col, rowspan, colspan]: &BigCell) -> BTreeSet<(i64, i64)> {
    let mut places = BTreeSet::new();
    let first_row = (*row).max(0);
    let end_row = (*row).saturating_add((*rowspan).max(0)).min(COVERED_LIMIT);
    let first_col = (*col).max(0);
    let end_col = (*col).saturating_add((*colspan).max(0)).min(COVERED_LIMIT);
    for r in first_row..end_row {
        for c in first_col..end_col {
            places.insert((r, c));
        }
    }
    places
}

/// A Fixed Grid with big cells (upstream `GridTemplate`).
///
/// `big` is a `Vec<[i64; 4]>` rather than a `Vec<(i64, i64, i64, i64)>` so it
/// deserializes straight from the four-element JSON arrays upstream's
/// `model_dump` writes, and rejects anything that is not exactly four numbers
/// rather than silently reinterpreting it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridTemplate {
    /// How many columns the grid has.
    pub cols: i64,
    /// How many rows it has.
    pub rows: i64,
    /// Its big cells, in the order their videos come in.
    #[serde(default)]
    pub big: Vec<BigCell>,
}

impl GridTemplate {
    /// A template of this size with these big cells.
    pub fn new(cols: i64, rows: i64, big: Vec<BigCell>) -> Self {
        Self { cols, rows, big }
    }

    /// The places its big cells cover, as far as [`Self::places`] can ask
    /// (upstream's `covered`, clamped to [`COVERED_LIMIT`]).
    fn covered(&self) -> BTreeSet<(i64, i64)> {
        let mut covered = BTreeSet::new();
        for cell in &self.big {
            covered.extend(covered_places(cell));
        }
        covered
    }

    /// Whether it is a grid there can be: no bigger than a Fixed Grid goes,
    /// its big cells inside it, none over another (upstream `fits`).
    ///
    /// A size of `0` or less, or a big cell with a negative place or a span
    /// below one, is not a grid: `false`, never a panic. A place or a span of
    /// `i64::MAX` is not one either — refused by the same comparisons, with
    /// `saturating_add` so the sums themselves cannot overflow.
    pub fn fits(&self) -> bool {
        if !(1..=MAX_FIXED_SIZE).contains(&self.rows) || !(1..=MAX_FIXED_SIZE).contains(&self.cols)
        {
            return false;
        }

        let mut covered: BTreeSet<(i64, i64)> = BTreeSet::new();
        for cell in &self.big {
            let [row, col, rowspan, colspan] = *cell;
            if row.min(col) < 0 || rowspan.min(colspan) < 1 {
                return false;
            }
            // `saturating_add` is exact here: both addends are non-negative
            // after the check above, so the only sum it changes is one past
            // `i64::MAX` — and that is past every size this function allows,
            // which is the same `false` upstream's unbounded Python sum gives.
            // Every span that gets past this check is inside a grid of at most
            // `MAX_FIXED_SIZE`, so `covered_places` walks upstream's exact
            // rectangle and the overlap test below sees the full area.
            if row.saturating_add(rowspan) > self.rows || col.saturating_add(colspan) > self.cols {
                return false;
            }
            let area = covered_places(cell);
            if !area.is_disjoint(&covered) {
                return false;
            }
            covered.extend(area);
        }

        true
    }

    /// The places the videos go into, in order: the big cells first, in the
    /// template's order, then the rest row by row (upstream `places`).
    ///
    /// Computed whatever [`Self::fits`] says, exactly as upstream does, so a
    /// caller can look at what a broken template would place. A size past
    /// [`MAX_FIXED_SIZE`] is not a grid at all (`fits` is `false`), and the
    /// walk stops one place past the bound — the largest such size any caller
    /// has an answer for, and the oracle's own out-of-bounds case — so a
    /// hand-edited template cannot ask for a `2^63`-place walk. Its big cells'
    /// coverage is clamped the same way ([`COVERED_LIMIT`]), so a `rowspan` of
    /// `i64::MAX` costs [`COVERED_LIMIT`] rows, not `2^63`.
    pub fn places(&self) -> Vec<BigCell> {
        let covered = self.covered();
        let mut places = self.big.clone();
        let bound = MAX_FIXED_SIZE + 1;
        for row in 0..self.rows.min(bound) {
            for col in 0..self.cols.min(bound) {
                if !covered.contains(&(row, col)) {
                    places.push([row, col, 1, 1]);
                }
            }
        }
        places
    }

    /// Its big cells as a set, the way [`Self::fits`]'s coverage reads them.
    pub fn big_set(&self) -> BTreeSet<BigCell> {
        self.big.iter().copied().collect()
    }

    /// How many small cells it has: every place its big cells do not cover.
    pub fn small_count(&self) -> usize {
        self.places().len().saturating_sub(self.big.len())
    }
}

/// The built-in templates, in upstream's dict order (upstream
/// `GRID_TEMPLATES`, `params/static.py:244-252`).
///
/// These are six **big-cell presets** — `"1 + 2"`, `"1 + 3"`, `"1 + 5"`,
/// `"1 + 7"`, `"1 + 12"`, `"2 + 8"` — named by how many big cells they have and
/// how many small ones. A plain `2×2` or `3×3` Fixed Grid is not one of them:
/// that is just a size, and the size dialog (`Choose Size…`) makes it.
pub fn grid_templates() -> &'static [(&'static str, GridTemplate)] {
    static TEMPLATES: OnceLock<Vec<(&'static str, GridTemplate)>> = OnceLock::new();

    TEMPLATES.get_or_init(|| {
        vec![
            ("1 + 2", GridTemplate::new(3, 2, vec![[0, 0, 2, 2]])),
            ("1 + 3", GridTemplate::new(4, 3, vec![[0, 0, 3, 3]])),
            ("1 + 5", GridTemplate::new(3, 3, vec![[0, 0, 2, 2]])),
            ("1 + 7", GridTemplate::new(4, 4, vec![[0, 0, 3, 3]])),
            ("1 + 12", GridTemplate::new(4, 4, vec![[1, 1, 2, 2]])),
            (
                "2 + 8",
                GridTemplate::new(4, 4, vec![[0, 0, 2, 2], [0, 2, 2, 2]]),
            ),
        ]
    })
}

/// A built-in template by name.
pub fn built_in(name: &str) -> Option<&'static GridTemplate> {
    grid_templates()
        .iter()
        .find(|(template_name, _)| *template_name == name)
        .map(|(_, template)| template)
}

/// A number as the viewer's language writes it — upstream `count_txt`
/// (`utils/qt.py:95-98`, `QLocale().toString(count)` with the app's `en_US`
/// locale): `40` is `"40"`, `40000` is `"40,000"`, and a negative keeps its
/// sign. The overflow prompt and every capacity line go through this.
pub fn count_txt(count: i64) -> String {
    let sign = if count < 0 { "-" } else { "" };
    let digits = count.unsigned_abs().to_string();
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    format!("{sign}{grouped}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_six_built_ins_are_the_upstream_table() {
        let names: Vec<&str> = grid_templates().iter().map(|(name, _)| *name).collect();
        assert_eq!(
            names,
            vec!["1 + 2", "1 + 3", "1 + 5", "1 + 7", "1 + 12", "2 + 8"]
        );

        let one_plus_five = built_in("1 + 5").expect("1 + 5 is built in");
        assert_eq!(one_plus_five.cols, 3);
        assert_eq!(one_plus_five.rows, 3);
        assert_eq!(one_plus_five.big, vec![[0, 0, 2, 2]]);
        assert_eq!(
            one_plus_five.places(),
            vec![
                [0, 0, 2, 2],
                [0, 2, 1, 1],
                [1, 2, 1, 1],
                [2, 0, 1, 1],
                [2, 1, 1, 1],
                [2, 2, 1, 1],
            ]
        );

        let two_plus_eight = built_in("2 + 8").expect("2 + 8 is built in");
        assert_eq!(two_plus_eight.big, vec![[0, 0, 2, 2], [0, 2, 2, 2]]);
        assert_eq!(two_plus_eight.places().len(), 10);

        // The centred one: a 2x2 cell in the middle of a 4x4 grid.
        let one_plus_twelve = built_in("1 + 12").expect("1 + 12 is built in");
        assert_eq!(one_plus_twelve.big, vec![[1, 1, 2, 2]]);
        assert_eq!(one_plus_twelve.places()[0], [1, 1, 2, 2]);
        assert_eq!(one_plus_twelve.places().len(), 13);

        for (_, template) in grid_templates() {
            assert!(template.fits(), "{template:?} should fit");
        }
    }

    #[test]
    fn a_template_out_of_the_bounds_is_not_a_grid() {
        assert!(GridTemplate::new(1, 1, vec![]).fits());
        assert!(!GridTemplate::new(0, 1, vec![]).fits());
        assert!(!GridTemplate::new(1, 0, vec![]).fits());
        assert!(!GridTemplate::new(-1, 1, vec![]).fits());
        assert!(!GridTemplate::new(1, 101, vec![]).fits());
        assert!(!GridTemplate::new(101, 1, vec![]).fits());
        assert!(GridTemplate::new(100, 100, vec![]).fits());
        // Outside the grid, over another, a bad span, a bad place.
        assert!(!GridTemplate::new(2, 2, vec![[1, 1, 2, 2]]).fits());
        assert!(!GridTemplate::new(2, 2, vec![[0, 0, 2, 2], [1, 1, 1, 1]]).fits());
        assert!(!GridTemplate::new(3, 3, vec![[0, 0, 0, 1]]).fits());
        assert!(!GridTemplate::new(3, 3, vec![[0, 0, 1, 0]]).fits());
        assert!(!GridTemplate::new(3, 3, vec![[-1, 0, 1, 1]]).fits());
        assert!(!GridTemplate::new(3, 3, vec![[0, -1, 1, 1]]).fits());
    }

    #[test]
    fn a_size_one_past_the_bound_still_places_the_way_upstream_does() {
        // The oracle's own out-of-bounds case: 101 x 2 has 202 places.
        assert_eq!(GridTemplate::new(101, 2, vec![]).places().len(), 202);
        assert_eq!(GridTemplate::new(2, 101, vec![]).places().len(), 202);
        // And an absurd size cannot walk for ever.
        assert_eq!(
            GridTemplate::new(i64::MAX, i64::MAX, vec![]).places().len(),
            101 * 101
        );
    }

    #[test]
    fn places_are_the_big_cells_then_the_rest_row_by_row() {
        // Even a template that does not fit places what it covers.
        let broken = GridTemplate::new(3, 3, vec![[0, 0, 2, 2], [1, 1, 1, 1]]);
        assert!(!broken.fits());
        let places = broken.places();
        assert_eq!(places[0], [0, 0, 2, 2]);
        assert_eq!(places[1], [1, 1, 1, 1]);
        assert!(places.contains(&[0, 2, 1, 1]));
        // (1, 1) is not repeated, even though the second big cell sits on it.
        assert_eq!(
            places.iter().filter(|place| **place == [1, 1, 1, 1]).count(),
            1
        );
    }

    #[test]
    fn a_hostile_big_cell_is_no_grid_and_walks_nothing_for_ever() {
        let started = std::time::Instant::now();

        // Repro 1: `row + rowspan` past `i64::MAX` used to overflow in debug.
        let overflowing = GridTemplate::new(3, 3, vec![[i64::MAX, 0, 1, 1]]);
        assert!(!overflowing.fits());
        // The place is past every coordinate a caller can ask about: nothing
        // is covered, so the nine small places are still offered.
        assert_eq!(overflowing.places().len(), 10);

        // Repro 2: a span of `i64::MAX` used to walk towards `2^63` places.
        let vast = GridTemplate::new(3, 3, vec![[0, 0, i64::MAX, 1]]);
        assert!(!vast.fits());
        let places = vast.places();
        // The first column is covered, the other six places are not.
        assert_eq!(places.len(), 7);
        assert_eq!(places[0], [0, 0, i64::MAX, 1]);
        assert!(places.contains(&[0, 1, 1, 1]));
        assert!(places.contains(&[2, 2, 1, 1]));
        assert_eq!(vast.small_count(), 6);

        // Extreme negatives underflowed the same addition and cast a negative
        // walk bound into a huge one.
        let underflowing = GridTemplate::new(i64::MIN, i64::MIN, vec![[i64::MIN, i64::MIN, 1, 1]]);
        assert!(!underflowing.fits());
        assert_eq!(underflowing.places(), vec![[i64::MIN, i64::MIN, 1, 1]]);

        // A size of `i64::MAX` is not a grid, and its places are still the
        // bound's, not `i64::MAX` times anything.
        let boundless = GridTemplate::new(i64::MAX, i64::MAX, vec![]);
        assert!(!boundless.fits());
        assert_eq!(
            boundless.places().len(),
            (MAX_FIXED_SIZE as usize + 1) * (MAX_FIXED_SIZE as usize + 1)
        );

        // A negative span covers nothing, as an empty `range` does upstream.
        let backwards = GridTemplate::new(3, 3, vec![[0, 0, -1, i64::MAX]]);
        assert!(!backwards.fits());
        assert_eq!(backwards.places().len(), 10);

        // Five hostile templates, one place walk each: no `2^63` walk, and
        // nothing that could be mistaken for one.
        assert!(
            started.elapsed() < std::time::Duration::from_secs(1),
            "a hostile template must not walk for ever: {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn a_clamped_cover_is_still_the_rectangle_upstream_covers() {
        // Every membership any caller can ask about, against upstream's own
        // rectangle walk, over places, spans and sizes on both sides of the
        // bounds. This is the equivalence the clamp rests on.
        for rows in -1..=3 {
            for cols in -1..=3 {
                for row in -2..=2 {
                    for col in -2..=2 {
                        for rowspan in -1..=2 {
                            for colspan in -1..=2 {
                                let template = GridTemplate::new(
                                    cols,
                                    rows,
                                    vec![[row, col, rowspan, colspan]],
                                );
                                let covered = template.covered();
                                for place in 0..=3 {
                                    for other in 0..=3 {
                                        let upstream = (0..rowspan.max(0)).any(|r| {
                                            (0..colspan.max(0))
                                                .any(|c| row + r == place && col + c == other)
                                        });
                                        assert_eq!(
                                            covered.contains(&(place, other)),
                                            upstream,
                                            "{template:?} at ({place}, {other})"
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_count_is_written_as_the_locale_writes_it() {
        assert_eq!(count_txt(0), "0");
        assert_eq!(count_txt(1), "1");
        assert_eq!(count_txt(999), "999");
        assert_eq!(count_txt(1_000), "1,000");
        assert_eq!(count_txt(40_000), "40,000");
        assert_eq!(count_txt(-2), "-2");
        assert_eq!(count_txt(-1_000), "-1,000");
    }

    #[test]
    fn the_steps_are_upstreams() {
        assert_eq!(cell_step("bigger"), Some((1, 1)));
        assert_eq!(cell_step("smaller"), Some((-1, -1)));
        assert_eq!(cell_step("wider"), Some((0, 1)));
        assert_eq!(cell_step("narrower"), Some((0, -1)));
        assert_eq!(cell_step("taller"), Some((1, 0)));
        assert_eq!(cell_step("shorter"), Some((-1, 0)));
        assert_eq!(cell_step("sideways"), None);
    }
}
