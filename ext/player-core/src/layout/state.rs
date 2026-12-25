//! The grid's state machine: everything the grid view needs to draw, and
//! every action the UI may take, without any Qt, mpv or NSH.
//!
//! [`LayoutState`] owns the same state upstream GridPlayer keeps in
//! `GridState` plus the current container size and the videos' shapes, and it
//! answers a [`GridLayoutSnapshot`] — a flat, stable-order list of cells with
//! pixel rectangles, the dividers to hit-test, the notices to show and the
//! Single Mode strip. The [`GridEngine`](crate::layout::engine::GridEngine)
//! module only wraps it for TSX; `cargo test` drives the state machine
//! directly.
//!
//! # Upstream parity
//!
//! - Settings defaults come from `gridplayer/settings.py:151-170, 231, 243-247`
//!   at commit `0d39520`: `grid_mode = auto_rows`, `grid_fit = true`,
//!   `grid_match_shapes = true`, `grid_link = true`, `grid_size = 0`,
//!   `grid_rows = 3`, `grid_cols = 3`, `grid_preallocate = false`,
//!   `grid_line_snap = true`, `drop_action_internal = insert`,
//!   `single_mode_strip = off`, `single_mode_strip_side = auto`,
//!   `single_mode_crop = 20`.
//! - Mode mapping is `gridplayer/player/managers/grid.py:104-111`
//!   (`_flow_mode`): `auto_rows` → Rows, `auto_cols` → Cols, `auto_shapes` →
//!   Shapes, `fixed` → Fixed.
//! - Single Mode is `gridplayer/player/managers/single_mode.py`: entering
//!   keeps the big video and the strip's order, leaving lays the grid out
//!   again; this port additionally snapshots the whole layout on entering and
//!   restores it exactly on leaving, which the issue asks for and which is
//!   what the documented grid state already implies.
//!
//! # Deliberate deviations (documented, tested)
//!
//! - `free` and `mosaic` (Phase 3.1) open as an `auto_cols` grid with a
//!   visible notice; the original `mode` string and every unknown field stay
//!   in the state and are written back unchanged, so saving never loses them.
//! - Fit Shapes (`auto_shapes`) keeps its upstream line choice and justified
//!   tiles, but the hand-set tile sizes and Reorder to Fit that P2.3 adds are
//!   not ported; they stay in the round-trip (`sizes`, `is_reordered`).
//! - A Fixed grid smaller than the video count keeps the videos that do not
//!   fit in `video_order` (with a notice) instead of closing them.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::layout::boxes::{Box, Rect, Weights, python_round};
use crate::layout::drop_zone::{DropZone, indicator_for, zone_at};
use crate::layout::flow::{DEFAULT_SHAPE, FlowLayout, FlowMode};
use crate::layout::grid::{GridCell, GridLayout};
use crate::layout::lines::{GridLines, LINE_REACH, Line, LineDrag, LinesCell, Snap, Target};
use crate::layout::strip::{StripLines, shape_of_strip, strip_layout};
use crate::playlist::enums::{DropAction, GridMode, StripMode, StripSide};

/// The minimum a divider's hit target is thick, in points, centered on the
/// line (issue #10: at least 8 pt, a pointer within `LINE_REACH` of it).
pub const DIVIDER_HIT_THICKNESS: f64 = 8.0;

/// The largest row or column count a layout may have, in either direction.
///
/// A `.gpls` grid state is external input: a hand-edited or hostile file can
/// say `"rows": 100000`, and the Fixed grid's passes iterate `rows × cols`
/// places (`order()`, `empty_positions()`), so an unclamped count would freeze
/// the app on the first snapshot. 64 × 64 is far more than any window can
/// address and is the same bound a hand-set size is kept to
/// ([`LayoutState::set_fixed_rows_cols`]), so every cell's `row + rowspan` and
/// `col + colspan` stays inside the grid.
pub const MAX_GRID_DIMENSION: usize = 64;

/// The largest Auto line size a `.gpls` grid state may carry (upstream's
/// spinbox ends at 1000, `grid.py:1100-1117`), so a file cannot ask the flow
/// layout to consider an enormous line.
pub const MAX_GRID_SIZE: usize = 1000;

/// A pixel rectangle in the layout's container (serialized as
/// `{ x, y, w, h }`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PixelRect {
    /// Left edge in pixels.
    pub x: i64,
    /// Top edge in pixels.
    pub y: i64,
    /// Width in pixels.
    pub w: i64,
    /// Height in pixels.
    pub h: i64,
}

impl From<Rect> for PixelRect {
    fn from(rect: Rect) -> Self {
        Self {
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
        }
    }
}

/// One cell as TSX draws it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CellView {
    /// A stable id for this slot: the video id when it has one, else
    /// `slot-<row>-<col>` (or `held-<video>` for a Fixed Strip's held place).
    pub slot_key: String,
    /// The video in it, `None` for an empty preallocated slot.
    pub video_id: Option<String>,
    /// The row it starts in.
    pub row: usize,
    /// The column it starts in.
    pub col: usize,
    /// How many rows it takes.
    pub rowspan: usize,
    /// How many columns it takes.
    pub colspan: usize,
    /// Its box as `[left, top, right, bottom]` fractions of the container.
    pub box_: [f64; 4],
    /// Its rectangle in the container, in pixels.
    pub rect: PixelRect,
    /// What is drawn over what (a Single Mode big video is above the strip).
    pub z_index: i32,
    /// Whether it is an empty slot waiting for a video.
    pub is_placeholder: bool,
    /// Whether it is one of the Single Mode strip's cells.
    pub is_in_strip: bool,
    /// Whether it is the video shown big in Single Mode.
    pub is_main: bool,
}

/// A divider between cells, as TSX hit-tests and drags it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DividerView {
    /// Whether it is a column divider.
    pub is_column: bool,
    /// Its zero-based internal index (its position is `edges[index + 1]`).
    pub index: usize,
    /// The row (column) whose own lines they are, if any.
    pub own: Option<usize>,
    /// Where the line is, in pixels from the container's left (top).
    pub position_px: i64,
    /// Where the line starts across its cells, in pixels.
    pub span_start_px: i64,
    /// Where the line ends across its cells, in pixels.
    pub span_end_px: i64,
    /// The hit target, in the container's pixels.
    pub hit_rect: PixelRect,
    /// How near the pointer takes the line, in pixels.
    pub reach_px: f64,
    /// A stable id and accessibility label (`col-divider-0`).
    pub label: String,
}

/// A message the layout needs the user to see (an unsupported mode, videos
/// that do not fit a Fixed grid, a grid state this build could not read).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GridNotice {
    /// A stable code: `unsupported_mode`, `fixed_grid_overflow`,
    /// `grid_state_parse_error`.
    pub code: String,
    /// What to show.
    pub message: String,
}

/// Single Mode as TSX draws it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SingleModeView {
    /// Whether Single Mode is on.
    pub active: bool,
    /// The video shown big.
    pub video_id: Option<String>,
    /// `off`, `swap` or `fixed`.
    pub strip_mode: String,
    /// The side setting: `auto`, `right`, `left`, `bottom` or `top`.
    pub strip_side: String,
    /// The side the strip is actually on (`right` for `auto` in a wide
    /// window).
    pub strip_side_effective: String,
    /// The strip's share of the container across it (`None` until moved by
    /// hand, then the layout's default is used).
    pub share: Option<f64>,
    /// Whether a strip is shown.
    pub is_strip: bool,
}

/// How the container is laid out, for TSX and the tests.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GridLayoutSnapshot {
    /// The original mode string (a `free`/`mosaic` file keeps its own).
    pub mode: String,
    /// The mode actually laid out (`auto_shapes` falls back to `auto_cols`
    /// only when the shape pass cannot run).
    pub resolved_mode: String,
    /// Whether the lines fill the container (Fill Gaps).
    pub is_fit: bool,
    /// Whether a row's lines go across all rows (Link Rows).
    pub is_linked: bool,
    /// Whether cells take their videos' shapes.
    pub is_match_shapes: bool,
    /// Whether empty cells are shown and kept.
    pub preallocate: bool,
    /// Whether dividers show while the pointer is near them (upstream
    /// `playlist/show_grid_lines`).
    pub show_grid_lines: bool,
    /// Whether a moved line snaps (upstream `playlist/grid_line_snap`).
    pub grid_line_snap: bool,
    /// What an internal tile drop does: `insert` or `replace` (upstream
    /// `playlist/drop_action_internal`).
    pub drop_action: String,
    /// The Fixed grid's maximum rows.
    pub rows: usize,
    /// The Fixed grid's maximum columns.
    pub cols: usize,
    /// The Auto grid's videos per line (`0` for Auto).
    pub size: usize,
    /// How many videos go in a line now.
    pub line_size: usize,
    /// Whether the lines are columns.
    pub is_columns: bool,
    /// How many videos each line takes.
    pub lines: Vec<usize>,
    /// How many cells the layout shows across and down (cell counts, not
    /// pixels: the pixel boxes always use the container).
    pub displayed_cols: usize,
    /// How many rows the layout shows.
    pub displayed_rows: usize,
    /// The container's width in pixels.
    pub width: u32,
    /// The container's height in pixels.
    pub height: u32,
    /// The cells, in a stable order (never layout order, so a position swap
    /// moves views instead of remaking them).
    pub cells: Vec<CellView>,
    /// The dividers to hit-test and drag.
    pub dividers: Vec<DividerView>,
    /// The notices to show.
    pub notices: Vec<GridNotice>,
    /// Single Mode's state.
    pub single_mode: SingleModeView,
    /// The videos in layout order.
    pub order: Vec<String>,
    /// The videos of the state that no cell shows (a Fixed grid too small
    /// for them).
    pub detached: Vec<String>,
    /// Which drop indicator the last drop zone implies.
    pub drop_indicator: String,
}

