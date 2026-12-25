//! The cell overlay (P1.6, issue #12): the playlist-wide rules upstream keeps
//! in `gridplayer/models/overlay_rules.py`, the four size-adaptive layouts, the
//! marks a cell keeps with its controls gone, the overlay's visibility over
//! time, the buffering detector, and the mouse / trackpad bindings — as pure
//! Rust, plus the `OverlayEngine` nshm TSX calls.
//!
//! Nothing here touches libmpv, the GPU or a window: the module decides
//! *what* a cell's overlay shows and *when*, and the shell
//! (`src/features/overlay/`) draws it from `src/ui` controls.
//!
//! # Modules
//!
//! - [`rules`] — `OverlayRules`, its three enums, the 13 settings and the
//!   legacy migration. Oracle-proved against upstream (`tests/overlay_oracle.rs`).
//! - [`layout`] — [`layout::layout_for`]: Full / Compact / Strip / Mini, with
//!   the 16 px slack that stops a dragged grid line flickering.
//! - [`marks`] — [`marks::active_marks`] and [`marks::has_trace`]: what stays
//!   when the controls go, and why.
//! - [`visibility`] — [`visibility::reduce`]: the delay, the timeout,
//!   `overlay_keep_pointed`, the click that ends a rest, the 500 ms leave.
//! - [`loading`] — [`loading::reduce`]: time standing still for a second
//!   while playing, the buffering spinner's only trigger.
//! - [`time`] — [`time::get_time_txt`] and [`time::progress_txt`]: the times
//!   the overlay prints.
//! - [`input`] — the default mouse sequences, the wheel-notch accumulator and
//!   the two `disable_mouse_*` guards.
//! - [`bridge`] — the `OverlayEngine` nshm (`registry.module::<OverlayEngine>()`).
//!
//! # Why the state machines take virtual milliseconds
//!
//! Every timing decision here is a reducer over `now_ms`, given by the caller.
//! That is what lets `cargo test` prove a 300 ms delay, a 3 s timeout and a
//! 500 ms leave without sleeping, and lets `nsh test` drive the same reducer
//! from a manual clock (`open(..., { clock })`) with no real waiting either.
//! The TSX side owns the one `setTimeout` per cell and always asks this module
//! for the next deadline to sleep until.

pub mod bridge;
pub mod input;
pub mod layout;
pub mod loading;
pub mod marks;
pub mod rules;
pub mod time;
pub mod visibility;

pub use bridge::OverlayEngine;
pub use input::{
    HeldModifiers, MouseAction, MouseEventKind, MouseGuards, POINTS_PER_NOTCH, WHEEL_NOTCH,
    WHEEL_PAUSE_MS, WheelDeltaMode, WheelDirection, WheelNotchState, WheelResult, WheelTurn,
    action_for_sequence, is_mouse_event_enabled, wheel_notches,
};
pub use layout::{LAYOUT_SLACK_PX, OverlayTier, layout_for, tier_parts};
pub use loading::{
    StallContext, StallEvent, StallState, WAIT_FRAMES, WAIT_SHOWN_AFTER_MS, reduce as stall_reduce,
    wait_ms,
};
pub use marks::{
    CellMarkState, OverlayMode, StatusMark, TraceState, active_marks, format_g, has_trace,
    is_border_wanted, is_line_shown_alone,
};
pub use rules::{
    OVERLAY_SETTINGS, OverlayMark, OverlayPart, OverlayRules, OverlaySettingDefault,
    OverlaySettings, OverlayShow, overlay_from_legacy,
};
pub use time::{get_time_txt, progress_txt, timestamp_txt};
pub use visibility::{LEAVE_HIDE_MS, OverlayEvent, OverlayState, reduce as overlay_reduce};
