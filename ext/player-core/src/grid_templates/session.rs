//! A grid session — the grid state a `.gpls` carries, the open videos and the
//! user's templates, as one JSON object — and the conversion to and from
//! [`LayoutState`], GPL-3.0-or-later.
//!
//! The bridge (`super::bridge`) is stateless: it is handed a session, runs one
//! command, and answers the new session. That keeps every command a pure
//! function of its input, so a headless TSX test can drive it with JSON only and
//! no global handle has to be shared with `GridEngine` (or anything else).
//!
//! The grid state inside the session is **upstream's `.gpls` `grid_state`
//! object**, byte-shape and key names included (`mode`, `rows`, `cols`,
//! `preallocate`, `cells[{video_id,row,col,rowspan,colspan}]`, `video_order`,
//! the weights, and whatever this build does not model). A template application
//! or a merge edits the cells and the size in it and hands the whole object
//! back, so nothing a `.gpls` carried is lost on the way through.
//!
//! # Why `LayoutState` comes in through its JSON
//!
//! [`LayoutState`] keeps its resolved mode, weights and clamp bound private and
//! `src/layout/` is issue #10's file, not this issue's: the adapter therefore
//! goes **through the two public JSON methods it already has**
//! ([`LayoutState::to_grid_state_json`] and
//! [`LayoutState::from_grid_state_json`]) rather than reaching into it. The
//! round trip keeps every key the state holds — including the ones this build
//! does not model — and re-resolves the mode from the string it is given, which
//! is exactly what installing a new Fixed grid needs.
//!
//! One bound is worth knowing: [`LayoutState`] clamps a Fixed grid to
//! [`MAX_GRID_DIMENSION`] (64) places each way, while a bare
//! [`GridTemplate`] allows upstream's `MAX_FIXED_SIZE` (100). A 100-wide
//! template is a legal template and a legal `.gpls` cell list; it is not a grid
//! this shell will draw, and the state says so by clamping (see ADR `0025`).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::layout::grid::{GridCell, GridLayout};
use crate::layout::state::LayoutState;

use super::own_templates::OwnGridTemplates;
use super::template::GridTemplate;

/// One session: the grid state, what is open, and the user's templates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GridSession {
    /// The `.gpls` `grid_state` object (or `{}` for a fresh one).
    pub grid_state: Value,
    /// Whether the grid is Fixed (upstream `_is_fixed`).
    pub is_fixed: bool,
    /// The mode string exactly as the state carries it.
    pub mode: String,
    /// The open videos, in the order their blocks are kept.
    pub video_ids: Vec<String>,
    /// The Auto/Free layout's order, for `_live_order` while not Fixed.
    pub flow_order: Vec<String>,
    /// The active video, `null` when nothing is active.
    pub active_id: Option<String>,
    /// The user's saved templates, in their saved order.
    pub templates: OwnGridTemplates,
}

impl Default for GridSession {
    fn default() -> Self {
        Self {
            grid_state: json!({}),
            is_fixed: false,
            mode: "auto_rows".to_owned(),
            video_ids: Vec::new(),
            flow_order: Vec::new(),
            active_id: None,
            templates: OwnGridTemplates::new(),
        }
    }
}

/// A dimension out of the grid state: a whole number, at least one.
fn dimension(value: &Value, key: &str) -> usize {
    value
        .get(key)
        .and_then(Value::as_i64)
        .unwrap_or(3)
        .clamp(1, 10_000) as usize
}

