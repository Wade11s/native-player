//! The grid's template and structure commands, ported from upstream's two
//! managers (`gridplayer/player/managers/grid_templates.py` and the big-cell,
//! resize and template half of `gridplayer/player/managers/grid.py`, commit
//! `0d39520`), GPL-3.0-or-later.
//!
//! This is the **production** command layer: the oracle replay in
//! `tests/grid_templates_oracle.rs`, the nshm bridge in [`super::bridge`] and
//! the shell's TSX all call these methods, so there is no second copy of the
//! rules anywhere. Every geometry call is the `#10`
//! [`GridLayout`](crate::layout::grid::GridLayout) itself (`set_span`, `place`,
//! `resize`, `step_span`, `steps`, `compact_edges`, `order`), plus the two
//! template methods from [`GridTemplateLayoutExt`].
//!
//! # The signed/unsigned boundary
//!
//! Upstream is Python, so every span, size and place is a **signed** int and a
//! caller may pass `-1`, `0` or `101`: `fits`/`_fits` answer `False`, the
//! command returns early, and `_undoable` still emits its begin/end pair around
//! the failed body. [`GridLayout`] is `usize`-based, so the public commands
//! here take `i64` and this module is the one place that guards the boundary —
//! `rowspan < 1`, `row < 0`, `rows < 1` and friends are answered **before** any
//! cast, never turned into a huge positive number.
//!
//! # Undo, and what the events are
//!
//! Upstream brackets a change with `_undoable()` and emits `layout_changed` or
//! `warning`. This port keeps that as an explicit [`TraceEvent`] log on the
//! controller — the same list, in the same order, the oracle recorded — and the
//! shell reads it for "there is something to undo" and for the warning line the
//! user sees. The log is what the oracle compares, so its order is load-bearing:
//! `cmd_set_grid_cell_span` warns **after** its undo block closes, which is why
//! a failed merge logs `undo_begin, undo_end, warning` and not the other way
//! round.
//!
//! # Ports
//!
//! Everything with a side effect outside this state machine is a method on
//! [`GridPorts`]: the stored templates, the confirm and name prompts, closing
//! video blocks, the playlist's own settings, and the menu icon. The oracle
//! replay implements it with a recorder, the shell with the settings store, the
//! app's own dialogs and the grid engine — so the rules run once.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::layout::grid::GridLayout;

use super::layout_ext::GridTemplateLayoutExt;
use super::own_templates::{OwnGridTemplate, OwnGridTemplates};
use super::template::{
    BigCell, CELL_STEPS, GridTemplate, MAX_FIXED_SIZE, TEMPLATE_SETTING, built_in, cell_step,
    count_txt, grid_templates,
};

/// What a confirmation asks (upstream `QCustomMessageBox.confirm`'s arguments).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmPrompt {
    /// The header.
    pub title: String,
    /// The question.
    pub message: String,
    /// The confirming action's label.
    pub confirm_label: String,
    /// The line under the question, when there is one.
    pub info: Option<String>,
    /// Whether it deletes or discards something.
    pub is_destructive: bool,
    /// Whether it is drawn with the warning icon.
    pub icon_warning: bool,
}

impl ConfirmPrompt {
    /// The prompt as the oracle records it, field for field.
    pub fn to_json(&self) -> Value {
        json!({
            "title": self.title,
            "message": self.message,
            "confirm_label": self.confirm_label,
            "info": self.info,
            "is_destructive": self.is_destructive,
            "icon_warning": self.icon_warning,
        })
    }
}

/// The user's answer to a [`ConfirmPrompt`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmReply {
    /// Go on.
    Yes,
    /// Do nothing.
    No,
    /// Nobody has answered yet: stop here and ask.
    ///
    /// The command undoes what it had already done, empties its event log and
    /// answers the prompt in [`CommandOutcome::pending`], so the shell can show
    /// it and call the same command again with the answer. Nothing is
    /// half-applied while a dialog is up.
    Ask,
}

/// A playlist setting's value, as `PlaylistSettings().set` takes it.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayValue {
    /// A string (`"fixed"`).
    Text(String),
    /// A whole number (a row or column count).
    Number(i64),
}

impl PlayValue {
    /// The value as JSON.
    pub fn to_json(&self) -> Value {
        match self {
            Self::Text(text) => Value::String(text.clone()),
            Self::Number(number) => json!(number),
        }
    }
}

/// One thing that happened, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum TraceEvent {
    /// An undoable change starts (upstream `_undoable` enter).
    UndoBegin,
    /// It ends (upstream `_undoable` exit).
    UndoEnd,
    /// Free Tiles were put away because the grid became Fixed.
    FreeClear,
    /// The layout must be drawn again.
    LayoutChanged,
    /// A line for the user (upstream's `warning` signal).
    Warning(String),
    /// A playlist setting was saved (`playlist/grid_rows`, …).
    PlaySetting {
        /// The setting's key.
        key: String,
        /// Its new value.
        value: PlayValue,
    },
    /// These videos' blocks are gone (their sessions are closed).
    RemoveVideoBlocks(Vec<String>),
    /// Where they were, so the next open puts them back.
    RememberClosed(Vec<String>),
    /// The user's own templates were saved.
    SettingsSet(Vec<OwnGridTemplate>),
    /// The key was cleared, so the default (none) applies again.
    SettingsReset,
}

impl TraceEvent {
    /// The event as JSON, key for key what upstream's signals and the store log.
    pub fn to_json(&self) -> Value {
        match self {
            Self::UndoBegin => json!({ "event": "undo_begin" }),
            Self::UndoEnd => json!({ "event": "undo_end" }),
            Self::FreeClear => json!({ "event": "free_clear" }),
            Self::LayoutChanged => json!({ "event": "layout_changed", "args": [] }),
            Self::Warning(message) => json!({ "event": "warning", "args": [message] }),
            Self::PlaySetting { key, value } => json!({
                "event": "play_setting",
                "key": key,
                "value": value.to_json(),
            }),
            Self::RemoveVideoBlocks(ids) => json!({
                "event": "remove_video_blocks",
                "ids": ids,
            }),
            Self::RememberClosed(ids) => json!({
                "event": "remember_closed",
                "ids": ids,
            }),
            Self::SettingsSet(templates) => {
                json!({
                    "event": "settings_set",
                    "key": TEMPLATE_SETTING,
                    "json": OwnGridTemplates::from_list(templates.clone()).to_json(),
                })
            }
            Self::SettingsReset => json!({ "event": "settings_reset", "key": TEMPLATE_SETTING }),
        }
    }
}

/// Everything the commands need from outside their own state.
pub trait GridPorts {
    /// The templates the user has saved.
    fn templates(&mut self) -> OwnGridTemplates;

    /// Save them.
    fn set_templates(&mut self, templates: OwnGridTemplates);

    /// Clear them, so the default (none) applies again.
    fn reset_templates(&mut self);

    /// Ask the user; [`ConfirmReply::Ask`] when nobody can answer yet.
    fn confirm(&mut self, prompt: &ConfirmPrompt) -> ConfirmReply;