/// One thing the UI asks the layout to do (parsed from `GridEngine.apply`'s
/// JSON; the field names are camelCase there).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum LayoutAction {
    /// Change how cells are laid out (`auto_rows`, `auto_cols`,
    /// `auto_shapes`, `fixed`, `free`, `mosaic`).
    SetMode {
        /// The mode name.
        mode: String,
    },
    /// Set the Fixed grid's size.
    SetFixedRowsCols {
        /// The rows.
        rows: usize,
        /// The columns.
        cols: usize,
    },
    /// One more video per line.
    IncreaseGridSize,
    /// One fewer video per line; at one, back to Auto.
    DecreaseGridSize,
    /// Set whether the lines fill the container (Fill Gaps).
    SetFit {
        /// Whether they do.
        is_fit: bool,
    },
    /// Flip Fill Gaps.
    ToggleFit,
    /// Set whether a row's lines go across all rows (Link Rows).
    SetLinked {
        /// Whether they do.
        is_linked: bool,
    },
    /// Make every line even.
    ResetWeights,
    /// Set the columns' weights (sanitized: the next layout falls back to
    /// even shares for a wrong count or a zero/negative entry).
    SetColWeights {
        /// Each column's share.
        weights: Vec<f64>,
    },
    /// Set the rows' weights, sanitized the same way.
    SetRowWeights {
        /// Each row's share.
        weights: Vec<f64>,
    },
    /// Set a row's own weights (its videos' shares), sanitized as above.
    SetLineWeights {
        /// The row index.
        line: usize,
        /// Each video's share in that row.
        weights: Vec<f64>,
    },
    /// Flip whether empty Fixed cells are shown.
    TogglePreallocate,
    /// Take a divider for a drag: remember the layout as it is.
    StartDividerDrag {
        /// Whether it is a column divider.
        is_column: bool,
        /// Its zero-based internal index.
        index: usize,
        /// The row (column) whose own line it is, if any.
        own: Option<usize>,
    },
    /// Move the divider being dragged to a position, in pixels from the
    /// container's edge, snapping when asked.
    MoveDivider {
        /// The position in pixels.
        position_px: f64,
        /// Whether the line snaps to the places it can snap to.
        is_snapping: bool,
    },
    /// Finish a divider drag: the weights stay as they are.
    EndDividerDrag,
    /// Cancel a divider drag: the layout goes back to where it was.
    CancelDividerDrag,
    /// Take the Single Mode strip's edge for a drag.
    StartStripDrag,
    /// Move the strip's edge to a position, in pixels.
    MoveStripDivider {
        /// The position in pixels.
        position_px: f64,
        /// Whether the edge snaps.
        is_snapping: bool,
    },
    /// Finish a strip drag.
    EndStripDrag,
    /// Cancel a strip drag: the share goes back to where it was.
    CancelStripDrag,
    /// A tile dragged onto another tile (or onto an empty slot by position).
    DropTile {
        /// The dragged video.
        src_id: String,
        /// The video it is dropped on, if any.
        dst_id: Option<String>,
        /// The exact slot it is dropped on, for a preallocated empty one.
        row: Option<usize>,
        /// The exact slot's column.
        col: Option<usize>,
        /// Which part of the target it landed on (`before`, `center`, ...);
        /// `None` is the target's middle.
        zone: Option<String>,
        /// Whether it replaces the target (else the `drop_action_internal`
        /// setting decides).
        is_replace: Option<bool>,
    },
    /// Files dropped from outside: their new videos go into cells.
    DropFiles {
        /// The new videos' ids, in drop order.
        video_ids: Vec<String>,
        /// The video it is dropped on, if any.
        dst_id: Option<String>,
        /// The exact slot's row, for a preallocated empty one.
        row: Option<usize>,
        /// The exact slot's column.
        col: Option<usize>,
        /// Which part of the target it landed on.
        zone: Option<String>,
    },
    /// A video's cell or tile is removed (its video no longer exists).
    RemoveVideo {
        /// The video.
        video_id: String,
    },
    /// Put a video in Single Mode.
    EnterSingleMode {
        /// The video shown big.
        video_id: String,
    },
    /// Leave Single Mode, restoring the layout exactly.
    ExitSingleMode,
    /// Enter Single Mode for a video, or leave it when already on.
    ToggleSingleMode {
        /// The video shown big, when entering.
        video_id: Option<String>,
    },
    /// Show one of the strip's videos big (a double click on it).
    ShowBig {
        /// The video to show big.
        video_id: String,
    },
    /// Set the strip's mode (`off`, `swap`, `fixed`).
    SetStripMode {
        /// The mode.
        mode: String,
    },
    /// Set the side the strip goes on.
    SetStripSide {
        /// `auto`, `right`, `left`, `bottom` or `top`.
        side: String,
    },
    /// Set the strip's share of the container across it (`null` for the
    /// layout's own default).
    SetStripShare {
        /// The share (`0..1`).
        share: Option<f64>,
    },
    /// The container's size changed (from `onLayout`).
    SetContainerSize {
        /// Its width in points.
        width: u32,
        /// Its height in points.
        height: u32,
    },
    /// A video's picture shape became known (width / height).
    SetShape {
        /// The video.
        video_id: String,
        /// Its shape; `null` forgets it.
        ratio: Option<f64>,
    },
    /// The videos there are, in order: add the missing, drop the gone.
    SetVideos {
        /// Every video's id.
        video_ids: Vec<String>,
    },
    /// The layout's settings, as a `.gpls` grid state would carry them.
    SetSettings {
        /// The JSON of a partial settings object (`gridLineSnap`,
        /// `dropActionInternal`, `stripMode`, `stripSide`).
        settings_json: String,
    },
}

/// What an action did.
#[derive(Debug, Clone, PartialEq)]
pub struct ActionOutcome {
    /// Whether the snapshot changed.
    pub changed: bool,
}

/// The layout fields Single Mode saves and restores exactly.
#[derive(Debug, Clone, PartialEq)]
struct LayoutFields {
    mode: String,
    resolved_mode: GridMode,
    rows: usize,
    cols: usize,
    size: usize,
    is_fit: bool,
    is_linked: bool,
    preallocate: bool,
    is_match_shapes: bool,
    col_weights: Vec<f64>,
    row_weights: Vec<f64>,
    line_weights: Vec<Vec<f64>>,
    cells: Vec<GridCell>,
    video_order: Vec<String>,
    strip_share: Option<f64>,
}

/// A divider being dragged.
#[derive(Debug, Clone)]
struct DividerDrag {
    before: Weights,
    drag: LineDrag,
}

/// The strip's edge being dragged.
#[derive(Debug, Clone)]
struct StripDrag {
    lines: StripLines,
    before: Option<f64>,
    snap: Snap,
    targets: Vec<Target>,
}

/// Single Mode's own state.
#[derive(Debug, Clone)]
struct SingleState {
    main: String,
    /// The strip's order; in the Fixed Strip it includes the big video.
    strip: Vec<String>,
    saved: LayoutFields,
}

/// The whole grid's pure state: what is laid out, and how.
#[derive(Debug, Clone)]
pub struct LayoutState {
    /// The original mode string, kept exactly for the round-trip.
    pub mode: String,
    resolved_mode: GridMode,
    /// The Fixed grid's maximum rows.
    pub rows: usize,
    /// The Fixed grid's maximum columns.
    pub cols: usize,
    /// Videos per line in Auto (`0` for Auto).
    pub size: usize,
    /// Whether the lines fill the container.
    pub is_fit: bool,
    /// Whether a row's lines go across all rows.
    pub is_linked: bool,
    /// Whether empty Fixed cells are shown.
    pub preallocate: bool,
    /// Whether cells take their videos' shapes.
    pub is_match_shapes: bool,
    /// Each column's share of the width.
    pub col_weights: Vec<f64>,
    /// Each row's share of the height.
    pub row_weights: Vec<f64>,
    /// A row's own weights.
    pub line_weights: Vec<Vec<f64>>,
    /// The Fixed grid's cells.
    pub cells: Vec<GridCell>,
    /// The Auto grid's order.
    pub video_order: Vec<String>,
    /// The container's width in pixels.
    pub width: u32,
    /// The container's height in pixels.
    pub height: u32,
    /// The videos' shapes (`width / height`), by id.
    pub shapes: BTreeMap<String, f64>,
    /// Whether a moved line snaps (upstream `playlist/grid_line_snap`).
    pub grid_line_snap: bool,
    /// What an internal drop does by default (`insert` or `replace`).
    pub drop_action_internal: DropAction,
    /// The Single Mode strip's mode (`off`, `swap`, `fixed`).
    pub strip_mode: StripMode,
    /// Which side the strip goes on.
    pub strip_side: StripSide,
    /// How much of the shown-big video may be cut, in percent (P2.x uses it;
    /// kept for the round-trip).
    pub single_mode_crop: i64,
    /// The strip's share of the window, when moved by hand.
    pub strip_share: Option<f64>,
    /// Whether dividers show while the pointer is near them.
    pub show_grid_lines: bool,
    /// Keys of the grid state this build does not model, kept for the
    /// round-trip.
    extra: serde_json::Map<String, serde_json::Value>,
    /// The `.gpls` grid state exactly as it was read, when this build could
    /// not parse it: [`Self::to_grid_state_json`] hands it back byte for byte,
    /// so saving never overwrites a file this build does not understand.
    /// Cleared by the first explicit layout edit that succeeds.
    original_raw_json: Option<String>,
    /// Why the raw grid state could not be read, shown as a snapshot notice
    /// while `original_raw_json` is kept.
    load_error: Option<String>,
    single: Option<SingleState>,
    divider_drag: Option<DividerDrag>,
    strip_drag: Option<StripDrag>,
    /// The last drop's indicator (`none` until a drop happens).
    last_drop_indicator: String,
}

impl Default for LayoutState {
    fn default() -> Self {
        Self::new()
    }
}

impl LayoutState {
    /// A default Auto Rows First grid of 3x3 places and no videos, with the
    /// upstream settings defaults.
    pub fn new() -> Self {
        Self {
            mode: GridMode::AutoRows.as_str().to_owned(),
            resolved_mode: GridMode::AutoRows,
            rows: 3,
            cols: 3,
            size: 0,
            is_fit: true,
            is_linked: true,
            preallocate: false,
            is_match_shapes: true,
            col_weights: Vec::new(),
            row_weights: Vec::new(),
            line_weights: Vec::new(),
            cells: Vec::new(),
            video_order: Vec::new(),
            width: 1280,
            height: 720,
            shapes: BTreeMap::new(),
            grid_line_snap: true,
            drop_action_internal: DropAction::Insert,
            strip_mode: StripMode::Off,
            strip_side: StripSide::Auto,
            single_mode_crop: 20,
            strip_share: None,
            show_grid_lines: true,
            extra: serde_json::Map::new(),
            original_raw_json: None,
            load_error: None,
            single: None,
            divider_drag: None,
            strip_drag: None,
            last_drop_indicator: "none".to_owned(),
        }
    }

    /// A state loaded from a `.gpls` `grid_state` JSON object (any missing
    /// key takes its upstream default; unknown keys are kept).
    ///
    /// Every value read is type-checked and bounded: a wrong type, a
    /// dimension past [`MAX_GRID_DIMENSION`], a cell outside the grid or an
    /// enormous span is a malformed file, not something the layout should try
    /// to draw. Errors are the caller's to preserve (see
    /// [`Self::with_load_error`]).
    pub fn from_grid_state_json(text: Option<&str>) -> Result<Self, String> {
        let mut state = Self::new();
        let Some(text) = text.map(str::trim).filter(|text| !text.is_empty()) else {
            return Ok(state);
        };
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|error| format!("grid state: {error}"))?;
        let serde_json::Value::Object(object) = value else {
            return Err("grid state: the value is not an object".to_owned());
        };

