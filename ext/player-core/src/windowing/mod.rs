//! Native window behaviors (P1.8, issue #14): window titles, keeping the Mac
//! awake while videos play, the cursor auto-hide policy, pausing while the
//! window is away, and the visibility policy behind hidden-cell rendering.
//!
//! Everything here is pure Rust except the platform calls behind the
//! [`power::PowerAssertions`] seam and the AppKit cursor of
//! [`crate::platform::macos::cursor`], so the whole behavior is covered by
//! `cargo test` with no window, no libmpv and no Mac:
//!
//! - [`title`] — upstream's `window_title`, `video_name`, `video_shown_alone`
//!   and the title push, with the change-only rule (golden:
//!   `tests/fixtures/windowing/window_title_oracle.json`).
//! - [`power`] — upstream's `KeepAwakeMode` machine (none / sleep / screen)
//!   over IOKit assertions, new one held before the old is let go.
//! - [`cursor`] — upstream's `mouse_hide.py` policy, strictly balanced.
//! - [`minimize`] — upstream's `pause_minimized`, pausing only what plays and
//!   resuming only what the app paused.
//! - [`bridge`] — the `Windowing` module TSX imports.
//!
//! Hidden cells are already handled by the render layer
//! ([`crate::render::source::VideoSource::set_visible`] sends
//! `skip_rendering = 1` and `block_for_target_time = 0`, and a cell coming
//! back owes a frame at once), so this module only carries the policy the
//! layout and the window report.

pub mod bridge;
pub mod cursor;
pub mod minimize;
pub mod power;
pub mod title;

pub use bridge::{CursorStateView, PlatformCursor, Windowing};
pub use cursor::{
    CursorAction, CursorBackend, CursorContext, CursorExecutor, CursorHidePolicy, CursorIdleAction,
    CursorReconcile, NoopCursorBackend, DEFAULT_HIDE_TIMEOUT_MS, MAX_HIDE_TIMEOUT_MS,
};
pub use minimize::{
    DEFAULT_PAUSE_MINIMIZED, MinimizeOutcome, PauseMinimized, SessionPlayback,
};
pub use power::{
    INHIBIT_REASON, KeepAwake, KeepAwakeMode, NoopPowerAssertions, PowerAssertions, PowerError,
    keep_awake_mode,
};
pub use title::{
    DEFAULT_APP_NAME, TitleBlockInput, TitleInput, WindowTitleController, WindowTitleUpdate,
    display_title_from_template, video_name, video_shown_alone, window_title_qt_template,
};

/// How long a cell that comes back on screen may take to show its picture
/// again (SPEC §8.5; upstream `docs/findings/MPV.md:131-132`: "Hidden cells
/// … are drawn again 50 ms after they show").
pub const RESUME_BUDGET_MS: u64 = 50;

/// Whether a cell is on screen for the renderer: its layout says it shows and
/// the window is not away (minimized or hidden).
///
/// A hidden cell drains mpv's frames with `skip_rendering` instead of drawing
/// and uploading them; a cell that becomes visible again owes a frame at once
/// (`VideoSource::set_visible` sets the redraw flag), inside
/// [`RESUME_BUDGET_MS`].
pub fn cell_visible(window_away: bool, visible_in_layout: bool) -> bool {
    !window_away && visible_in_layout
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_is_visible_only_while_its_window_is() {
        assert!(cell_visible(false, true));
        assert!(!cell_visible(false, false), "hidden by the layout");
        assert!(!cell_visible(true, true), "the window is away");
        assert!(!cell_visible(true, false));
    }

    #[test]
    fn the_resume_budget_is_upstreams_fifty_milliseconds() {
        assert_eq!(RESUME_BUDGET_MS, 50);
    }
}