    /// Ask for a name, `None` when the dialog was cancelled. The initial value
    /// is what [`GridTemplatesController::new_name`] suggests.
    fn ask_name(&mut self, title: &str, initial_value: &str) -> Option<String>;

    /// Close these videos' blocks (their sessions go with them). The controller
    /// has already taken them out of its own list.
    fn close_video_blocks(&mut self, ids: &[String]);

    /// Save one of the playlist's own settings.
    fn set_playlist_setting(&mut self, key: &str, value: PlayValue);

    /// The menu icon for a template. The default is the oracle's own
    /// `icon:{cols}x{rows}:{big}` tag, which the shell maps to a themed icon.
    fn icon_for(&self, template: &GridTemplate) -> String {
        format!(
            "icon:{}x{}:{}",
            template.cols,
            template.rows,
            template.big.len()
        )
    }
}

/// What a command did.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandOutcome {
    /// The command's own answer, for the ones upstream answers with a bool
    /// (`cmd_place_grid_cell`, `cmd_resize_fixed_grid`, `_resize_fixed`); the
    /// others answer `false`.
    pub result: bool,
    /// Whether the state changed.
    pub changed: bool,
    /// A confirmation nobody has answered yet: ask, then call again.
    pub pending: Option<ConfirmPrompt>,
    /// The warning line the user should see, when there was one.
    pub notice: Option<String>,
}

impl CommandOutcome {
    /// Nothing happened.
    pub fn nothing() -> Self {
        Self {
            result: false,
            changed: false,
            pending: None,
            notice: None,
        }
    }

    /// It did (`result`), and the state changed.
    fn done(result: bool) -> Self {
        Self {
            result,
            changed: true,
            pending: None,
            notice: None,
        }
    }

    /// It asked: nothing is applied.
    fn asked(prompt: ConfirmPrompt) -> Self {
        Self {
            result: false,
            changed: false,
            pending: Some(prompt),
            notice: None,
        }
    }
}

/// A menu item of the user's own templates (upstream `menu_generator_own`).
#[derive(Debug, Clone, PartialEq)]
pub struct OwnTemplateMenuItem {
    /// The template's name.
    pub title: String,
    /// The menu icon.
    pub icon: String,
    /// The command it runs: `("set_own_grid_template", index)`.
    pub func: (String, i64),
    /// Whether it is the grid there is: `("is_own_grid_template", index)`.
    pub check_if: (String, i64),
}

/// An item of the delete submenu: one template, the separator, or Delete All
/// (upstream `menu_generator_delete`).
#[derive(Debug, Clone, PartialEq)]
pub enum DeleteTemplateMenuItem {
    /// One template's row.
    Template {
        /// Its name.
        title: String,
        /// Its icon.
        icon: String,
        /// The command: `("delete_grid_template", index)`.
        func: (String, i64),
    },
    /// The rule between the rows and Delete All.
    Separator,
    /// Delete All, which upstream only offers with more than one to delete.
    DeleteAll,
}

impl DeleteTemplateMenuItem {
    /// The item as menu JSON.
    pub fn to_json(&self) -> Value {
        match self {
            Self::Separator => Value::String("---".to_owned()),
            Self::DeleteAll => json!({
                "title": "Delete All",
                "icon": "trash",
                "func": "delete_all_grid_templates",
            }),
            Self::Template { title, icon, func } => json!({
                "title": title,
                "icon": icon,
                "func": [func.0, func.1],
            }),
        }
    }
}

impl OwnTemplateMenuItem {
    /// The item as menu JSON.
    pub fn to_json(&self) -> Value {
        json!({
            "title": self.title,
            "icon": self.icon,
            "func": [self.func.0, self.func.1],
            "check_if": [self.check_if.0, self.check_if.1],
            "is_choice": true,
        })
    }
}

/// A grid and the videos in it, with the commands upstream's `GridManager` and
/// `GridTemplatesManager` answer.
///
/// `video_ids` is upstream's `_ctx.video_blocks.video_ids` (the open videos, in
/// their own order); `flow_order` is what `_flow.order()` answers when the grid
/// is not Fixed — the shell keeps it, since the Auto layout owns it.
#[derive(Debug, Clone)]
pub struct GridTemplatesController {
    /// The Fixed grid's geometry (the `#10` grid, as it is).
    pub grid: GridLayout,
    /// Whether the grid is Fixed (upstream `_is_fixed`).
    pub is_fixed: bool,
    /// The mode string (`fixed`, `auto_rows`, …), kept as upstream's `_mode`.
    pub mode: String,
    /// The open videos, in the order their blocks are kept.
    pub video_ids: Vec<String>,
    /// The Auto/Free layout's order, for `_live_order` when not Fixed.
    pub flow_order: Vec<String>,
    /// The active video (upstream `_active_id()`).
    pub active_id: Option<String>,
    /// Everything that happened, in order.
    pub events: Vec<TraceEvent>,
}

impl GridTemplatesController {
    /// A controller over this grid and these open videos.
    pub fn new(
        grid: GridLayout,
        is_fixed: bool,
        mode: impl Into<String>,
        video_ids: Vec<String>,
        active_id: Option<String>,
    ) -> Self {
        Self {
            grid,
            is_fixed,
            mode: mode.into(),
            flow_order: video_ids.clone(),
            video_ids,
            active_id,
            events: Vec::new(),
        }
    }

    // -----------------------------------------------------------------
    // Queries (upstream's `is_*` and `can_*`)
    // -----------------------------------------------------------------

    /// How many rows and columns a video's cell covers (upstream
    /// `grid_cell_span`), `None` when it has no cell.
    pub fn grid_cell_span(&self, video_id: &str) -> Option<(i64, i64)> {
        self.grid
            .span_of(video_id)
            .map(|(rowspan, colspan)| (rowspan as i64, colspan as i64))
    }

    /// The rows and columns a cell can cover, at most (upstream
    /// `grid_cell_room`).
    pub fn grid_cell_room(&self) -> (i64, i64) {
        (self.grid.max_rows as i64, self.grid.max_cols as i64)
    }

    /// Whether any video's cell covers more than one place (upstream
    /// `is_grid_sized`).
    ///
    /// Fit Shapes' per-tile sizes are not modeled here: this port answers for
    /// a Fixed Grid, which is the only grid the structure commands edit.
    pub fn is_grid_sized(&self) -> bool {
        self.is_fixed && !self.grid.video_big_cells().is_empty()
    }

    /// Whether the grid is this template (upstream `is_grid_shaped_as`): it has
    /// to be Fixed.
    pub fn is_grid_shaped_as(&self, template: &GridTemplate) -> bool {
        self.is_fixed && self.grid.is_template(template)
    }

    /// Whether the grid is the named built-in template (upstream
    /// `is_grid_template`).
    pub fn is_grid_template(&self, name: &str) -> bool {
        built_in(name).is_some_and(|template| self.is_grid_shaped_as(template))
    }