        for (key, value) in object {
            match key.as_str() {
                "mode" => state.mode = string_of(&key, &value)?.to_owned(),
                "is_fit" => state.is_fit = bool_of(&key, &value)?,
                "is_match_shapes" => state.is_match_shapes = bool_of(&key, &value)?,
                "is_linked" => state.is_linked = bool_of(&key, &value)?,
                "is_reordered" => {
                    state.extra.insert(key.clone(), value);
                    continue;
                }
                "size" => {
                    // `0` is Auto, so this count's floor is zero, not one.
                    state.size = bounded_of(&key, &value, 0, MAX_GRID_SIZE)?;
                }
                "rows" => state.rows = dimension_of(&key, &value, MAX_GRID_DIMENSION)?,
                "cols" => state.cols = dimension_of(&key, &value, MAX_GRID_DIMENSION)?,
                "preallocate" => state.preallocate = bool_of(&key, &value)?,
                "video_order" => state.video_order = strings_of(&key, &value)?,
                "cells" => {
                    state.cells = array_of(&key, &value)?
                        .iter()
                        .map(cell_from_json)
                        .collect::<Result<Vec<_>, _>>()?;
                }
                "col_weights" => state.col_weights = numbers(&value),
                "row_weights" => state.row_weights = numbers(&value),
                "line_weights" => {
                    state.line_weights = array_of(&key, &value)?
                        .iter()
                        .map(|line| {
                            line.as_array()
                                .map(|line| numbers(&serde_json::Value::Array(line.clone())))
                                .ok_or_else(|| format!("grid state: a '{key}' line is not an array"))
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                }
                "strip_share" => {
                    state.strip_share = match value {
                        serde_json::Value::Null => None,
                        value => Some(number_of(&key, &value)?).filter(|v| v.is_finite()),
                    }
                }
                _ => {
                    // `crop`, `tile_resize`, `tile_crop`, `sizes`, `tiles`,
                    // `page_shape` and anything a newer GridPlayer wrote.
                    state.extra.insert(key, value);
                }
            }
        }

        state.resolved_mode = resolve_mode(&state.mode);
        state.clamp_cells();
        if state.video_order.is_empty() {
            state.video_order = state.cells.iter().map(|cell| cell.video_id.clone()).collect();
        }
        Ok(state)
    }

    /// A default layout that remembers a `.gpls` grid state it could not
    /// parse.
    ///
    /// The raw text is kept so [`Self::to_grid_state_json`] can answer it back
    /// byte for byte (a save must never write this build's defaults over a file
    /// it did not understand), and the snapshot carries a
    /// `grid_state_parse_error` notice so the user knows the layout fell back.
    /// The first explicit layout edit that succeeds drops both.
    pub fn with_load_error(raw: String, error: String) -> Self {
        let mut state = Self::new();
        state.original_raw_json = Some(raw);
        state.load_error = Some(error);
        state
    }

    /// The parse error a preserved grid state had, if one is still preserved.
    pub fn load_error(&self) -> Option<&str> {
        self.load_error.as_deref()
    }

    /// Cut every cell to the grid, exactly as [`GridLayout::resize`] does: a
    /// cell that starts outside is dropped, and a span is cut to the places
    /// left after its start. This makes `row + rowspan <= rows` and
    /// `col + colspan <= cols` true for every cell that reaches the layout,
    /// so no pass can be made to iterate a span from a hostile file.
    fn clamp_cells(&mut self) {
        let (rows, cols) = (self.rows, self.cols);
        self.cells = self
            .cells
            .iter()
            .filter(|cell| cell.row < rows && cell.col < cols)
            .map(|cell| {
                let mut cell = cell.clone();
                cell.rowspan = cell.rowspan.clamp(1, rows - cell.row);
                cell.colspan = cell.colspan.clamp(1, cols - cell.col);
                cell
            })
            .collect();
    }

    /// The state as a `.gpls` `grid_state` JSON object, unknown fields and the
    /// original mode string included.
    ///
    /// When a grid state could not be parsed, this is the original text exactly
    /// as it was read (see [`Self::with_load_error`]): a save must not replace
    /// a file this build did not understand with its own defaults.
    pub fn to_grid_state_json(&self) -> String {
        if let Some(raw) = &self.original_raw_json {
            return raw.clone();
        }
        let mut object = serde_json::Map::new();
        if let Some(extra) = self.extra.get("crop").cloned() {
            object.insert("crop".to_owned(), extra);
        }
        object.insert("mode".to_owned(), serde_json::Value::String(self.mode.clone()));
        object.insert("is_fit".to_owned(), self.is_fit.into());
        object.insert(
            "is_match_shapes".to_owned(),
            self.is_match_shapes.into(),
        );
        object.insert("is_linked".to_owned(), self.is_linked.into());
        object.insert("size".to_owned(), (self.size as u64).into());
        object.insert("rows".to_owned(), (self.rows as u64).into());
        object.insert("cols".to_owned(), (self.cols as u64).into());
        object.insert("preallocate".to_owned(), self.preallocate.into());
        object.insert(
            "cells".to_owned(),
            serde_json::Value::Array(
                self.cells
                    .iter()
                    .map(|cell| {
                        serde_json::json!({
                            "video_id": cell.video_id,
                            "row": cell.row,
                            "col": cell.col,
                            "rowspan": cell.rowspan,
                            "colspan": cell.colspan,
                        })
                    })
                    .collect(),
            ),
        );
        object.insert(
            "video_order".to_owned(),
            serde_json::Value::Array(
                self.video_order
                    .iter()
                    .map(|id| serde_json::Value::String(id.clone()))
                    .collect(),
            ),
        );
        object.insert(
            "col_weights".to_owned(),
            serde_json::Value::Array(self.col_weights.iter().map(|v| (*v).into()).collect()),
        );
        object.insert(
            "row_weights".to_owned(),
            serde_json::Value::Array(self.row_weights.iter().map(|v| (*v).into()).collect()),
        );
        object.insert(
            "line_weights".to_owned(),
            serde_json::Value::Array(
                self.line_weights
                    .iter()
                    .map(|line| {
                        serde_json::Value::Array(line.iter().map(|v| (*v).into()).collect())
                    })
                    .collect(),
            ),
        );
        if let Some(share) = self.strip_share {
            object.insert("strip_share".to_owned(), share.into());
        }
        // Everything else the state carried, unchanged.
        for (key, value) in &self.extra {
            if key == "crop" || object.contains_key(key) {
                continue;
            }
            object.insert(key.clone(), value.clone());
        }
        serde_json::Value::Object(object).to_string()
    }

    /// The `.gpls` JSON with the original `mode` string the file had, even for
    /// a mode this build lays out differently.
    pub fn original_mode(&self) -> &str {
        &self.mode
    }

    /// The container's size.
    pub fn container(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The layout's weights.
    pub fn weights(&self) -> Weights {
        Weights {
            cols: self.col_weights.clone(),
            rows: self.row_weights.clone(),
            lines: self.line_weights.clone(),
        }
    }

    /// The weights, as a `.gpls` grid state keeps them.
    pub fn set_weights(&mut self, weights: Weights) {
        self.col_weights = weights.cols;
        self.row_weights = weights.rows;
        self.line_weights = weights.lines;
    }

    /// The videos in layout order.
    pub fn order(&self) -> Vec<String> {
        match self.resolved_mode {
            GridMode::Fixed => {
                let grid = self.fixed_layout();
                grid.order()
            }
            _ => self.video_order.clone(),
        }
    }

    /// Whether Single Mode is on.
    pub fn is_single_mode(&self) -> bool {
        self.single.is_some()
    }

    /// The video shown big in Single Mode.
    pub fn single_mode_video(&self) -> Option<&str> {
        self.single.as_ref().map(|single| single.main.as_str())
    }

    /// The videos that no cell shows.
    pub fn detached(&self) -> Vec<String> {
        if self.resolved_mode != GridMode::Fixed || self.single.is_some() {
            return Vec::new();
        }
        let grid = self.fixed_layout();
        self.video_order
            .iter()
            .filter(|id| !grid.contains(id))
            .cloned()
            .collect()
    }

    /// A video's shape, defaulting to [`DEFAULT_SHAPE`].
    pub fn shape_of(&self, video_id: &str) -> f64 {
        self.shapes.get(video_id).copied().unwrap_or(DEFAULT_SHAPE)
    }

    /// The notices the layout needs the user to see.
    pub fn notices(&self) -> Vec<GridNotice> {
        let mut notices = Vec::new();
        if let Some(error) = &self.load_error {
            notices.push(GridNotice {
                code: "grid_state_parse_error".to_owned(),
                message: format!(
                    "The saved grid layout could not be read ({error}); it is kept as it is when saved"
                ),
            });
        }
        match GridMode::parse(&self.mode) {
            Some(GridMode::Free | GridMode::Mosaic) => notices.push(GridNotice {
                code: "unsupported_mode".to_owned(),
                message: format!(
                    "Layout mode '{}' opens as grid in this version; full layout comes in a later release",
                    self.mode
                ),
            }),
            None => notices.push(GridNotice {
                code: "unsupported_mode".to_owned(),
                message: format!(
                    "Unknown layout mode '{}' opens as grid; it is kept as it is when saved",
                    self.mode
                ),
            }),
            _ => {}
        }
        let detached = self.detached();
        if !detached.is_empty() {
            notices.push(GridNotice {
                code: "fixed_grid_overflow".to_owned(),
                message: format!(
                    "{} video(s) do not fit this fixed grid; they are kept and shown in Auto mode",
                    detached.len()
                ),
            });
        }
        notices
    }

    fn flow_layout(&self) -> FlowLayout {
        let mut flow = FlowLayout::with_ids(flow_mode(self.resolved_mode), self.video_order.clone());
        flow.size = self.size as i64;
        flow.is_fit = self.is_fit;
        flow.is_match_shapes = self.is_match_shapes;
        flow.is_linked = self.is_linked;
        flow
    }

    fn fixed_layout(&self) -> GridLayout {
        GridLayout::new(self.rows, self.cols, self.preallocate, self.cells.clone())
    }

    /// The grid lines to hit-test and drag, or `None` when there are none
    /// (Single Mode, Fit Shapes, Free Tiles, one cell).
    fn grid_lines(&self) -> Option<GridLines> {
        if self.single.is_some() || self.resolved_mode == GridMode::AutoShapes {
            return None;
        }
        if self.resolved_mode == GridMode::Free || self.resolved_mode == GridMode::Mosaic {
            return None;
        }
        if self.videos().is_empty() && !(self.resolved_mode == GridMode::Fixed && self.preallocate)
        {
            return None;
        }

        let weights = self.weights();
        let (cells, cols, rows, own, is_columns) = match self.resolved_mode {
            GridMode::Fixed => {
                let grid = self.fixed_layout();
                let (cols, rows) = grid.displayed_size();
                let boxes: Vec<(String, Box)> = grid
                    .boxes(&weights)
                    .into_iter()
                    .map(|(cell, box_)| (cell.video_id, box_))
                    .collect();
                (boxes, cols, rows, BTreeMap::new(), false)
            }
            _ => {
                let mut flow = self.flow_layout();
                flow.fit_to(self.width, self.height, &self.shapes);
                let boxes = flow.boxes(&weights);
                let (cols, rows) = flow.displayed_size();
                (boxes, cols, rows, flow.own_lines(), flow.is_columns())
            }
        };
        if (cols <= 1 && rows <= 1) || cells.is_empty() {
            return None;
        }

        let lines_cells: Vec<LinesCell> = cells
            .into_iter()
            .map(|(video_id, box_)| LinesCell::new(box_, self.shapes.get(&video_id).copied()))
            .collect();
        Some(GridLines::new(
            &lines_cells,
            cols,
            rows,
            &weights,
            self.width,
            self.height,
            &own,
            is_columns,
        ))
    }

    /// The videos the cells hold, in layout order.
    fn videos(&self) -> Vec<String> {
        self.order()
    }

    /// The whole snapshot TSX draws.
    pub fn snapshot(&self) -> GridLayoutSnapshot {
        if let Some(single) = &self.single {
            return self.single_snapshot(single);
        }
        self.grid_snapshot()
    }

    fn grid_snapshot(&self) -> GridLayoutSnapshot {
        let weights = self.weights();
        let mut cells: Vec<CellView> = Vec::new();
        let (displayed_cols, displayed_rows, line_size, is_columns, lines, order) =
            match self.resolved_mode {
                GridMode::Fixed => {
                    let grid = self.fixed_layout();
                    let (cols, rows) = grid.displayed_size();
                    for (cell, box_) in grid.boxes(&weights) {
                        cells.push(cell_view(
                            cell.video_id.clone(),
                            Some(cell.video_id.clone()),
                            cell.row,
                            cell.col,
                            cell.rowspan,
                            cell.colspan,
                            box_,
                            self,
                            0,
                            false,
                            false,
                            false,
                        ));
                    }
                    if grid.shows_every_cell() {
                        for (row, col) in grid.empty_positions() {
                            let box_ = crate::layout::boxes::grid_box(
                                row, col, rows, cols, 1, 1, &weights,
                            );
                            cells.push(cell_view(
                                format!("slot-{row}-{col}"),
                                None,
                                row,
                                col,
                                1,
                                1,
                                box_,
                                self,
                                0,
                                true,
                                false,
                                false,
                            ));
                        }
                    }
                    let order = grid.order();
                    // A Fixed grid reads as rows of `cols` places each.
                    (cols, rows, cols, false, vec![cols; rows], order)
                }
                mode => {
                    let mut flow = self.flow_layout();
                    flow.fit_to(self.width, self.height, &self.shapes);
                    let boxes = flow.boxes(&weights);
                    let line_size = flow.line_size();
                    let lines = flow.lines();
                    for (video_id, box_) in &boxes {
                        let (row, col) = flow
                            .position_of(video_id)
                            .unwrap_or((0, 0));
                        cells.push(cell_view(
                            video_id.clone(),
                            Some(video_id.clone()),
                            row,
                            col,
                            1,
                            1,
                            *box_,
                            self,
                            0,
                            false,
                            false,
                            false,
                        ));
                    }
                    let (cols, rows) = flow.displayed_size();
                    let _ = mode;
                    (
                        cols,
                        rows,
                        line_size,
                        lines.is_columns,
                        lines.lengths,
                        flow.order(),
                    )
                }
            };

        // A stable order: videos by id, then the empty slots row by row, so a
        // position swap moves views instead of remaking them.
        cells.sort_by(|a, b| {
            (a.is_placeholder, &a.slot_key).cmp(&(b.is_placeholder, &b.slot_key))
        });

        let dividers = self
            .grid_lines()
            .map(|lines| dividers_of(&lines))
            .unwrap_or_default();

        GridLayoutSnapshot {
            mode: self.mode.clone(),
            resolved_mode: self.resolved_mode.as_str().to_owned(),
            is_fit: self.is_fit,
            is_linked: self.is_linked,
            is_match_shapes: self.is_match_shapes,
            preallocate: self.preallocate,
            show_grid_lines: self.show_grid_lines,
            grid_line_snap: self.grid_line_snap,
            drop_action: self.drop_action_internal.as_str().to_owned(),
            rows: self.rows,
            cols: self.cols,
            size: self.size,
            line_size,
            is_columns: match self.resolved_mode {
                GridMode::Fixed => false,
                _ => is_columns,
            },
            lines,
            displayed_cols,
            displayed_rows,
            width: self.width,
            height: self.height,
            cells,
            dividers,
            notices: self.notices(),
            single_mode: SingleModeView {
                active: false,
                video_id: None,
                strip_mode: self.strip_mode.as_str().to_owned(),
                strip_side: self.strip_side.as_str().to_owned(),
                strip_side_effective: self.strip_side_effective(),
                share: self.strip_share,
                is_strip: false,
            },
            order,
            detached: self.detached(),
            drop_indicator: self.last_drop_indicator.clone(),
        }
    }

    fn single_snapshot(&self, single: &SingleState) -> GridLayoutSnapshot {
        let mut cells = Vec::new();
        let mut order = vec![single.main.clone()];
        order.extend(
            single
                .strip
                .iter()
                .filter(|id| **id != single.main)
                .cloned(),
        );

        let strip_mode = self.strip_mode;
        if strip_mode == StripMode::Off {
            let box_ = Box::full();
            cells.push(cell_view(
                single.main.clone(),
                Some(single.main.clone()),
                0,
                0,
                1,
                1,
                box_,
                self,
                1,
                false,
                false,
                true,
            ));
        } else {
            let shapes: Vec<f64> = self
                .video_order
                .iter()
                .map(|id| self.shape_of(id))
                .collect();
            let shape = shape_of_strip(&shapes);
            let strip = strip_layout(
                single.strip.len(),
                self.width,
                self.height,
                shape,
                self.strip_share,
                self.strip_side,
            );
            cells.push(cell_view(
                single.main.clone(),
                Some(single.main.clone()),
                0,
                0,
                1,
                1,
                strip.main,
                self,
                1,
                false,
                false,
                true,
            ));
            for (video_id, box_) in single.strip.iter().zip(strip.boxes.iter()) {
                if *video_id == single.main {
                    // The Fixed Strip: the big one's place held.
                    cells.push(cell_view(
                        format!("held-{video_id}"),
                        None,
                        0,
                        0,
                        1,
                        1,
                        *box_,
                        self,
                        0,
                        true,
                        true,
                        false,
                    ));
                } else {
                    cells.push(cell_view(
                        video_id.clone(),
                        Some(video_id.clone()),
                        0,
                        0,
                        1,
                        1,
                        *box_,
                        self,
                        0,
                        false,
                        true,
                        false,
                    ));
                }
            }
        }

        let dividers = if strip_mode == StripMode::Off {
            Vec::new()
        } else {
            self.strip_dividers()
        };

        GridLayoutSnapshot {
            mode: self.mode.clone(),
            resolved_mode: self.resolved_mode.as_str().to_owned(),
            is_fit: self.is_fit,
            is_linked: self.is_linked,
            is_match_shapes: self.is_match_shapes,
            preallocate: self.preallocate,
            show_grid_lines: self.show_grid_lines,
            grid_line_snap: self.grid_line_snap,
            drop_action: self.drop_action_internal.as_str().to_owned(),
            rows: self.rows,
            cols: self.cols,
            size: self.size,
            line_size: 1,
            is_columns: false,
            lines: vec![1],
            displayed_cols: 1,
            displayed_rows: 1,
            width: self.width,
            height: self.height,
            cells,
            dividers,
            notices: self.notices(),
            single_mode: SingleModeView {
                active: true,
                video_id: Some(single.main.clone()),
                strip_mode: strip_mode.as_str().to_owned(),
                strip_side: self.strip_side.as_str().to_owned(),
                strip_side_effective: self.strip_side_effective(),
                share: self.strip_share,
                is_strip: strip_mode != StripMode::Off && single.strip.len() > 1,
            },
            order,
            detached: Vec::new(),
            drop_indicator: self.last_drop_indicator.clone(),
        }
    }

    fn strip_lines(&self) -> Option<StripLines> {
        let single = self.single.as_ref()?;
        if self.strip_mode == StripMode::Off {
            return None;
        }
        let shapes: Vec<f64> = self
            .video_order
            .iter()
            .map(|id| self.shape_of(id))
            .collect();
        Some(StripLines::new(
            single.strip.len(),
            self.width,
            self.height,
            shape_of_strip(&shapes),
            Some(self.shape_of(&single.main)),
            self.strip_share,
            self.strip_side,
        ))
    }

    fn strip_dividers(&self) -> Vec<DividerView> {
        let Some(lines) = self.strip_lines() else {
            return Vec::new();
        };
        let line = lines.line();
        let position = lines.position(line, None);
        let (start, end) = lines.span(line);
        let (hit, thickness) = divider_hit(line, position, start, end);
        let _ = thickness;
        vec![DividerView {
            is_column: line.is_column,
            index: line.index,
            own: line.own,
            position_px: position,
            span_start_px: start,
            span_end_px: end,
            hit_rect: hit,
            reach_px: LINE_REACH,
            label: strip_divider_label(lines.strip().is_side),
        }]
    }

    fn strip_side_effective(&self) -> String {
        let (is_side, is_before) =
            crate::layout::strip::strip_place(self.strip_side, self.width, self.height);
        match (is_side, is_before) {
            (true, false) => "right",
            (true, true) => "left",
            (false, false) => "bottom",
            (false, true) => "top",
        }
        .to_owned()
    }

    /// Apply an action, and say whether the snapshot changed.
    ///
    /// A layout edit that succeeds clears any grid state this build could not
    /// parse (see [`Self::with_load_error`]): from that point the intent is
    /// this build's layout, so `stateJson` writes that. An action that answers
    /// an error changes nothing, the preserved text included.
    pub fn apply(&mut self, action: &LayoutAction) -> Result<ActionOutcome, String> {
        let before = self.snapshot();
        self.apply_inner(action)?;
        if self.original_raw_json.is_some() && is_layout_edit(action) {
            self.original_raw_json = None;
            self.load_error = None;
        }
        let after = self.snapshot();
        Ok(ActionOutcome {
            changed: changed(&before, &after),
        })
    }

    fn apply_inner(&mut self, action: &LayoutAction) -> Result<(), String> {
        match action {
            LayoutAction::SetMode { mode } => self.set_mode(mode),
            LayoutAction::SetFixedRowsCols { rows, cols } => {
                self.set_fixed_rows_cols(*rows, *cols)
            }
            LayoutAction::IncreaseGridSize => self.increase_grid_size(),
            LayoutAction::DecreaseGridSize => self.decrease_grid_size(),
            LayoutAction::SetFit { is_fit } => {
                self.is_fit = *is_fit;
                Ok(())
            }
            LayoutAction::ToggleFit => {
                self.is_fit = !self.is_fit;
                Ok(())
            }
            LayoutAction::SetLinked { is_linked } => self.set_linked(*is_linked),
            LayoutAction::ResetWeights => {
                self.set_weights(Weights::even());
                Ok(())
            }
            LayoutAction::SetColWeights { weights } => {
                self.set_col_weights(weights.clone());
                Ok(())
            }
            LayoutAction::SetRowWeights { weights } => {
                self.set_row_weights(weights.clone());
                Ok(())
            }
            LayoutAction::SetLineWeights { line, weights } => {
                self.set_line_weights(*line, weights)
            }
            LayoutAction::TogglePreallocate => {
                if self.resolved_mode != GridMode::Fixed {
                    return Err("Show All Cells is a fixed grid option".to_owned());
                }
                self.preallocate = !self.preallocate;
                if !self.preallocate {
                    self.cells = compacted(&self.cells, self.rows, self.cols);
                }
                Ok(())
            }
            LayoutAction::StartDividerDrag {
                is_column,
                index,
                own,
            } => {
                // The line must be one of the grid's dividers: `GridLines`
                // indexes `edges[index + 1]` and `edges[index + 2]`, and the
                // action may come from anywhere (`apply` is a public
                // boundary), so an index that is not a line answers an error
                // instead of panicking.
                let Some(lines) = self.grid_lines() else {
                    return Err("there are no divider lines to drag".to_owned());
                };
                let line = Line {
                    is_column: *is_column,
                    index: *index,
                    own: *own,
                };
                if !lines.has_line(line) {
                    return Err(format!("no such divider line: {}", line.key()));
                }
                self.divider_drag = Some(DividerDrag {
                    before: lines.weights(),
                    drag: LineDrag::new(line, &lines),
                });
                Ok(())
            }
            LayoutAction::MoveDivider {
                position_px,
                is_snapping,
            } => self.move_divider(*position_px, *is_snapping),
            LayoutAction::EndDividerDrag => {
                self.divider_drag = None;
                Ok(())
            }
            LayoutAction::CancelDividerDrag => {
                if let Some(drag) = self.divider_drag.take() {
                    self.set_weights(drag.before);
                }
                Ok(())
            }
            LayoutAction::StartStripDrag => {
                if let Some(lines) = self.strip_lines() {
                    let line = lines.line();
                    self.strip_drag = Some(StripDrag {
                        before: self.strip_share,
                        targets: lines.snaps(line),
                        snap: Snap::default(),
                        lines,
                    });
                }
                Ok(())
            }
            LayoutAction::MoveStripDivider {
                position_px,
                is_snapping,
            } => self.move_strip_divider(*position_px, *is_snapping),
            LayoutAction::EndStripDrag => {
                self.strip_drag = None;
                Ok(())
            }
            LayoutAction::CancelStripDrag => {
                if let Some(drag) = self.strip_drag.take() {
                    self.strip_share = drag.before;
                }
                Ok(())
            }
            LayoutAction::DropTile {
                src_id,
                dst_id,
                row,
                col,
                zone,
                is_replace,
            } => self.drop_tile(
                src_id,
                dst_id.as_deref(),
                *row,
                *col,
                zone.as_deref(),
                *is_replace,
            ),
            LayoutAction::DropFiles {
                video_ids,
                dst_id,
                row,
                col,
                zone,
            } => self.drop_files(
                video_ids,
                dst_id.as_deref(),
                *row,
                *col,
                zone.as_deref(),
            ),
            LayoutAction::RemoveVideo { video_id } => {
                self.remove_video(video_id);
                Ok(())
            }
            LayoutAction::EnterSingleMode { video_id } => self.enter_single_mode(video_id),
            LayoutAction::ExitSingleMode => {
                self.exit_single_mode();
                Ok(())
            }
            LayoutAction::ToggleSingleMode { video_id } => self.toggle_single_mode(video_id.clone()),
            LayoutAction::ShowBig { video_id } => {
                self.show_big(video_id);
                Ok(())
            }
            LayoutAction::SetStripMode { mode } => self.set_strip_mode(mode),
            LayoutAction::SetStripSide { side } => self.set_strip_side(side),
            LayoutAction::SetStripShare { share } => {
                self.strip_share = share.map(|value| {
                    value.clamp(
                        crate::layout::strip::STRIP_LEAST,
                        crate::layout::strip::STRIP_MOST,
                    )
                });
                Ok(())
            }
            LayoutAction::SetContainerSize { width, height } => {
                self.width = (*width).max(1);
                self.height = (*height).max(1);
                Ok(())
            }
            LayoutAction::SetShape { video_id, ratio } => {
                match ratio.filter(|ratio| ratio.is_finite() && *ratio > 0.0) {
                    Some(ratio) => {
                        self.shapes.insert(video_id.clone(), ratio);
                    }
                    None => {
                        self.shapes.remove(video_id);
                    }
                }
                Ok(())
            }
            LayoutAction::SetVideos { video_ids } => {
                self.set_videos(video_ids);
                Ok(())
            }
            LayoutAction::SetSettings { settings_json } => self.set_settings(settings_json),
        }
    }

    /// Change the layout mode, keeping its cells when it is Fixed.
    pub fn set_mode(&mut self, mode: &str) -> Result<(), String> {
        let resolved = resolve_mode(mode);
        if self.resolved_mode == GridMode::Fixed && resolved != GridMode::Fixed {
            self.leave_fixed();
        }
        if resolved == GridMode::Fixed && self.resolved_mode != GridMode::Fixed {
            self.enter_fixed();
        }
        self.mode = mode.to_owned();
        self.resolved_mode = resolved;
        Ok(())
    }

    fn enter_fixed(&mut self) {
        let order = self.video_order.clone();
        let capacity = self.rows * self.cols;
        let mut cells = Vec::new();
        for (index, video_id) in order.iter().take(capacity).enumerate() {
            cells.push(GridCell::new(
                video_id.clone(),
                index / self.cols,
                index % self.cols,
            ));
        }
        self.cells = cells;
    }

    fn leave_fixed(&mut self) {
        self.update_order_from_fixed();
        self.cells = Vec::new();
    }

    /// Set the Fixed grid's size, keeping the cells that still fit.
    ///
    /// The size is clamped to `1..=`[`MAX_GRID_DIMENSION`]: the same bound
    /// [`Self::from_grid_state_json`] keeps a file's `rows`/`cols` to, so a
    /// number from an action can never make the grid's passes iterate an
    /// enormous canvas.
    pub fn set_fixed_rows_cols(&mut self, rows: usize, cols: usize) -> Result<(), String> {
        let rows = rows.clamp(1, MAX_GRID_DIMENSION);
        let cols = cols.clamp(1, MAX_GRID_DIMENSION);
        if self.resolved_mode != GridMode::Fixed {
            self.rows = rows;
            self.cols = cols;
            // Switching from Auto to Fixed packs the videos in their order.
            self.set_mode(GridMode::Fixed.as_str())?;
            return Ok(());
        }
        let mut grid = self.fixed_layout();
        grid.resize(rows, cols, None);
        self.rows = grid.max_rows;
        self.cols = grid.max_cols;
        self.cells = grid.cells;
        Ok(())
    }

    /// Set the columns' weights (sanitized: a degenerate list falls back to
    /// even shares).
    pub fn set_col_weights(&mut self, weights: Vec<f64>) {
        self.col_weights = sanitize(weights);
    }

    /// Set the rows' weights, sanitized the same way.
    pub fn set_row_weights(&mut self, weights: Vec<f64>) {
        self.row_weights = sanitize(weights);
    }

    /// Set a row's own weights (its videos' shares).
    ///
    /// `line` must be a row the layout can draw: it is bounded by the current
    /// row count (itself clamped to [`MAX_GRID_DIMENSION`]), because a bigger
    /// index would make [`Weights::with_line`] pad empty lists for rows that
    /// do not exist.
    pub fn set_line_weights(&mut self, line: usize, weights: &[f64]) -> Result<(), String> {
        if line >= self.rows.max(1) || line >= MAX_GRID_DIMENSION {
            return Err(format!("no such row: {line}"));
        }
        let mut our_weights = self.weights();
        our_weights = our_weights.with_line(line, sanitize(weights.to_vec()));
        self.set_weights(our_weights);
        Ok(())
    }

    /// Where a video's Fixed cell starts.
    pub fn position_of_video(&self, video_id: &str) -> Option<(usize, usize)> {
        self.fixed_layout().position_of(video_id)
    }

    /// One more video per line.
    ///
    /// Upstream sets the size with a spinbox (`grid.py:1100-1117`, `0` means
    /// Auto, up to 1000); a step is the app's convenience: from Auto it starts
    /// at the line size the layout chose, and stops at one before going back
    /// to Auto.
    pub fn increase_grid_size(&mut self) -> Result<(), String> {
        if self.resolved_mode == GridMode::Fixed {
            return Err("the fixed grid's size is its rows and columns".to_owned());
        }
        let current = if self.size == 0 {
            self.flow_layout().line_size()
        } else {
            self.size
        };
        self.size = (current + 1).min(1000);
        Ok(())
    }

    /// One fewer video per line; at one, back to Auto.
    pub fn decrease_grid_size(&mut self) -> Result<(), String> {
        if self.resolved_mode == GridMode::Fixed {
            return Err("the fixed grid's size is its rows and columns".to_owned());
        }
        let current = if self.size == 0 {
            self.flow_layout().line_size()
        } else {
            self.size
        };
        self.size = if current <= 1 { 0 } else { current - 1 };
        Ok(())
    }

    /// Link Rows on averages each full row's own weights into one set
    /// (upstream `grid.py:744-751`).
    pub fn set_linked(&mut self, is_linked: bool) -> Result<(), String> {
        if is_linked && !self.is_linked {
            let weights = self.flow_layout().linked(&self.weights());
            self.set_weights(weights);
        }
        self.is_linked = is_linked;
        Ok(())
    }

    fn move_divider(&mut self, position_px: f64, is_snapping: bool) -> Result<(), String> {
        let Some(lines) = self.grid_lines() else {
            return Err("there are no lines to move".to_owned());
        };
        let Some(drag) = self.divider_drag.as_mut() else {
            return Err("no divider is being dragged".to_owned());
        };
        let weights = drag
            .drag
            .moved(&lines, position_px, is_snapping && self.grid_line_snap);
        self.set_weights(weights);
        Ok(())
    }

    fn move_strip_divider(&mut self, position_px: f64, is_snapping: bool) -> Result<(), String> {
        let Some(drag) = &mut self.strip_drag else {
            return Err("the strip's edge is not being dragged".to_owned());
        };
        let position = if is_snapping && self.grid_line_snap {
            drag.snap.apply(position_px, &drag.targets)
        } else {
            drag.snap.let_go();
            position_px
        };
        let weights = drag.lines.moved(drag.lines.line(), position);
        self.strip_share = crate::layout::strip::strip_share(&weights);
        Ok(())
    }

    /// Drop a tile on another tile (or on an empty slot).
    pub fn drop_tile(
        &mut self,
        src_id: &str,
        dst_id: Option<&str>,
        row: Option<usize>,
        col: Option<usize>,
        zone: Option<&str>,
        is_replace: Option<bool>,
    ) -> Result<(), String> {
        if self.single.is_some() {
            return Err("tiles cannot be dragged in single mode".to_owned());
        }
        let zone = match zone {
            Some(name) => Some(DropZone::parse(name).ok_or_else(|| format!("unknown zone {name}"))?),
            None => None,
        };
        let (row, col) = drop_slot(row, col)?;
        let is_replace = is_replace.unwrap_or(self.drop_action_internal == DropAction::Replace);
        match self.resolved_mode {
            GridMode::Fixed => {
                let mut grid = self.fixed_layout();
                grid.drop(
                    &[],
                    row,
                    col,
                    zone,
                    is_replace,
                    Some(src_id),
                    dst_id,
                );
                self.cells = grid.cells;
                self.update_order_from_fixed();
            }
            mode => {
                let mut flow = self.flow_layout();
                flow.drop(
                    &[],
                    row,
                    col,
                    zone,
                    is_replace,
                    Some(src_id),
                    dst_id,
                );
                self.video_order = flow.order();
                self.set_drop_indicator(mode, zone, true, is_replace);
            }
        }
        Ok(())
    }

    /// Drop files from outside: their new videos go into cells.
    pub fn drop_files(
        &mut self,
        video_ids: &[String],
        dst_id: Option<&str>,
        row: Option<usize>,
        col: Option<usize>,
        zone: Option<&str>,
    ) -> Result<(), String> {
        if video_ids.is_empty() {
            return Ok(());
        }
        let zone = match zone {
            Some(name) => Some(DropZone::parse(name).ok_or_else(|| format!("unknown zone {name}"))?),
            None => None,
        };
        let is_replace = self.drop_action_internal == DropAction::Replace;
        let ids: Vec<String> = video_ids.to_vec();
        let (row, col) = drop_slot(row, col)?;

        match self.resolved_mode {
            GridMode::Fixed => {
                let mut grid = self.fixed_layout();
                // On an empty slot, the drop lands in it exactly (upstream
                // `_drop_one_edge`: an empty cell fills, whatever the zone).
                grid.drop(&ids, row, col, zone, is_replace, None, dst_id);
                let placed: BTreeSet<String> = grid.cells.iter().map(|c| c.video_id.clone()).collect();
                for id in &ids {
                    if !placed.contains(id) && !self.video_order.contains(id) {
                        self.video_order.push(id.clone());
                    }
                }
                self.cells = grid.cells;
                self.update_order_from_fixed();
            }
            mode => {
                let mut flow = self.flow_layout();
                for id in &ids {
                    if !flow.ids.contains(id) {
                        flow.ids.push(id.clone());
                    }
                }
                flow.drop(&ids, row, col, zone, is_replace, None, dst_id);
                self.video_order = flow.order();
                self.set_drop_indicator(mode, zone, false, is_replace);
            }
        }
        Ok(())
    }

    fn set_drop_indicator(
        &mut self,
        mode: GridMode,
        zone: Option<DropZone>,
        is_internal: bool,
        is_replace: bool,
    ) {
        self.last_drop_indicator =
            indicator_for(zone, is_internal, mode, is_replace, false)
                .as_str()
                .to_owned();
    }

    fn update_order_from_fixed(&mut self) {
        let grid = self.fixed_layout();
        let cells_order = grid.order();
        let placed: BTreeSet<&String> = cells_order.iter().collect();
        let mut order: Vec<String> = Vec::with_capacity(self.video_order.len());
        for id in &cells_order {
            if !order.contains(id) {
                order.push(id.clone());
            }
        }
        // The videos a too-small grid has no cell for stay known, in their
        // order, so Auto mode brings them back.
        for id in &self.video_order {
            if !placed.contains(id) && !order.contains(id) {
                order.push(id.clone());
            }
        }
        self.video_order = order;
    }

    /// Remove a video (Single Mode leaves, as upstream does when the video
    /// count changes).
    pub fn remove_video(&mut self, video_id: &str) {
        if self.single.is_some() {
            self.exit_single_mode();
        }
        self.video_order.retain(|id| id != video_id);
        self.cells.retain(|cell| cell.video_id != video_id);
        self.shapes.remove(video_id);
    }

    /// Add the videos that are missing, remove the ones that are gone.
    ///
    /// Single Mode leaves first when the video count changes, as upstream's
    /// `set_video_count` does: its saved layout is restored before the change,
    /// so a video that goes away can never come back from the snapshot.
    pub fn set_videos(&mut self, video_ids: &[String]) {
        let live: BTreeSet<&String> = video_ids.iter().collect();
        let count_changed = self.video_order.len() != video_ids.len()
            || self.video_order.iter().any(|id| !live.contains(id))
            || video_ids.iter().any(|id| !self.video_order.contains(id));
        if count_changed && self.single.is_some() {
            self.exit_single_mode();
        }
        self.video_order.retain(|id| live.contains(id));
        self.cells.retain(|cell| live.contains(&cell.video_id));
        for video_id in video_ids {
            if !self.video_order.contains(video_id) {
                self.video_order.push(video_id.clone());
            }
        }
        if self.resolved_mode == GridMode::Fixed {
            let mut grid = self.fixed_layout();
            let missing: Vec<String> = video_ids
                .iter()
                .filter(|id| !grid.contains(id))
                .cloned()
                .collect();
            grid.add(&missing);
            self.cells = grid.cells;
            self.update_order_from_fixed();
        }
    }

    /// Enter Single Mode with a video shown big, saving the layout exactly.
    pub fn enter_single_mode(&mut self, video_id: &str) -> Result<(), String> {
        if self.single.is_some() {
            return self.show_big_checked(video_id);
        }
        let order = self.order();
        if order.len() < 2 || !order.iter().any(|id| id == video_id) {
            return Err("single mode needs a video of a grid of at least two".to_owned());
        }
        let saved = self.fields();
        let strip = match self.strip_mode {
            StripMode::Fixed => order.clone(),
            _ => order
                .iter()
                .filter(|id| *id != video_id)
                .cloned()
                .collect(),
        };
        self.single = Some(SingleState {
            main: video_id.to_owned(),
            strip,
            saved,
        });
        Ok(())
    }

    fn show_big_checked(&mut self, video_id: &str) -> Result<(), String> {
        if !self.order().iter().any(|id| id == video_id) {
            return Err("that video is not in the grid".to_owned());
        }
        self.show_big(video_id);
        Ok(())
    }

    /// Show one of the strip's videos big.
    pub fn show_big(&mut self, video_id: &str) {
        let Some(single) = self.single.as_mut() else {
            return;
        };
        if single.main == video_id {
            return;
        }
        if let Some(index) = single.strip.iter().position(|id| id == video_id) {
            single.strip[index] = single.main.clone();
        }
        single.main = video_id.to_owned();
    }

    /// Leave Single Mode, restoring the layout exactly as it was.
    pub fn exit_single_mode(&mut self) {
        if let Some(single) = self.single.take() {
            self.restore_fields(single.saved);
        }
    }

    /// Enter Single Mode, or leave it when it is on.
    pub fn toggle_single_mode(&mut self, video_id: Option<String>) -> Result<(), String> {
        if self.single.is_some() {
            self.exit_single_mode();
            return Ok(());
        }
        let video_id = video_id
            .or_else(|| self.order().first().cloned())
            .ok_or_else(|| "the grid is empty".to_owned())?;
        self.enter_single_mode(&video_id)
    }

    /// Set the strip's mode.
    pub fn set_strip_mode(&mut self, mode: &str) -> Result<(), String> {
        let parsed =
            StripMode::parse(mode).ok_or_else(|| format!("unknown strip mode {mode}"))?;
        self.strip_mode = parsed;
        if let Some(single) = self.single.as_mut() {
            let main = single.main.clone();
            let order = single.saved.video_order.clone();
            single.strip = match parsed {
                StripMode::Fixed => order,
                _ => {
                    let mut strip: Vec<String> = single
                        .strip
                        .iter()
                        .filter(|id| **id != main)
                        .cloned()
                        .collect();
                    for id in order {
                        if id != main && !strip.contains(&id) {
                            strip.push(id);
                        }
                    }
                    strip
                }
            };
        }
        Ok(())
    }

    /// Set the strip's side.
    pub fn set_strip_side(&mut self, side: &str) -> Result<(), String> {
        self.strip_side =
            StripSide::parse(side).ok_or_else(|| format!("unknown strip side {side}"))?;
        Ok(())
    }

    fn set_settings(&mut self, settings_json: &str) -> Result<(), String> {
        let value: serde_json::Value = serde_json::from_str(settings_json)
            .map_err(|error| format!("settings: {error}"))?;
        let serde_json::Value::Object(object) = value else {
            return Err("settings: the value is not an object".to_owned());
        };
        for (key, value) in object {
            match key.as_str() {
                "gridLineSnap" | "grid_line_snap" => {
                    if let Some(flag) = value.as_bool() {
                        self.grid_line_snap = flag;
                    }
                }
                "showGridLines" | "show_grid_lines" => {
                    if let Some(flag) = value.as_bool() {
                        self.show_grid_lines = flag;
                    }
                }
                "dropActionInternal" | "drop_action_internal" => {
                    if let Some(name) = value.as_str() {
                        self.drop_action_internal = if name == "replace" {
                            DropAction::Replace
                        } else {
                            DropAction::Insert
                        };
                    }
                }
                "stripMode" | "single_mode_strip" => {
                    if let Some(name) = value.as_str() {
                        if let Some(mode) = StripMode::parse(name) {
                            self.strip_mode = mode;
                        }
                    }
                }
                "stripSide" | "single_mode_strip_side" => {
                    if let Some(name) = value.as_str() {
                        if let Some(side) = StripSide::parse(name) {
                            self.strip_side = side;
                        }
                    }
                }
                "singleModeCrop" | "single_mode_crop" => {
                    if let Some(crop) = value.as_i64() {
                        self.single_mode_crop = crop;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn fields(&self) -> LayoutFields {
        LayoutFields {
            mode: self.mode.clone(),
            resolved_mode: self.resolved_mode,
            rows: self.rows,
            cols: self.cols,
            size: self.size,
            is_fit: self.is_fit,
            is_linked: self.is_linked,
            preallocate: self.preallocate,
            is_match_shapes: self.is_match_shapes,
            col_weights: self.col_weights.clone(),
            row_weights: self.row_weights.clone(),
            line_weights: self.line_weights.clone(),
            cells: self.cells.clone(),
            video_order: self.video_order.clone(),
            strip_share: self.strip_share,
        }
    }

    fn restore_fields(&mut self, fields: LayoutFields) {
        self.mode = fields.mode;
        self.resolved_mode = fields.resolved_mode;
        self.rows = fields.rows;
        self.cols = fields.cols;
        self.size = fields.size;
        self.is_fit = fields.is_fit;
        self.is_linked = fields.is_linked;
        self.preallocate = fields.preallocate;
        self.is_match_shapes = fields.is_match_shapes;
        self.col_weights = fields.col_weights;
        self.row_weights = fields.row_weights;
        self.line_weights = fields.line_weights;
        self.cells = fields.cells;
        self.video_order = fields.video_order;
        self.strip_share = fields.strip_share;
    }

    /// The zone a local point falls in, for a cell's rectangle: the pure
    /// drop-zone rule the drag controller uses.
    pub fn zone_at_point(
        &self,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> Option<DropZone> {
        zone_at(x, y, width, height, self.drop_mode())
    }

    /// The mode a drop reads its zones by (upstream `grid_drop_mode`).
    pub fn drop_mode(&self) -> GridMode {
        match self.resolved_mode {
            GridMode::Fixed | GridMode::Free | GridMode::Mosaic => self.resolved_mode,
            GridMode::AutoShapes => {
                if self.flow_layout().is_columns() {
                    GridMode::AutoCols
                } else {
                    GridMode::AutoRows
                }
            }
            mode => mode,
        }
    }
}

/// The dividers to hit-test: one per line of every set of lines.
fn dividers_of(lines: &GridLines) -> Vec<DividerView> {
    let mut dividers = Vec::new();
    for (set, count, is_column) in lines.line_sets() {
        if count < 2 {
            continue;
        }
        let own = match set {
            crate::layout::lines::LineSet::Own(row) => Some(row),
            _ => None,
        };
        for index in 0..count - 1 {
            let line = Line {
                is_column,
                index,
                own,
            };
            let position = lines.position(line, None);
            let (start, end) = lines.span(line);
            let (hit, _thickness) = divider_hit(line, position, start, end);
            dividers.push(DividerView {
                is_column,
                index,
                own,
                position_px: position,
                span_start_px: start,
                span_end_px: end,
                hit_rect: hit,
                reach_px: LINE_REACH,
                label: line.key(),
            });
        }
    }
    dividers
}

fn divider_hit(line: Line, position: i64, start: i64, end: i64) -> (PixelRect, f64) {
    let thickness = DIVIDER_HIT_THICKNESS;
    let half = python_round(thickness / 2.0);
    if line.is_column {
        (
            PixelRect {
                x: position - half,
                y: start,
                w: thickness as i64,
                h: (end - start).max(0),
            },
            thickness,
        )
    } else {
        (
            PixelRect {
                x: start,
                y: position - half,
                w: (end - start).max(0),
                h: thickness as i64,
            },
            thickness,
        )
    }
}

fn strip_divider_label(is_side: bool) -> String {
    if is_side {
        "strip-divider".to_owned()
    } else {
        "strip-divider-horizontal".to_owned()
    }
}

/// The mode a `.gpls` file's `mode` string lays out with. `free` and `mosaic`
/// (Phase 3.1) open as `auto_cols`, with a notice; an unknown string does too.
fn resolve_mode(mode: &str) -> GridMode {
    match GridMode::parse(mode) {
        Some(GridMode::Free | GridMode::Mosaic) | None => GridMode::AutoCols,
        Some(mode) => mode,
    }
}

fn flow_mode(mode: GridMode) -> FlowMode {
    match mode {
        GridMode::AutoCols => FlowMode::Cols,
        GridMode::AutoShapes => FlowMode::Shapes,
        _ => FlowMode::Rows,
    }
}

/// Weights as the UI can set them: finite and above zero, else empty (even).
fn sanitize(weights: Vec<f64>) -> Vec<f64> {
    if weights.is_empty() || weights.iter().any(|w| !w.is_finite() || *w <= 0.0) {
        Vec::new()
    } else {
        weights
    }
}

fn compacted(cells: &[GridCell], rows: usize, cols: usize) -> Vec<GridCell> {
    let mut grid = GridLayout::new(rows, cols, false, cells.to_vec());
    grid.compact_edges();
    grid.cells
}

#[allow(clippy::too_many_arguments)]
fn cell_view(
    slot_key: impl Into<String>,
    video_id: Option<String>,
    row: usize,
    col: usize,
    rowspan: usize,
    colspan: usize,
    box_: Box,
    state: &LayoutState,
    z_index: i32,
    is_placeholder: bool,
    is_in_strip: bool,
    is_main: bool,
) -> CellView {
    let rect = box_.rect(state.width, state.height);
    CellView {
        slot_key: slot_key.into(),
        video_id,
        row,
        col,
        rowspan,
        colspan,
        box_: [box_.left, box_.top, box_.right, box_.bottom],
        rect: rect.into(),
        z_index,
        is_placeholder,
        is_in_strip,
        is_main,
    }
}

/// Whether two snapshots differ, ignoring the sticky drop indicator (which an
/// action may leave behind without changing the layout).
fn changed(before: &GridLayoutSnapshot, after: &GridLayoutSnapshot) -> bool {
    let mut before = before.clone();
    let mut after = after.clone();
    before.drop_indicator = "none".to_owned();
    after.drop_indicator = "none".to_owned();
    before != after
}

/// A named string field, or the error a `.gpls` reader reports (a wrong type
/// is a malformed file, not a value to ignore silently).
fn string_of<'a>(key: &str, value: &'a serde_json::Value) -> Result<&'a str, String> {
    value
        .as_str()
        .ok_or_else(|| format!("grid state: '{key}' is not a string"))
}

/// A named boolean field, or the error a wrong type is.
fn bool_of(key: &str, value: &serde_json::Value) -> Result<bool, String> {
    value
        .as_bool()
        .ok_or_else(|| format!("grid state: '{key}' is not a boolean"))
}

/// A named array field, or the error a wrong type is.
fn array_of<'a>(
    key: &str,
    value: &'a serde_json::Value,
) -> Result<&'a Vec<serde_json::Value>, String> {
    value
        .as_array()
        .ok_or_else(|| format!("grid state: '{key}' is not an array"))
}

/// A named number field, or the error a wrong type is.
fn number_of(key: &str, value: &serde_json::Value) -> Result<f64, String> {
    value
        .as_f64()
        .ok_or_else(|| format!("grid state: '{key}' is not a number"))
}

/// A count from JSON, clamped to `lowest..=highest`.
///
/// Read as a float first: `"rows": 1e30` is a JSON float, and casting it
/// straight to `usize` would saturate; the clamp makes the rule explicit, so a
/// hostile file can never make the layout iterate an unbounded grid.
fn bounded_of(
    key: &str,
    value: &serde_json::Value,
    lowest: usize,
    highest: usize,
) -> Result<usize, String> {
    let number = number_of(key, value)?;
    if !number.is_finite() {
        return Err(format!("grid state: '{key}' is not a finite number"));
    }
    Ok(number.max(lowest as f64).min(highest as f64) as usize)
}

/// A grid dimension from JSON, clamped to `1..=highest` (a grid always has at
/// least one row and one column).
fn dimension_of(key: &str, value: &serde_json::Value, highest: usize) -> Result<usize, String> {
    bounded_of(key, value, 1, highest)
}

/// A cell's start or span from JSON, clamped to `0..=highest` (a negative, a
/// fractional or an enormous number lands at the nearest end of the range).
fn index_of(key: &str, value: &serde_json::Value, highest: usize) -> Result<usize, String> {
    let number = number_of(key, value)?;
    if !number.is_finite() {
        return Err(format!("grid state: '{key}' is not a finite number"));
    }
    Ok(number.max(0.0).min(highest as f64) as usize)
}

/// An optional index field: missing or `null` takes `default`, else
/// [`index_of`]'s clamp.
fn index_or(
    key: &str,
    value: Option<&serde_json::Value>,
    default: usize,
    highest: usize,
) -> Result<usize, String> {
    match value {
        None | Some(serde_json::Value::Null) => Ok(default),
        Some(value) => index_of(key, value, highest),
    }
}

/// The ids of a JSON array, its non-string entries ignored (a file with a
/// number among the ids still opens; the ids it has are the videos).
fn strings_of(key: &str, value: &serde_json::Value) -> Result<Vec<String>, String> {
    Ok(array_of(key, value)?
        .iter()
        .filter_map(|item| item.as_str().map(str::to_owned))
        .collect())
}

fn numbers(value: &serde_json::Value) -> Vec<f64> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_f64())
                .filter(|number| number.is_finite())
                .collect()
        })
        .unwrap_or_default()
}