impl GridSession {
    /// The grid the session's state describes.
    pub fn grid(&self) -> GridLayout {
        let cells: Vec<GridCell> = self
            .grid_state
            .get("cells")
            .and_then(Value::as_array)
            .map(|cells| {
                cells
                    .iter()
                    .filter_map(|cell| {
                        let video_id = cell.get("video_id")?.as_str()?.to_owned();
                        Some(GridCell::spanning(
                            video_id,
                            cell.get("row")?.as_i64()?.max(0) as usize,
                            cell.get("col")?.as_i64()?.max(0) as usize,
                            cell.get("rowspan")
                                .and_then(Value::as_i64)
                                .unwrap_or(1)
                                .max(1) as usize,
                            cell.get("colspan")
                                .and_then(Value::as_i64)
                                .unwrap_or(1)
                                .max(1) as usize,
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();

        GridLayout::new(
            dimension(&self.grid_state, "rows"),
            dimension(&self.grid_state, "cols"),
            self.grid_state
                .get("preallocate")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            cells,
        )
    }

    /// Write a grid back into the session's state, keeping every other key.
    ///
    /// The cells and the size are the grid's, the mode is `fixed` (a template or
    /// a merge made it one), and `video_order` follows the grid's own order so
    /// the state cannot describe a video the grid does not place.
    pub fn set_grid(&mut self, grid: &GridLayout) {
        let Value::Object(state) = &mut self.grid_state else {
            self.grid_state = json!({});
            self.set_grid(grid);
            return;
        };

        state.insert("mode".to_owned(), json!("fixed"));
        state.insert("rows".to_owned(), json!(grid.max_rows));
        state.insert("cols".to_owned(), json!(grid.max_cols));
        state.insert("preallocate".to_owned(), json!(grid.preallocate));
        state.insert(
            "cells".to_owned(),
            Value::Array(
                grid.cells
                    .iter()
                    .map(|cell| {
                        json!({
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
        state.insert(
            "video_order".to_owned(),
            Value::Array(grid.order().into_iter().map(Value::String).collect()),
        );
    }

    /// The session for a layout, the videos that are open and the templates.
    ///
    /// `video_ids` is what the shell knows and this module cannot: the engine's
    /// open cells. `active_id` is the active cell, if any.
    pub fn from_layout(
        state: &LayoutState,
        video_ids: Vec<String>,
        active_id: Option<String>,
        templates: OwnGridTemplates,
    ) -> Self {
        let grid_state: Value =
            serde_json::from_str(&state.to_grid_state_json()).unwrap_or_else(|_| json!({}));
        let flow_order = state.order();

        Self {
            grid_state,
            is_fixed: state.mode == "fixed",
            mode: state.original_mode().to_owned(),
            video_ids,
            flow_order,
            active_id,
            templates,
        }
    }

    /// A layout with this session's grid state installed, everything else as
    /// `state` had it.
    ///
    /// The grid state goes through [`LayoutState::from_grid_state_json`], so a
    /// state this build cannot read is an `Err`, not a silently emptied grid.
    pub fn install(&self, state: &LayoutState) -> Result<LayoutState, String> {
        let mut installed = LayoutState::from_grid_state_json(Some(&self.grid_state.to_string()))?;
        // The container and the shapes are the shell's, not the file's.
        installed.width = state.width;
        installed.height = state.height;
        installed.shapes = state.shapes.clone();
        Ok(installed)
    }

    /// The session as a [`GridTemplate`] would see it: the current grid as one.
    pub fn current_template(&self) -> Option<GridTemplate> {
        if !self.is_fixed {
            return None;
        }
        let grid = self.grid();
        let mut big: Vec<[i64; 4]> = grid
            .cells
            .iter()
            .filter(|cell| {
                !cell.video_id.is_empty() && (cell.rowspan, cell.colspan) != (1, 1)
            })
            .map(|cell| {
                [
                    cell.row as i64,
                    cell.col as i64,
                    cell.rowspan as i64,
                    cell.colspan as i64,
                ]
            })
            .collect();
        big.sort();
        Some(GridTemplate::new(
            grid.max_cols as i64,
            grid.max_rows as i64,
            big,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout_with(videos: usize) -> LayoutState {
        let cells: Vec<Value> = (0..videos)
            .map(|index| {
                json!({
                    "video_id": format!("v{}", index + 1),
                    "row": index / 3,
                    "col": index % 3,
                })
            })
            .collect();
        let state = json!({
            "mode": "fixed",
            "rows": 3,
            "cols": 3,
            "preallocate": false,
            "cells": cells,
            "video_order": (0..videos).map(|index| format!("v{}", index + 1)).collect::<Vec<_>>(),
        });
        LayoutState::from_grid_state_json(Some(&state.to_string())).expect("a readable state")
    }

    #[test]
    fn a_session_reads_the_grid_the_state_describes() {
        let state = layout_with(4);
        let session = GridSession::from_layout(
            &state,
            vec!["v1".into(), "v2".into(), "v3".into(), "v4".into()],
            Some("v1".into()),
            OwnGridTemplates::new(),
        );

        assert!(session.is_fixed);
        let grid = session.grid();
        assert_eq!((grid.max_rows, grid.max_cols), (3, 3));
        assert_eq!(grid.cells.len(), 4);
        assert_eq!(grid.cells[0], GridCell::new("v1", 0, 0));
        assert_eq!(session.current_template().map(|t| t.cols), Some(3));
    }

    #[test]
    fn a_grid_written_back_keeps_every_other_key() {
        let state = layout_with(4);
        let mut session = GridSession::from_layout(
            &state,
            vec!["v1".into(), "v2".into(), "v3".into(), "v4".into()],
            None,
            OwnGridTemplates::new(),
        );
        // A key this build does not model survives the round trip.
        session.grid_state["sizes"] = json!({"v1": 1});

        let mut grid = session.grid();
        grid.max_rows = 2;
        grid.cells.truncate(3);
        session.set_grid(&grid);

        let installed = session.install(&state).expect("a readable state");
        let back: Value =
            serde_json::from_str(&installed.to_grid_state_json()).expect("the state as JSON");
        assert_eq!(back["rows"], json!(2));
        assert_eq!(back["cells"].as_array().expect("cells").len(), 3);
        assert_eq!(back["sizes"], json!({"v1": 1}));
        assert_eq!(back["mode"], json!("fixed"));
        assert_eq!(back["video_order"], json!(["v1", "v2", "v3"]));
    }

    #[test]
    fn a_state_this_build_cannot_read_is_an_error_not_an_empty_grid() {
        let state = layout_with(2);
        let mut session = GridSession::from_layout(&state, vec!["v1".into()], None, OwnGridTemplates::new());
        session.grid_state = json!({"cells": "not a list", "rows": "three"});
        assert!(session.install(&state).is_err());
    }

    #[test]
    fn the_container_and_the_shapes_come_from_the_shell() {
        let mut state = layout_with(2);
        state.width = 1024;
        state.height = 768;
        state.shapes.insert("v1".to_owned(), 1.5);

        let session = GridSession::from_layout(&state, vec!["v1".into(), "v2".into()], None, OwnGridTemplates::new());
        let installed = session.install(&state).expect("a readable state");

        assert_eq!(installed.container(), (1024, 768));
        assert_eq!(installed.shape_of("v1"), 1.5);
    }
}