    /// The grid as a template — its size and its big cells, row by row — or
    /// `None` when it is not Fixed (upstream `grid_template_now`).
    pub fn grid_template_now(&self) -> Option<GridTemplate> {
        if !self.is_fixed {
            return None;
        }

        let mut big: Vec<BigCell> = self
            .grid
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
        big.sort();

        Some(GridTemplate::new(
            self.grid.max_cols as i64,
            self.grid.max_rows as i64,
            big,
        ))
    }

    /// Whether a video's cell could be made this span: asked on a copy, so the
    /// grid itself is never touched (upstream `can_set_grid_cell_span`).
    pub fn can_set_grid_cell_span(&self, video_id: &str, rowspan: i64, colspan: i64) -> bool {
        if rowspan < 1 || colspan < 1 {
            return false;
        }
        let mut copy = self.grid.copy();
        copy.set_span(video_id, rowspan as usize, colspan as usize)
    }

    /// Whether a video's cell could be put there (upstream
    /// `can_place_grid_cell`).
    pub fn can_place_grid_cell(
        &self,
        video_id: &str,
        row: i64,
        col: i64,
        rowspan: i64,
        colspan: i64,
    ) -> bool {
        self.is_fixed && self.place_fits(row, col, rowspan, colspan)
            && self.grid.can_place(
                video_id,
                row.max(0) as usize,
                col.max(0) as usize,
                rowspan.max(1) as usize,
                colspan.max(1) as usize,
            )
    }

    /// Whether a video's cell can be made a step bigger or smaller, the active
    /// one's by default (upstream `is_grid_cell_steppable`).
    pub fn is_grid_cell_steppable(&self, step: &str, video_id: Option<&str>) -> bool {
        let Some(video_id) = self.step_target(video_id) else {
            return false;
        };
        let Some((rows, cols)) = cell_step(step) else {
            return false;
        };
        self.grid.step_span(&video_id, rows, cols).is_some()
    }

    /// Whether the videos' cells can be made bigger or smaller at all (upstream
    /// `is_grid_cell_sizable`).
    pub fn is_grid_cell_sizable(&self) -> bool {
        self.is_fixed && self.grid.max_rows * self.grid.max_cols > 1
    }

    /// Whether the Fixed grid can have this size with no video closed (upstream
    /// `can_resize_fixed_grid`).
    ///
    /// The range check comes first, deliberately: `1..=100`, so `0` or `-1`
    /// never reaches the grid, where a `usize` cast would turn them into one.
    pub fn can_resize_fixed_grid(&self, rows: i64, cols: i64) -> bool {
        if !self.is_fixed {
            return false;
        }
        if !(1..=MAX_FIXED_SIZE).contains(&rows) || !(1..=MAX_FIXED_SIZE).contains(&cols) {
            return false;
        }
        self.grid
            .copy()
            .resize(rows as usize, cols as usize, None)
            .is_empty()
    }

    /// The videos, in the order they are laid out in (upstream `_live_order`):
    /// the layout's own order for the videos it holds, then any it does not.
    pub fn live_order(&self) -> Vec<String> {
        let ordered: Vec<String> = if self.is_fixed {
            self.grid.order()
        } else {
            self.flow_order.clone()
        };

        let live: BTreeSet<&String> = self.video_ids.iter().collect();
        let mut order: Vec<String> = ordered
            .into_iter()
            .filter(|video_id| live.contains(video_id))
            .collect();
        for video_id in &self.video_ids {
            if !order.contains(video_id) {
                order.push(video_id.clone());
            }
        }
        order
    }

    // -----------------------------------------------------------------
    // The commands
    // -----------------------------------------------------------------

    /// A video's cell made this span: over where it is, moving what it covers
    /// (upstream `cmd_set_grid_cell_span`).
    pub fn cmd_set_grid_cell_span(
        &mut self,
        ports: &mut dyn GridPorts,
        video_id: &str,
        rowspan: i64,
        colspan: i64,
    ) -> CommandOutcome {
        let _ = ports;
        // Already this span: nothing to do, and nothing logged.
        if self.grid_cell_span(video_id) == Some((rowspan, colspan)) {
            return CommandOutcome::nothing();
        }

        let changed = self.set_span_with_undo(video_id, rowspan, colspan);
        if !changed {
            // Outside the undo block, exactly as upstream: the warning comes
            // after `undo_end`.
            let noticed = self.warn_no_room();
            return CommandOutcome {
                result: false,
                changed: false,
                pending: None,
                notice: Some(noticed),
            };
        }
        CommandOutcome::done(false)
    }

    /// A video's cell moved or resized (upstream `cmd_place_grid_cell`).
    pub fn cmd_place_grid_cell(
        &mut self,
        ports: &mut dyn GridPorts,
        video_id: &str,
        row: i64,
        col: i64,
        rowspan: i64,
        colspan: i64,
    ) -> CommandOutcome {
        let _ = ports;
        if !self.is_fixed {
            // Before the undo block, as upstream: a non-Fixed grid logs nothing.
            return CommandOutcome::nothing();
        }

        self.events.push(TraceEvent::UndoBegin);
        let placed = self.place(video_id, row, col, rowspan, colspan);
        if placed {
            self.events.push(TraceEvent::LayoutChanged);
        }
        self.events.push(TraceEvent::UndoEnd);

        if placed {
            CommandOutcome::done(true)
        } else {
            CommandOutcome::nothing()
        }
    }

    /// A video's cell made a step bigger or smaller, the videos in the way moved
    /// to make room (upstream `cmd_step_grid_cell`).
    pub fn cmd_step_grid_cell(
        &mut self,
        ports: &mut dyn GridPorts,
        step: &str,
        video_id: Option<&str>,
    ) -> CommandOutcome {
        let _ = ports;
        let Some(video_id) = self.step_target(video_id) else {
            return CommandOutcome::nothing();
        };
        let Some((rows, cols)) = cell_step(step) else {
            return CommandOutcome::nothing();
        };

        if let Some((rowspan, colspan)) = self.grid.step_span(&video_id, rows, cols) {
            let (rowspan, colspan) = (rowspan as i64, colspan as i64);
            let changed = self.set_span_with_undo(&video_id, rowspan, colspan);
            return if changed {
                CommandOutcome::done(false)
            } else {
                CommandOutcome::nothing()
            };
        }

        // No span fits: upstream warns when the step would have had somewhere
        // to go at all, and says nothing when it is already as small as it
        // goes.
        if !self.grid.steps(&video_id, rows, cols).is_empty() {
            let noticed = self.warn_no_room();
            return CommandOutcome {
                result: false,
                changed: false,
                pending: None,
                notice: Some(noticed),
            };
        }
        CommandOutcome::nothing()
    }