/// A cell from a `.gpls` grid state.
///
/// Each index is clamped to the largest grid this build draws, then
/// [`LayoutState::clamp_cells`] cuts the cell to the file's own rows and
/// columns with the rule [`GridLayout::resize`] uses, so `row + rowspan <=
/// rows` and `col + colspan <= cols` hold for every cell the layout sees.
fn cell_from_json(value: &serde_json::Value) -> Result<GridCell, String> {
    let object = value
        .as_object()
        .ok_or_else(|| "grid state: a cell is not an object".to_owned())?;
    let video_id = object
        .get("video_id")
        .ok_or_else(|| "grid state: a cell has no video_id".to_owned())
        .and_then(|value| {
            value
                .as_str()
                .ok_or_else(|| "grid state: a cell's video_id is not a string".to_owned())
        })?
        .to_owned();
    let last = MAX_GRID_DIMENSION - 1;
    Ok(GridCell::spanning(
        video_id,
        index_or("row", object.get("row"), 0, last)?,
        index_or("col", object.get("col"), 0, last)?,
        index_or("rowspan", object.get("rowspan"), 1, MAX_GRID_DIMENSION)?.max(1),
        index_or("colspan", object.get("colspan"), 1, MAX_GRID_DIMENSION)?.max(1),
    ))
}

