//! Grid templates and grid structure editing (P3.2, issue #26): upstream's
//! `GridTemplate` presets, the user's own templates, and the commands that
//! merge, split, move and resize a Fixed Grid's cells, GPL-3.0-or-later.
//!
//! # What is here, and what it reuses
//!
//! The geometry is **not** here: issue #10's
//! [`GridLayout`](crate::layout::grid::GridLayout) is the grid, and
//! [`layout_ext::GridTemplateLayoutExt`] adds the two template methods it left
//! out (`apply_template`, `is_template`) without touching it. This module adds
//! three things on top:
//!
//! - [`template`]: `GridTemplate`, the six built-in presets, `MAX_FIXED_SIZE`,
//!   the cell-size steps and upstream's `count_txt`.
//! - [`own_templates`]: the user's saved templates (`player/grid_templates` in
//!   the global settings), validated and edited the way upstream edits them.
//! - [`controller`]: upstream's `GridManager` big-cell/resize/template
//!   commands and its `GridTemplatesManager`, over the grid above, with every
//!   outside effect behind [`controller::GridPorts`].
//!
//! # Where the templates live
//!
//! In **global settings**, under `player/grid_templates`, as a JSON array —
//! never in a `.gpls` (upstream's `Playlist` model has no template field). A
//! template saved from one playlist is offered in every other one, and the
//! built-in six are always offered.
//!
//! # A plain 2×2 is not a template
//!
//! Upstream's six built-ins are **big-cell presets** named by how many big cells
//! and small ones they have (`"1 + 2"` … `"2 + 8"`). A `2×2` or `3×3` grid with
//! no big cell is just a size: it is made with Choose Size… (the rows/columns
//! dialog), it is saved as `"3x3"` when the user wants it back, and it is not
//! one of the six.

pub mod bridge;
pub mod controller;
pub mod layout_ext;
pub mod own_templates;
pub mod session;
pub mod template;

pub use controller::{
    CommandOutcome, ConfirmPrompt, ConfirmReply, GridPorts, GridTemplatesController, PlayValue,
    TraceEvent,
};
pub use layout_ext::GridTemplateLayoutExt;
pub use own_templates::{OwnGridTemplate, OwnGridTemplates, TemplatesError};
pub use session::GridSession;
pub use template::{CELL_STEPS, GridTemplate, MAX_FIXED_SIZE, TEMPLATE_SETTING};