    /// Every video back to one cell, the others staying where they are
    /// (upstream `cmd_reset_grid_sizes`).
    pub fn cmd_reset_grid_sizes(&mut self, ports: &mut dyn GridPorts) -> CommandOutcome {
        let _ = ports;
        if !self.is_grid_sized() {
            return CommandOutcome::nothing();
        }

        self.events.push(TraceEvent::UndoBegin);
        // The list is taken first, as upstream's `for cell in big_cells()` does:
        // each `set_span` may reflow the cells after it.
        let big_ids: Vec<String> = self
            .grid
            .video_big_cells()
            .iter()
            .map(|cell| cell.video_id.clone())
            .collect();
        for video_id in &big_ids {
            self.grid.set_span(video_id, 1, 1);
        }
        self.events.push(TraceEvent::LayoutChanged);
        self.events.push(TraceEvent::UndoEnd);
        CommandOutcome::done(false)
    }

    /// The Fixed grid resized, no video closed (upstream
    /// `cmd_resize_fixed_grid`): refuses when a video would have nowhere to go,
    /// with no prompt.
    pub fn cmd_resize_fixed_grid(
        &mut self,
        ports: &mut dyn GridPorts,
        rows: i64,
        cols: i64,
    ) -> CommandOutcome {
        if !self.can_resize_fixed_grid(rows, cols) {
            return CommandOutcome::nothing();
        }

        self.events.push(TraceEvent::UndoBegin);
        self.resize_grid(rows, cols, None);
        // Upstream's `cmd_resize_fixed_grid` saves the size only: the mode was
        // already Fixed, so `_keep_fixed`'s `playlist/grid_mode` is not part of
        // this path (see `cmd_apply_grid_template`, which does save it).
        self.keep_size(ports, rows, cols);
        self.events.push(TraceEvent::LayoutChanged);
        self.events.push(TraceEvent::UndoEnd);
        CommandOutcome::done(true)
    }

    /// The Fixed grid resized, asking before videos are closed (upstream
    /// `_resize_fixed`): the size dialog's own path.
    ///
    /// A Cancel puts the grid back exactly as it was, cells and size both.
    pub fn resize_fixed_internal(
        &mut self,
        ports: &mut dyn GridPorts,
        rows: i64,
        cols: i64,
        preallocate: bool,
    ) -> CommandOutcome {
        let snapshot = self.grid.copy();
        let leftover = self.resize_grid(rows, cols, Some(preallocate));

        if leftover.is_empty() {
            self.events.push(TraceEvent::LayoutChanged);
            return CommandOutcome::done(true);
        }

        let prompt = overflow_prompt(rows.saturating_mul(cols), leftover.len() as i64);
        match ports.confirm(&prompt) {
            ConfirmReply::Yes => {
                let closed = self.blocks_for_ids(&leftover);
                self.events.push(TraceEvent::RememberClosed(closed));
                self.close_blocks(ports, &leftover);
                CommandOutcome::done(true)
            }
            ConfirmReply::No => {
                self.grid = snapshot;
                CommandOutcome::nothing()
            }
            ConfirmReply::Ask => {
                self.grid = snapshot;
                self.events.clear();
                CommandOutcome::asked(prompt)
            }
        }
    }

    /// A Fixed Grid made the named built-in template (upstream
    /// `cmd_set_grid_template`).
    pub fn cmd_set_grid_template(
        &mut self,
        ports: &mut dyn GridPorts,
        name: &str,
    ) -> CommandOutcome {
        let Some(template) = built_in(name) else {
            return CommandOutcome::nothing();
        };
        let template = template.clone();
        self.cmd_apply_grid_template(ports, &template)
    }

    /// A Fixed Grid made the template, the videos put in it in their order, the
    /// first in the first big cell (upstream `cmd_apply_grid_template`).
    ///
    /// When the template cannot hold them all, the user is asked first: a
    /// Cancel changes nothing at all — no cells, no settings, no closing.
    pub fn cmd_apply_grid_template(
        &mut self,
        ports: &mut dyn GridPorts,
        template: &GridTemplate,
    ) -> CommandOutcome {
        // A template that is not a grid has no size a `usize` grid can take.
        // Upstream never reaches it (the manager guards its own templates with
        // `fits`, and the built-ins fit); the bridge can, so it stops here.
        if !template.fits() {
            return CommandOutcome::nothing();
        }

        let ordered = self.live_order();
        let capacity = template.places().len();
        let extra_ids: Vec<String> = ordered.iter().skip(capacity).cloned().collect();
        if !extra_ids.is_empty() {
            let overflow = overflow_prompt(capacity as i64, extra_ids.len() as i64);
            match ports.confirm(&overflow) {
                ConfirmReply::Yes => {}
                ConfirmReply::No => return CommandOutcome::nothing(),
                ConfirmReply::Ask => {
                    self.events.clear();
                    return CommandOutcome::asked(overflow);
                }
            }
        }

        self.events.push(TraceEvent::UndoBegin);
        self.events.push(TraceEvent::FreeClear);
        self.mode = "fixed".to_owned();
        let keep: Vec<String> = ordered.iter().take(capacity).cloned().collect();
        self.grid.apply_template(template, &keep);
        self.keep_fixed(ports, template.rows, template.cols);
        if extra_ids.is_empty() {
            self.events.push(TraceEvent::LayoutChanged);
        } else {
            self.close_blocks(ports, &extra_ids);
        }
        self.events.push(TraceEvent::UndoEnd);
        CommandOutcome::done(false)
    }

    // -----------------------------------------------------------------
    // The user's own templates (upstream `GridTemplatesManager`)
    // -----------------------------------------------------------------

    /// The stored templates that are grids, with the index each has in the
    /// store: an entry written by hand that is not a grid is skipped here but
    /// keeps its place in the store (upstream `_own`).
    pub fn own(&self, ports: &mut dyn GridPorts) -> Vec<(i64, OwnGridTemplate)> {
        ports
            .templates()
            .root
            .into_iter()
            .enumerate()
            .filter(|(_, own)| own.template().fits())
            .map(|(index, own)| (index as i64, own))
            .collect()
    }

    /// The stored template at this index, `None` past the ends — the raw store
    /// index, as upstream's `_at` reads it.
    pub fn stored(&self, ports: &mut dyn GridPorts, index: i64) -> Option<OwnGridTemplate> {
        ports.templates().get(index).cloned()
    }

    /// Whether the grid is the template at this index (upstream `is_own`).
    pub fn is_own(&self, ports: &mut dyn GridPorts, index: i64) -> bool {
        self.stored(ports, index)
            .is_some_and(|own| self.is_grid_shaped_as(&own.template()))
    }

    /// The grid made the template at this index, when it is one (upstream
    /// `cmd_set_own`).
    pub fn cmd_set_own(&mut self, ports: &mut dyn GridPorts, index: i64) -> CommandOutcome {
        let Some(own) = self.stored(ports, index) else {
            return CommandOutcome::nothing();
        };
        let template = own.template();
        if !template.fits() {
            return CommandOutcome::nothing();
        }
        self.cmd_apply_grid_template(ports, &template)
    }

    /// Whether the grid is a Fixed Grid none of the templates is (upstream
    /// `is_grid_fixed_custom`).
    pub fn is_grid_fixed_custom(&self, ports: &mut dyn GridPorts) -> bool {
        self.is_fixed && !self.is_shaped_as_any(ports)
    }