/// A drop's exact slot, refused when it is not a cell of the largest grid this
/// build draws.
///
/// A slot drop names a cell that has to exist; an index past
/// [`MAX_GRID_DIMENSION`] can only come from a hostile or stale action (the
/// snapshot's own slots are always inside), so it is a typed refusal the
/// engine answers as `{ "error": … }` rather than arithmetic on a number that
/// is not a place. A slot inside the bound but empty in the current grid falls
/// back to the drop's zone, so a hint from a shrinking grid never loses a drop.
fn drop_slot(
    row: Option<usize>,
    col: Option<usize>,
) -> Result<(Option<usize>, Option<usize>), String> {
    for index in [row, col].into_iter().flatten() {
        if index >= MAX_GRID_DIMENSION {
            return Err(format!("no such grid cell: {index}"));
        }
    }
    Ok((row, col))
}

/// Whether an action is an explicit layout edit: one that makes a preserved,
/// unreadable grid state stale (a mode, a fixed size, a weight, a drop, Single
/// Mode). The actions the app sends by itself on load (the container's bounds,
/// a video's picture shape, the playlist's ids) and the settings overrides are
/// not edits, so a file this build could not read keeps its text until the
/// user really changes the layout.
fn is_layout_edit(action: &LayoutAction) -> bool {
    !matches!(
        action,
        LayoutAction::SetContainerSize { .. }
            | LayoutAction::SetShape { .. }
            | LayoutAction::SetVideos { .. }
            | LayoutAction::SetSettings { .. }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_with(count: usize) -> LayoutState {
        let mut state = LayoutState::new();
        state.width = 1280;
        state.height = 720;
        let ids: Vec<String> = (0..count).map(|index| format!("v{index}")).collect();
        state.set_videos(&ids);
        state
    }

    #[test]
    fn the_defaults_are_upstreams() {
        let state = LayoutState::new();
        assert_eq!(state.mode, "auto_rows");
        assert!(state.is_fit);
        assert!(state.is_match_shapes);
        assert!(state.is_linked);
        assert_eq!(state.size, 0);
        assert_eq!(state.rows, 3);
        assert_eq!(state.cols, 3);
        assert!(!state.preallocate);
        assert!(state.grid_line_snap);
        assert_eq!(state.drop_action_internal, DropAction::Insert);
        assert_eq!(state.strip_mode, StripMode::Off);
        assert_eq!(state.strip_side, StripSide::Auto);
        assert_eq!(state.single_mode_crop, 20);
    }

    #[test]
    fn a_grid_of_four_videos_has_four_cells_and_two_lines() {
        let state = state_with(4);
        let snapshot = state.snapshot();
        assert_eq!(snapshot.cells.len(), 4);
        assert_eq!(snapshot.line_size, 2);
        assert_eq!(snapshot.dividers.len(), 2);
        assert_eq!(snapshot.notices, Vec::new());
    }

    #[test]
    fn modes_switch_and_the_fixed_grid_packs_the_order() {
        let mut state = state_with(4);
        state.set_mode("fixed").unwrap();
        assert_eq!(state.order(), vec!["v0", "v1", "v2", "v3"]);
        assert_eq!(state.cells.len(), 4);
        assert_eq!(state.cells[3].row, 1);
        assert_eq!(state.cells[3].col, 0);
        // More rows and columns, then fewer: the clipped cells find holes.
        state.set_fixed_rows_cols(2, 4).unwrap();
        assert_eq!(state.cells.len(), 4);
        state.set_fixed_rows_cols(1, 2).unwrap();
        assert_eq!(state.cells.len(), 2);
        assert_eq!(state.detached(), vec!["v2", "v3"]);
        // Going back to Auto brings them back.
        state.set_mode("auto_rows").unwrap();
        assert_eq!(state.order().len(), 4);
        assert!(state.cells.is_empty());
    }

    #[test]
    fn free_and_mosaic_open_as_a_grid_and_keep_their_mode_string() {
        let mut state = state_with(3);
        state.set_mode("mosaic").unwrap();
        let snapshot = state.snapshot();
        assert_eq!(snapshot.mode, "mosaic");
        assert_eq!(snapshot.resolved_mode, "auto_cols");
        assert_eq!(snapshot.notices.len(), 1);
        assert!(snapshot.notices[0].message.contains("mosaic"));
        assert_eq!(snapshot.cells.len(), 3);
        // The round-trip keeps the mode string.
        let json = state.to_grid_state_json();
        assert!(json.contains("\"mode\":\"mosaic\""));
    }

    #[test]
    fn unknown_grid_state_fields_survive_the_round_trip() {
        let state = LayoutState::from_grid_state_json(Some(
            r#"{"mode":"mosaic","rows":2,"cols":2,"tile_crop":13,"future_field":{"a":1}}"#,
        ))
        .unwrap();
        let json = state.to_grid_state_json();
        assert!(json.contains("\"tile_crop\":13"));
        assert!(json.contains("\"future_field\":{\"a\":1}"));
        assert!(json.contains("\"mode\":\"mosaic\""));
    }

    #[test]
    fn single_mode_restores_the_layout_exactly() {
        let mut state = state_with(4);
        state.set_mode("fixed").unwrap();
        state.set_fixed_rows_cols(2, 3).unwrap();
        state.set_col_weights(vec![2.0, 1.0, 1.0]);
        state.set_strip_mode("swap").unwrap();
        let before = state.snapshot();

        state.enter_single_mode("v2").unwrap();
        assert!(state.is_single_mode());
        let single = state.snapshot();
        assert_eq!(single.single_mode.video_id.as_deref(), Some("v2"));
        assert_eq!(single.cells.len(), 4); // the big one and three strip cells

        state.add_detached_shape();
        state.exit_single_mode();
        let after = state.snapshot();
        assert_eq!(after, before);
        assert_eq!(state.col_weights, vec![2.0, 1.0, 1.0]);
    }

    #[test]
    fn a_video_that_goes_away_in_single_mode_never_comes_back() {
        let mut state = state_with(4);
        state.set_strip_mode("swap").unwrap();
        state.enter_single_mode("v2").unwrap();
        assert!(state.is_single_mode());

        // The video disappears while it is shown big: Single Mode leaves and
        // the saved layout is restored *before* the removal, so the gone video
        // is not resurrected by the snapshot.
        state.set_videos(&["v0".to_owned(), "v1".to_owned(), "v3".to_owned()]);
        assert!(!state.is_single_mode());
        assert_eq!(state.order(), vec!["v0", "v1", "v3"]);
        assert!(!state.order().contains(&"v2".to_owned()));
        assert_eq!(state.snapshot().cells.len(), 3);
    }

    #[test]
    fn the_strip_modes_place_the_videos() {
        let mut state = state_with(3);
        state.set_strip_mode("swap").unwrap();
        state.enter_single_mode("v0").unwrap();
        let swap = state.snapshot();
        assert!(swap.single_mode.is_strip);
        assert_eq!(swap.cells.len(), 3);
        assert!(swap.cells.iter().any(|cell| cell.is_main));

        let mut state = state_with(3);
        state.set_strip_mode("fixed").unwrap();
        state.enter_single_mode("v1").unwrap();
        let fixed = state.snapshot();
        // The Fixed Strip keeps the big one's place as a held placeholder.
        assert!(fixed.cells.iter().any(|cell| cell.is_placeholder));
        assert_eq!(
            fixed
                .cells
                .iter()
                .filter(|cell| cell.video_id.is_some())
                .count(),
            3
        );
    }

    #[test]
    fn divider_moves_persist_into_the_state_and_cancel_restores() {
        let mut state = state_with(4);
        let before = state.snapshot();
        state
            .apply(&LayoutAction::StartDividerDrag {
                is_column: true,
                index: 0,
                own: None,
            })
            .unwrap();
        state
            .apply(&LayoutAction::MoveDivider {
                position_px: 200.0,
                is_snapping: false,
            })
            .unwrap();
        assert!(*state.col_weights.first().unwrap() > 0.0);
        assert_ne!(state.snapshot().dividers[0].position_px, before.dividers[0].position_px);
        let moved = state.col_weights.clone();
        state.apply(&LayoutAction::CancelDividerDrag).unwrap();
        // The cancel brings the layout back exactly (the weights may be the
        // same shares written explicitly, as upstream's `LineDrag.before`
        // keeps them).
        let mut restored = state.snapshot();
        let mut expected = before.clone();
        restored.drop_indicator = "none".to_owned();
        expected.drop_indicator = "none".to_owned();
        assert_eq!(restored, expected);
        state
            .apply(&LayoutAction::StartDividerDrag {
                is_column: true,
                index: 0,
                own: None,
            })
            .unwrap();
        state
            .apply(&LayoutAction::MoveDivider {
                position_px: 200.0,
                is_snapping: false,
            })
            .unwrap();
        state.apply(&LayoutAction::EndDividerDrag).unwrap();
        assert_eq!(state.col_weights, moved);
    }

    #[test]
    fn preallocated_slots_show_and_take_a_drop_exactly() {
        let mut state = state_with(2);
        state.set_mode("fixed").unwrap();
        state.set_fixed_rows_cols(2, 2).unwrap();
        state.apply(&LayoutAction::TogglePreallocate).unwrap();
        let snapshot = state.snapshot();
        let placeholders = snapshot
            .cells
            .iter()
            .filter(|cell| cell.is_placeholder)
            .count();
        assert_eq!(placeholders, 2);

        // A drop on the empty slot at (1, 1) lands in it exactly.
        state
            .apply(&LayoutAction::DropFiles {
                video_ids: vec!["new".to_owned()],
                dst_id: None,
                row: Some(1),
                col: Some(1),
                zone: Some("center".to_owned()),
            })
            .unwrap();
        assert_eq!(
            state.position_of_video("new"),
            Some((1, 1)),
            "the drop lands in the slot it was let go on"
        );
        let snapshot = state.snapshot();
        assert_eq!(
            snapshot.cells.iter().filter(|cell| cell.is_placeholder).count(),
            1
        );
    }

    #[test]
    fn the_fixed_grid_overflow_is_a_notice_and_nothing_is_lost() {
        let mut state = state_with(6);
        state.set_mode("fixed").unwrap();
        state.set_fixed_rows_cols(2, 2).unwrap();
        let snapshot = state.snapshot();
        assert_eq!(snapshot.detached.len(), 2);
        assert!(snapshot
            .notices
            .iter()
            .any(|notice| notice.code == "fixed_grid_overflow"));
        assert_eq!(state.video_order.len(), 6);
    }

    #[test]
    fn degenerate_weights_fall_back_to_even() {
        let mut state = state_with(4);
        state.set_col_weights(vec![0.0, 2.0]);
        assert!(state.col_weights.is_empty());
        let snapshot = state.snapshot();
        assert_eq!(snapshot.cells[0].box_[0], 0.0);
        state.set_col_weights(vec![2.0, 2.0]);
        assert_eq!(state.col_weights, vec![2.0, 2.0]);
    }

    #[test]
    fn a_link_toggle_averages_row_weights() {
        let mut state = state_with(4);
        state.size = 2;
        state.is_linked = false;
        state.set_line_weights(0, &[1.0, 3.0]).unwrap();
        state.set_line_weights(1, &[3.0, 1.0]).unwrap();
        state.set_linked(true).unwrap();
        assert_eq!(state.col_weights, vec![0.5, 0.5]);
        assert!(state.line_weights.is_empty());
    }

    #[test]
    fn the_zone_rule_reads_a_point_in_a_cell() {
        let state = state_with(1);
        assert_eq!(
            state.zone_at_point(5.0, 50.0, 300.0, 100.0),
            Some(DropZone::Before)
        );
        assert_eq!(
            state.zone_at_point(150.0, 50.0, 300.0, 100.0),
            Some(DropZone::Center)
        );
    }

    #[test]
    fn state_size_steps_go_up_and_back_to_auto() {
        let mut state = state_with(6);
        // Auto picks a 3x2 square grid for six videos.
        assert_eq!(state.snapshot().line_size, 3);
        state.increase_grid_size().unwrap();
        assert_eq!(state.size, 4);
        state.decrease_grid_size().unwrap();
        assert_eq!(state.size, 3);
        state.decrease_grid_size().unwrap();
        assert_eq!(state.size, 2);
        state.decrease_grid_size().unwrap();
        assert_eq!(state.size, 1);
        state.decrease_grid_size().unwrap();
        assert_eq!(state.size, 0);
        assert_eq!(state.snapshot().line_size, 3);
    }

    impl LayoutState {
        fn add_detached_shape(&mut self) {
            self.shapes.insert("v0".to_owned(), 4.0 / 3.0);
        }
    }
}