    /// Whether the grid is one no template holds, so it can be saved (upstream
    /// `can_save`).
    pub fn can_save(&self, ports: &mut dyn GridPorts) -> bool {
        self.is_grid_fixed_custom(ports)
    }

    /// Whether the grid is any template at all, built-in or the user's
    /// (upstream `_shaped_as_any`).
    pub fn is_shaped_as_any(&self, ports: &mut dyn GridPorts) -> bool {
        grid_templates()
            .iter()
            .any(|(_, template)| self.is_grid_shaped_as(template))
            || self
                .own(ports)
                .iter()
                .any(|(_, own)| self.is_grid_shaped_as(&own.template()))
    }

    /// The name to suggest when saving this grid (upstream `_new_name`): its
    /// big cells and its small ones, or its size; with `(2)`, `(3)`… after it
    /// when a built-in or a saved template already has that name.
    pub fn new_name(&self, ports: &mut dyn GridPorts, template: &GridTemplate) -> String {
        let name = if template.big.is_empty() {
            format!("{}x{}", template.cols, template.rows)
        } else {
            format!("{} + {}", template.big.len(), template.small_count())
        };

        let mut taken: BTreeSet<String> = grid_templates()
            .iter()
            .map(|(name, _)| (*name).to_owned())
            .collect();
        for own in ports.templates().iter() {
            taken.insert(own.name.clone());
        }

        let mut number = 2;
        let mut unique = name.clone();
        while taken.contains(&unique) {
            unique = format!("{name} ({number})");
            number += 1;
        }
        unique
    }

    /// The grid saved as a template under a name (upstream `cmd_save`).
    ///
    /// The name comes from the shell's own dialog: an empty one is accepted
    /// here exactly as upstream's manager accepts it, and it is the dialog's
    /// job to refuse it (`MAX_TEMPLATE_NAME_LEN`, never blank) — see ADR
    /// `0025`.
    pub fn cmd_save(&mut self, ports: &mut dyn GridPorts) -> CommandOutcome {
        let Some(template) = self.grid_template_now() else {
            return CommandOutcome::nothing();
        };

        let initial = self.new_name(ports, &template);
        let Some(name) = ports.ask_name("Save as Template", &initial) else {
            return CommandOutcome::nothing();
        };

        let templates = ports.templates();
        if templates.iter().any(|own| own.name == name) {
            let prompt = replace_prompt(&name);
            match ports.confirm(&prompt) {
                ConfirmReply::Yes => {}
                ConfirmReply::No => return CommandOutcome::nothing(),
                ConfirmReply::Ask => {
                    self.events.clear();
                    return CommandOutcome::asked(prompt);
                }
            }
        }

        let saved = templates.added(OwnGridTemplate::new(
            name,
            template.cols,
            template.rows,
            template.big.clone(),
        ));
        self.save_templates(ports, saved);
        CommandOutcome::done(false)
    }

    /// The template at this index deleted, asking first (upstream
    /// `cmd_delete`).
    pub fn cmd_delete(&mut self, ports: &mut dyn GridPorts, index: i64) -> CommandOutcome {
        let Some(own) = self.stored(ports, index) else {
            return CommandOutcome::nothing();
        };

        let prompt = ConfirmPrompt {
            title: "Delete Template".to_owned(),
            message: format!("Delete the template \u{201c}{}\u{201d}?", own.name),
            confirm_label: "Delete".to_owned(),
            info: None,
            is_destructive: true,
            icon_warning: false,
        };
        match ports.confirm(&prompt) {
            ConfirmReply::Yes => {}
            ConfirmReply::No => return CommandOutcome::nothing(),
            ConfirmReply::Ask => {
                self.events.clear();
                return CommandOutcome::asked(prompt);
            }
        }

        let remaining = ports.templates().removed(index);
        if remaining.is_empty() {
            self.events.push(TraceEvent::SettingsReset);
            ports.reset_templates();
        } else {
            self.save_templates(ports, remaining);
        }
        CommandOutcome::done(false)
    }

    /// Every template of the user's deleted, asking first (upstream
    /// `cmd_delete_all`): the built-in ones stay, so the key goes back to its
    /// default.
    pub fn cmd_delete_all(&mut self, ports: &mut dyn GridPorts) -> CommandOutcome {
        let count = self.own(ports).len() as i64;
        if count == 0 {
            return CommandOutcome::nothing();
        }

        let prompt = ConfirmPrompt {
            title: "Delete Templates".to_owned(),
            message: format!("Delete all {count} of your templates?"),
            confirm_label: "Delete All".to_owned(),
            info: Some("The built-in ones stay.".to_owned()),
            is_destructive: true,
            icon_warning: false,
        };
        match ports.confirm(&prompt) {
            ConfirmReply::Yes => {}
            ConfirmReply::No => return CommandOutcome::nothing(),
            ConfirmReply::Ask => {
                self.events.clear();
                return CommandOutcome::asked(prompt);
            }
        }

        ports.reset_templates();
        self.events.push(TraceEvent::SettingsReset);
        CommandOutcome::done(false)
    }

    /// The user's templates as a menu (upstream `menu_generator_own`): one row
    /// each, carrying its store index.
    pub fn menu_generator_own(&self, ports: &mut dyn GridPorts) -> Vec<OwnTemplateMenuItem> {
        self.own(ports)
            .into_iter()
            .map(|(index, own)| {
                let icon = ports.icon_for(&own.template());
                OwnTemplateMenuItem {
                    title: own.name,
                    icon,
                    func: ("set_own_grid_template".to_owned(), index),
                    check_if: ("is_own_grid_template".to_owned(), index),
                }
            })
            .collect()
    }

    /// The delete submenu (upstream `menu_generator_delete`): one row each, and
    /// — with more than one to delete — the rule and Delete All.
    pub fn menu_generator_delete(
        &self,
        ports: &mut dyn GridPorts,
    ) -> Vec<DeleteTemplateMenuItem> {
        let own = self.own(ports);
        let mut items: Vec<DeleteTemplateMenuItem> = own
            .iter()
            .map(|(index, template)| DeleteTemplateMenuItem::Template {
                title: template.name.clone(),
                icon: ports.icon_for(&template.template()),
                func: ("delete_grid_template".to_owned(), *index),
            })
            .collect();

        // With one, deleting it is deleting all.
        if own.len() > 1 {
            items.push(DeleteTemplateMenuItem::Separator);
            items.push(DeleteTemplateMenuItem::DeleteAll);
        }

        items
    }

    // -----------------------------------------------------------------
    // The pieces the commands share
    // -----------------------------------------------------------------

    /// `_set_span`, as upstream writes it: the undo block around the change,
    /// `layout_changed` inside it on success and nothing on failure.
    fn set_span_with_undo(&mut self, video_id: &str, rowspan: i64, colspan: i64) -> bool {
        self.events.push(TraceEvent::UndoBegin);
        let changed = self.set_span(video_id, rowspan, colspan);
        if changed {
            self.events.push(TraceEvent::LayoutChanged);
        }
        self.events.push(TraceEvent::UndoEnd);
        changed
    }

    /// The span, with the signed bounds checked before any cast.
    fn set_span(&mut self, video_id: &str, rowspan: i64, colspan: i64) -> bool {
        if rowspan < 1 || colspan < 1 {
            return false;
        }
        self.grid
            .set_span(video_id, rowspan as usize, colspan as usize)
    }

    /// Whether a place is one a cell could have: in the grid, from nought.
    fn place_fits(&self, row: i64, col: i64, rowspan: i64, colspan: i64) -> bool {
        row >= 0
            && col >= 0
            && rowspan >= 1
            && colspan >= 1
            && rowspan <= self.grid.max_rows as i64 - row
            && colspan <= self.grid.max_cols as i64 - col
    }

    /// The place, with the signed bounds checked before any cast.
    fn place(
        &mut self,
        video_id: &str,
        row: i64,
        col: i64,
        rowspan: i64,
        colspan: i64,
    ) -> bool {
        if !self.place_fits(row, col, rowspan, colspan) {
            return false;
        }
        self.grid.place(
            video_id,
            row as usize,
            col as usize,
            rowspan as usize,
            colspan as usize,
        )
    }

    /// The grid resized to this size, the videos that fit moved into what is
    /// left, the ones that do not returned.
    ///
    /// Upstream's `GridLayout.resize` skips empty cells (a preallocated place
    /// with no video is not a cell there), so they are dropped first here too;
    /// `preallocate` still shows every place of the new grid.
    fn resize_grid(
        &mut self,
        rows: i64,
        cols: i64,
        preallocate: Option<bool>,
    ) -> Vec<String> {
        self.grid.cells.retain(|cell| !cell.video_id.is_empty());
        self.grid.resize(
            rows.max(1) as usize,
            cols.max(1) as usize,
            preallocate,
        )
    }

    /// The playlist's own size (upstream `cmd_resize_fixed_grid`'s two
    /// `PlaylistSettings().set` calls).
    fn keep_size(&mut self, ports: &mut dyn GridPorts, rows: i64, cols: i64) {
        ports.set_playlist_setting("playlist/grid_rows", PlayValue::Number(rows));
        self.events.push(TraceEvent::PlaySetting {
            key: "playlist/grid_rows".to_owned(),
            value: PlayValue::Number(rows),
        });
        ports.set_playlist_setting("playlist/grid_cols", PlayValue::Number(cols));
        self.events.push(TraceEvent::PlaySetting {
            key: "playlist/grid_cols".to_owned(),
            value: PlayValue::Number(cols),
        });
    }

    /// The playlist's own values: a Fixed Grid of this size (upstream
    /// `_keep_fixed`).
    fn keep_fixed(&mut self, ports: &mut dyn GridPorts, rows: i64, cols: i64) {
        ports.set_playlist_setting(
            "playlist/grid_mode",
            PlayValue::Text("fixed".to_owned()),
        );
        self.events.push(TraceEvent::PlaySetting {
            key: "playlist/grid_mode".to_owned(),
            value: PlayValue::Text("fixed".to_owned()),
        });
        ports.set_playlist_setting("playlist/grid_rows", PlayValue::Number(rows));
        self.events.push(TraceEvent::PlaySetting {
            key: "playlist/grid_rows".to_owned(),
            value: PlayValue::Number(rows),
        });
        ports.set_playlist_setting("playlist/grid_cols", PlayValue::Number(cols));
        self.events.push(TraceEvent::PlaySetting {
            key: "playlist/grid_cols".to_owned(),
            value: PlayValue::Number(cols),
        });
    }

    /// The ids of these videos among the open ones, in the open order they are
    /// in (upstream `video_blocks.blocks_for_ids`).
    pub fn blocks_for_ids(&self, ids: &[String]) -> Vec<String> {
        let wanted: BTreeSet<&String> = ids.iter().collect();
        self.video_ids
            .iter()
            .filter(|video_id| wanted.contains(video_id))
            .cloned()
            .collect()
    }

    /// Close these videos: out of the open list, out of the grid, and the shell
    /// closes their blocks.
    fn close_blocks(&mut self, ports: &mut dyn GridPorts, ids: &[String]) {
        self.events
            .push(TraceEvent::RemoveVideoBlocks(ids.to_vec()));
        self.video_ids.retain(|video_id| !ids.contains(video_id));
        for video_id in ids {
            self.grid.remove(video_id);
        }
        ports.close_video_blocks(ids);
    }

    /// The templates saved, as a settings write.
    fn save_templates(&mut self, ports: &mut dyn GridPorts, templates: OwnGridTemplates) {
        self.events
            .push(TraceEvent::SettingsSet(templates.root.clone()));
        ports.set_templates(templates);
    }

    /// The step's video: the one named, else the active one — and only when the
    /// cells can be sized at all (upstream `_step_target`).
    fn step_target(&self, video_id: Option<&str>) -> Option<String> {
        let video_id = video_id
            .map(str::to_owned)
            .filter(|video_id| !video_id.is_empty())
            .or_else(|| self.active_id.clone())?;
        if !self.is_grid_cell_sizable() {
            return None;
        }
        Some(video_id)
    }

    /// The warning the user sees when a cell has nowhere to grow to, and the
    /// text of it.
    fn warn_no_room(&mut self) -> String {
        let message = "No room in the grid to make the cell bigger.".to_owned();
        self.events
            .push(TraceEvent::Warning(message.clone()));
        message
    }
}

/// The overflow question (upstream `_confirm_overflow`): `capacity` places,
/// `count` videos that would go.
fn overflow_prompt(capacity: i64, count: i64) -> ConfirmPrompt {
    ConfirmPrompt {
        title: "Set grid size".to_owned(),
        message: format!("Close {} videos?", count_txt(count)),
        confirm_label: "Close Videos".to_owned(),
        info: Some(format!(
            "This grid holds {} videos.",
            count_txt(capacity)
        )),
        is_destructive: true,
        icon_warning: true,
    }
}

/// The "there is one of that name" question (upstream `_confirm_replace`).
fn replace_prompt(name: &str) -> ConfirmPrompt {
    ConfirmPrompt {
        title: "Save as Template".to_owned(),
        message: format!("There is a template \u{201c}{name}\u{201d} already."),
        confirm_label: "Replace".to_owned(),
        info: Some("Replace it with this grid?".to_owned()),
        is_destructive: false,
        icon_warning: false,
    }
}

/// The steps' names, in upstream's order.
pub fn step_names() -> Vec<&'static str> {
    CELL_STEPS.iter().map(|(step, _, _)| *step).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::grid::GridCell;

    fn four_videos() -> GridLayout {
        GridLayout::new(
            3,
            3,
            false,
            vec![
                GridCell::new("v1", 0, 0),
                GridCell::new("v2", 0, 1),
                GridCell::new("v3", 1, 0),
                GridCell::new("v4", 1, 1),
            ],
        )
    }

    fn controller() -> GridTemplatesController {
        GridTemplatesController::new(
            four_videos(),
            true,
            "fixed",
            vec!["v1".to_owned(), "v2".to_owned(), "v3".to_owned(), "v4".to_owned()],
            Some("v1".to_owned()),
        )
    }

    #[derive(Default)]
    struct Ports {
        templates: OwnGridTemplates,
        answers: Vec<bool>,
        prompts: Vec<ConfirmPrompt>,
        names: Vec<Option<String>>,
        closed: Vec<String>,
        settings: Vec<(String, PlayValue)>,
    }

    impl GridPorts for Ports {
        fn templates(&mut self) -> OwnGridTemplates {
            self.templates.clone()
        }
        fn set_templates(&mut self, templates: OwnGridTemplates) {
            self.templates = templates;
        }
        fn reset_templates(&mut self) {
            self.templates = OwnGridTemplates::new();
        }
        fn confirm(&mut self, prompt: &ConfirmPrompt) -> ConfirmReply {
            self.prompts.push(prompt.clone());
            if self.answers.is_empty() {
                ConfirmReply::No
            } else if self.answers.remove(0) {
                ConfirmReply::Yes
            } else {
                ConfirmReply::No
            }
        }
        fn ask_name(&mut self, _title: &str, _initial: &str) -> Option<String> {
            self.names.pop().flatten()
        }
        fn close_video_blocks(&mut self, ids: &[String]) {
            self.closed.extend(ids.iter().cloned());
        }
        fn set_playlist_setting(&mut self, key: &str, value: PlayValue) {
            self.settings.push((key.to_owned(), value));
        }
    }

    #[test]
    fn a_cancelled_overflow_leaves_everything_alone() {
        let mut grid = controller();
        let mut ports = Ports::default();
        let template = built_in("1 + 2").expect("1 + 2").clone();

        let outcome = grid.cmd_apply_grid_template(&mut ports, &template);

        assert!(!outcome.result);
        assert_eq!(outcome.pending, None);
        assert!(grid.events.is_empty());
        assert_eq!(grid.grid.cells.len(), 4);
        assert_eq!(grid.video_ids.len(), 4);
        assert_eq!(ports.closed, Vec::<String>::new());
        assert_eq!(ports.prompts.len(), 1);
        assert_eq!(ports.prompts[0].message, "Close 1 videos?");
        assert_eq!(ports.prompts[0].info.as_deref(), Some("This grid holds 3 videos."));
    }

    #[test]
    fn a_confirmed_overflow_closes_exactly_the_extra_videos() {
        let mut grid = controller();
        let mut ports = Ports {
            answers: vec![true],
            ..Ports::default()
        };
        let template = built_in("1 + 2").expect("1 + 2").clone();

        let outcome = grid.cmd_apply_grid_template(&mut ports, &template);

        assert!(outcome.changed);
        assert_eq!(grid.video_ids, vec!["v1", "v2", "v3"]);
        assert_eq!(ports.closed, vec!["v4"]);
        assert_eq!(grid.grid.max_cols, 3);
        assert_eq!(grid.grid.max_rows, 2);
        assert_eq!(
            grid.grid.cells,
            vec![
                GridCell::spanning("v1", 0, 0, 2, 2),
                GridCell::spanning("v2", 0, 2, 1, 1),
                GridCell::spanning("v3", 1, 2, 1, 1),
            ]
        );
        // The three playlist values, in upstream's order.
        assert_eq!(
            ports.settings,
            vec![
                ("playlist/grid_mode".to_owned(), PlayValue::Text("fixed".to_owned())),
                ("playlist/grid_rows".to_owned(), PlayValue::Number(2)),
                ("playlist/grid_cols".to_owned(), PlayValue::Number(3)),
            ]
        );
    }

    #[test]
    fn asking_for_the_answer_applies_nothing() {
        struct AskPorts(Ports);
        impl GridPorts for AskPorts {
            fn templates(&mut self) -> OwnGridTemplates {
                self.0.templates.clone()
            }
            fn set_templates(&mut self, templates: OwnGridTemplates) {
                self.0.templates = templates;
            }
            fn reset_templates(&mut self) {
                self.0.templates = OwnGridTemplates::new();
            }
            fn confirm(&mut self, prompt: &ConfirmPrompt) -> ConfirmReply {
                self.0.prompts.push(prompt.clone());
                ConfirmReply::Ask
            }
            fn ask_name(&mut self, _title: &str, _initial: &str) -> Option<String> {
                None
            }
            fn close_video_blocks(&mut self, ids: &[String]) {
                self.0.closed.extend(ids.iter().cloned());
            }
            fn set_playlist_setting(&mut self, key: &str, value: PlayValue) {
                self.0.settings.push((key.to_owned(), value));
            }
        }

        let mut grid = controller();
        let mut ports = AskPorts(Ports::default());
        let template = built_in("1 + 2").expect("1 + 2").clone();

        let outcome = grid.cmd_apply_grid_template(&mut ports, &template);

        assert_eq!(outcome.pending.as_ref().map(|p| p.message.as_str()), Some("Close 1 videos?"));
        assert!(grid.events.is_empty());
        assert_eq!(grid.video_ids.len(), 4);
        assert!(ports.0.settings.is_empty());
        assert!(ports.0.closed.is_empty());
    }

    #[test]
    fn a_resize_that_would_close_videos_puts_the_grid_back_on_cancel() {
        let mut grid = controller();
        let mut ports = Ports::default();

        let outcome = grid.resize_fixed_internal(&mut ports, 1, 1, false);

        assert!(!outcome.result);
        assert_eq!(grid.grid.max_rows, 3);
        assert_eq!(grid.grid.max_cols, 3);
        assert_eq!(grid.grid.cells.len(), 4);
        assert_eq!(grid.video_ids.len(), 4);
        assert!(grid.events.is_empty());
        assert_eq!(ports.prompts[0].info.as_deref(), Some("This grid holds 1 videos."));
        assert_eq!(ports.prompts[0].message, "Close 3 videos?");
    }

    #[test]
    fn the_public_resize_refuses_what_would_close_a_video_and_says_nothing() {
        let mut grid = controller();
        let mut ports = Ports::default();

        let refused = grid.cmd_resize_fixed_grid(&mut ports, 1, 1);
        assert!(!refused.result);
        assert!(grid.events.is_empty());
        assert!(ports.prompts.is_empty());

        let done = grid.cmd_resize_fixed_grid(&mut ports, 4, 3);
        assert!(done.result);
        assert_eq!((grid.grid.max_rows, grid.grid.max_cols), (4, 3));
        assert_eq!(grid.events.len(), 5);
    }

    #[test]
    fn a_merge_warns_after_its_undo_block_when_there_is_no_room() {
        let mut grid = controller();
        let mut ports = Ports::default();

        let outcome = grid.cmd_set_grid_cell_span(&mut ports, "v1", 3, 3);

        assert!(!outcome.changed);
        assert_eq!(
            outcome.notice.as_deref(),
            Some("No room in the grid to make the cell bigger.")
        );
        assert_eq!(
            grid.events,
            vec![
                TraceEvent::UndoBegin,
                TraceEvent::UndoEnd,
                TraceEvent::Warning("No room in the grid to make the cell bigger.".to_owned()),
            ]
        );
    }

    #[test]
    fn a_span_that_is_already_there_does_nothing_at_all() {
        let mut grid = controller();
        let mut ports = Ports::default();

        let outcome = grid.cmd_set_grid_cell_span(&mut ports, "v1", 1, 1);

        assert!(!outcome.changed);
        assert!(grid.events.is_empty());
        assert_eq!(outcome.notice, None);
    }

    #[test]
    fn negative_and_zero_spans_never_reach_the_grid() {
        let mut grid = controller();
        let mut ports = Ports::default();

        for (rowspan, colspan) in [(0, 1), (1, 0), (-1, 1), (1, -1)] {
            assert!(!grid.can_set_grid_cell_span("v1", rowspan, colspan));
            let outcome = grid.cmd_set_grid_cell_span(&mut ports, "v1", rowspan, colspan);
            assert!(!outcome.changed);
        }
        // And the grid was never resized by a cast of -1.
        assert_eq!((grid.grid.max_rows, grid.grid.max_cols), (3, 3));
        assert_eq!(grid.grid.cells[0], GridCell::new("v1", 0, 0));
    }

    #[test]
    fn a_negative_place_is_not_a_place() {
        let mut grid = controller();
        let mut ports = Ports::default();

        assert!(!grid.can_place_grid_cell("v1", -1, 0, 1, 1));
        assert!(!grid.can_place_grid_cell("v1", 0, -1, 1, 1));
        assert!(!grid.can_place_grid_cell("v1", 0, 0, 0, 1));
        let outcome = grid.cmd_place_grid_cell(&mut ports, "v1", -1, 0, 1, 1);
        assert!(!outcome.result);
        // The undo block still runs, as upstream's does.
        assert_eq!(grid.events, vec![TraceEvent::UndoBegin, TraceEvent::UndoEnd]);
    }

    #[test]
    fn saving_names_the_grid_the_way_upstream_names_it() {
        let mut ports = Ports::default();
        let mut grid = controller();

        assert_eq!(
            grid.new_name(&mut ports, &GridTemplate::new(3, 3, vec![])),
            "3x3"
        );
        assert_eq!(
            grid.new_name(&mut ports, &GridTemplate::new(3, 2, vec![[0, 0, 2, 2]])),
            // A built-in's own name is taken, so the suggestion is numbered.
            "1 + 2 (2)"
        );
        // A 3x3 grid with one 2x2 big cell has five small cells: "1 + 5", which
        // is a built-in too.
        assert_eq!(
            grid.new_name(&mut ports, &GridTemplate::new(3, 3, vec![[0, 0, 2, 2]])),
            "1 + 5 (2)"
        );

        // A saved name is taken too.
        ports.templates = OwnGridTemplates::from_list(vec![OwnGridTemplate::new("3x3", 3, 3, vec![])]);
        assert_eq!(
            grid.new_name(&mut ports, &GridTemplate::new(3, 3, vec![])),
            "3x3 (2)"
        );

        // And the grid's own shape.
        grid.grid = four_videos();
        let current = grid.grid_template_now().expect("a Fixed grid");
        assert_eq!(current.cols, 3);
        assert_eq!(current.rows, 3);
        assert!(current.big.is_empty());
    }

    #[test]
    fn a_saved_template_is_the_grid_it_was_saved_from() {
        let mut grid = controller();
        grid.grid.apply_template(built_in("1 + 5").expect("1 + 5"), &grid.video_ids.clone());
        let mut ports = Ports {
            names: vec![Some("Mine".to_owned())],
            ..Ports::default()
        };

        let outcome = grid.cmd_save(&mut ports);
        assert!(outcome.changed);
        assert_eq!(ports.templates.root.len(), 1);
        assert_eq!(ports.templates.root[0].name, "Mine");
        assert_eq!(ports.templates.root[0].big, vec![[0, 0, 2, 2]]);
        assert_eq!(ports.templates.root[0].cols, 3);
    }

    #[test]
    fn deleting_the_last_template_resets_the_key() {
        let mut grid = controller();
        let mut ports = Ports {
            answers: vec![true],
            templates: OwnGridTemplates::from_list(vec![OwnGridTemplate::new("A", 2, 2, vec![])]),
            ..Ports::default()
        };

        let outcome = grid.cmd_delete(&mut ports, 0);

        assert!(outcome.changed);
        assert_eq!(ports.templates, OwnGridTemplates::new());
        assert_eq!(grid.events, vec![TraceEvent::SettingsReset]);
    }

    #[test]
    fn the_delete_all_row_only_appears_with_more_than_one() {
        let grid = controller();
        let mut ports = Ports::default();

        assert!(grid.menu_generator_delete(&mut ports).is_empty());

        ports.templates = OwnGridTemplates::from_list(vec![OwnGridTemplate::new("A", 2, 2, vec![])]);
        let one = grid.menu_generator_delete(&mut ports);
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].to_json()["title"], json!("A"));

        ports.templates = OwnGridTemplates::from_list(vec![
            OwnGridTemplate::new("A", 2, 2, vec![]),
            OwnGridTemplate::new("B", 3, 3, vec![]),
        ]);
        let two = grid.menu_generator_delete(&mut ports);
        assert_eq!(two.len(), 4);
        assert_eq!(two[2], DeleteTemplateMenuItem::Separator);
        assert_eq!(
            two[3],
            DeleteTemplateMenuItem::DeleteAll
        );
        assert_eq!(two[3].to_json()["title"], json!("Delete All"));
    }

    #[test]
    fn the_own_menu_carries_each_templates_store_index() {
        let grid = controller();
        let mut ports = Ports {
            templates: OwnGridTemplates::from_list(vec![
                OwnGridTemplate::new("A", 2, 2, vec![]),
                // Not a grid: skipped, but it keeps index 1.
                OwnGridTemplate::new("Broken", 3, 3, vec![[0, 0, 2, 2], [1, 1, 1, 1]]),
                OwnGridTemplate::new("B", 2, 2, vec![[0, 0, 2, 2]]),
            ]),
            ..Ports::default()
        };

        let menu = grid.menu_generator_own(&mut ports);
        assert_eq!(menu.len(), 2);
        assert_eq!(menu[0].func.1, 0);
        assert_eq!(menu[1].func.1, 2);
        assert_eq!(menu[1].icon, "icon:2x2:1");
        // The grid is 3x3 with no big cell, so none of them is it.
        assert!(!grid.is_own(&mut ports, 0));
        assert!(!grid.is_own(&mut ports, 1));
        assert!(!grid.is_own(&mut ports, 2));
        assert!(!grid.is_own(&mut ports, 99));
    }
}
