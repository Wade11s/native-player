//! One cell's overlay visibility over time (P1.6, issue #12): the Rust twin of
//! upstream's `OverlayHover` (`widgets/video_block_hover.py`) plus the
//! show/hide/timer half of `VideoBlock` (`widgets/video_block.py:1570-1720`).
//!
//! It is a **reducer over virtual milliseconds**: every call takes `now_ms`
//! from the caller's clock and never reads a real clock or sleeps, so
//! `cargo test` proves the whole timing model — the delay before showing, the
//! hide timeout, the pointer keeping it up, a click ending that, the 500 ms
//! leave — without waiting, and the TSX controller drives the same reducer
//! from `setTimeout` deadlines a manual `clock` moves deterministically.
//!
//! The transitions, as upstream has them:
//!
//! | Event | Result |
//! |---|---|
//! | pointer moves onto/over the cell, `overlay_show = pointer`, overlay not up | a delay timer starts (`delay_ms`); when it fires with the pointer still on the cell, the overlay shows |
//! | the same, overlay already up (or `delay_ms = 0`) | the overlay shows (and its hide timer restarts) |
//! | pointer moves, `overlay_show = always` | shows at once, no hide timer |
//! | pointer moves, `overlay_show = never` | nothing |
//! | hide timer fires, pointer resting on the controls and not clicked since | the timer restarts: it stays up (`overlay_keep_pointed`) |
//! | the same, otherwise | the overlay hides, keeping its trace (line/marks/border/spinner) |
//! | a click on a control | the pointer's rest is used up: the next timeout hides it |
//! | pointer leaves the cell | 500 ms later it hides; coming back cancels that |
//! | a video loads / a list moves on / it pauses or stops | `overlay_on_load` (or `always`, or the pointer already on it) shows it; otherwise it just refreshes the trace |
//!
//! Upstream *polls* for the pointer being gone every 100 ms because a hardware
//! overlay is a window of its own and Qt's leave events cannot be trusted
//! there (`video_block_hover.py:9-17`). Our overlay is a layer inside the same
//! view tree, where #5 measured `onMouseEnter`/`onMouseLeave` firing exactly
//! (`docs/spike/p0.4-input-and-overlay.md` §3), so `PointerLeave` replaces the
//! polling and the same 500 ms remains.

use serde::{Deserialize, Serialize};

use super::rules::OverlayRules;

/// How long after the pointer is gone the overlay goes
/// (`video_block_hover.py:26`).
pub const LEAVE_HIDE_MS: i64 = 500;

/// One cell's overlay state, all the reducer needs to go on. Serialized to
/// and from TSX as JSON; every field is a plain number, boolean or missing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverlayState {
    /// The controls are shown.
    pub is_up: bool,
    /// Shown with only what stays of it (line, marks, border, spinner).
    pub is_trace: bool,
    /// A control was clicked since the pointer came to rest: its rest is
    /// spent, so the timeout hides the overlay again.
    pub is_rest_used: bool,
    /// The pointer is on the cell.
    pub is_pointer_on_cell: bool,
    /// The pointer is on the overlay's controls.
    pub is_on_controls: bool,
    /// When the show delay fires (`None`: no delay pending).
    pub delay_deadline_ms: Option<i64>,
    /// When the hide timeout fires (`None`: nothing to hide on a timer).
    pub hide_deadline_ms: Option<i64>,
    /// When the pointer left the cell (`None`: it is on it).
    pub away_since_ms: Option<i64>,
}

impl OverlayState {
    /// The next moment this state has something to do, for the controller to
    /// sleep until (`None`: nothing pending).
    pub fn next_deadline_ms(&self) -> Option<i64> {
        [
            self.delay_deadline_ms,
            self.hide_deadline_ms,
            self.away_since_ms.map(|away| away + LEAVE_HIDE_MS),
        ]
        .into_iter()
        .flatten()
        .min()
    }
}

/// Something that happens to a cell's overlay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OverlayEvent {
    /// The pointer arrived on the cell (`onMouseEnter`). `is_real_move` as on
    /// [`Self::PointerMove`]: the platform also reports an arrival when the
    /// view under a still pointer changes (a control appearing under it), and
    /// that must not revive a click's spent rest either.
    PointerEnter {
        /// The pointer actually moved (its position changed).
        #[serde(default)]
        is_real_move: bool,
    },
    /// The pointer moved over the cell (`onMouseMove`).
    ///
    /// `is_dragging` is true while a button is held and `is_real_move` says
    /// the pointer actually went somewhere. Both matter, exactly as
    /// upstream's `_note_move` has it (`video_block_hover.py:70-81`): a
    /// pressed-move is not a rest, and the platform also reports a "move" when
    /// what is under a still pointer changes (Qt does, and so does NSH when a
    /// control appears under it) — that is not the pointer resting again
    /// either. Without the second flag a click on a control leaves the pointer
    /// apparently resting on it for ever.
    PointerMove {
        /// A mouse button is held.
        #[serde(default)]
        is_dragging: bool,
        /// The pointer actually moved (its position changed).
        #[serde(default)]
        is_real_move: bool,
    },
    /// The pointer left the cell (`onMouseLeave`).
    PointerLeave,
    /// The pointer came onto the overlay's controls.
    ControlsEnter,
    /// The pointer left the overlay's controls.
    ControlsLeave,
    /// A control on the overlay was pressed.
    ControlsPress,
    /// The cell's video loaded.
    Loaded,
    /// It paused.
    Paused,
    /// It stopped.
    Stopped,
    /// It started playing again.
    Playing,
    /// Nothing is going on any more (upstream `settle_overlay`).
    Settle,
    /// The clock reached a deadline (`next_deadline_ms`).
    Tick,
}

/// Apply one event at `now_ms` and answer the next state.
///
/// `has_trace` says whether anything stays of the overlay with its controls
/// gone ([`super::marks::has_trace`]); the reducer never guesses it.
pub fn reduce(
    mut state: OverlayState,
    event: &OverlayEvent,
    now_ms: i64,
    rules: &OverlayRules,
    has_trace: bool,
) -> OverlayState {
    match event {
        OverlayEvent::PointerEnter { is_real_move } => {
            pointer_moved(&mut state, now_ms, rules, false, *is_real_move, has_trace);
        }
        OverlayEvent::PointerMove {
            is_dragging,
            is_real_move,
        } => {
            pointer_moved(&mut state, now_ms, rules, *is_dragging, *is_real_move, has_trace);
        }
        OverlayEvent::PointerLeave => {
            state.is_pointer_on_cell = false;
            state.is_on_controls = false;
            state.delay_deadline_ms = None;
            // Upstream starts its watch at the next move; a leave is the
            // moment the pointer is gone, so the 500 ms starts here.
            if state.away_since_ms.is_none() {
                state.away_since_ms = Some(now_ms);
            }
        }
        OverlayEvent::ControlsEnter => {
            state.is_on_controls = true;
            state.is_pointer_on_cell = true;
            state.away_since_ms = None;
        }
        OverlayEvent::ControlsLeave => {
            state.is_on_controls = false;
        }
        OverlayEvent::ControlsPress => {
            // `OverlayHover.pressed` (`video_block_hover.py:84-95`): the
            // pointer's rest is spent, and the timeout starts again from now.
            state.is_rest_used = true;
            if state.hide_deadline_ms.is_some() {
                state.hide_deadline_ms = Some(now_ms + rules.timeout_ms());
            }
        }
        OverlayEvent::Loaded
        | OverlayEvent::Paused
        | OverlayEvent::Stopped
        | OverlayEvent::Playing => {
            // `offer_overlay` (`video_block.py:1626-1643`).
            if rules.is_on_load || rules.is_always() || state.is_pointer_on_cell {
                show(&mut state, now_ms, rules, has_trace);
            } else {
                state.is_trace = has_trace;
            }
        }
        OverlayEvent::Settle => {
            // `settle_overlay` (`video_block.py:1705-1720`).
            state.delay_deadline_ms = None;
            state.hide_deadline_ms = None;
            if rules.is_always() {
                show(&mut state, now_ms, rules, has_trace);
            } else {
                hide(&mut state, has_trace);
            }
        }
        OverlayEvent::Tick => tick(&mut state, now_ms, rules, has_trace),
    }

    state
}

/// `OverlayHover.pointer_moved` (`video_block_hover.py:60-82`).
fn pointer_moved(
    state: &mut OverlayState,
    now_ms: i64,
    rules: &OverlayRules,
    is_dragging: bool,
    is_real_move: bool,
    has_trace: bool,
) {
    state.is_pointer_on_cell = true;
    state.away_since_ms = None;

    // A "move" to the same place is the platform saying the view under a still
    // pointer changed, not the pointer doing anything (Qt does this, and so
    // does NSH on macOS when a control appears under the cursor). It must not
    // restart the hide timer — a resting pointer would then keep the overlay
    // up for ever — nor rest the pointer again.
    if !is_real_move {
        return;
    }

    // `_note_move` (`video_block_hover.py:70-81`): a real move, not a drag,
    // rests the pointer again.
    if !is_dragging {
        state.is_rest_used = false;
    }

    if !rules.is_on_pointer() {
        show(state, now_ms, rules, has_trace);
        return;
    }

    if state.is_up || rules.delay_ms <= 0 {
        state.delay_deadline_ms = None;
        show(state, now_ms, rules, has_trace);
        return;
    }

    if state.delay_deadline_ms.is_none() {
        state.delay_deadline_ms = Some(now_ms + rules.delay_ms);
    }
}

/// `VideoBlock.show_overlay` (`video_block.py:1570-1606`), without the parts
/// that are presentation only.
fn show(state: &mut OverlayState, now_ms: i64, rules: &OverlayRules, has_trace: bool) {
    // A `never` overlay has no controls at all, whatever the pointer does —
    // but what stays of it (the line, the marks, the spinner, errors) still
    // shows, so the trace is refreshed here rather than left stale.
    if rules.is_never() {
        state.is_up = false;
        state.is_trace = has_trace;
        return;
    }

    state.is_up = true;
    state.is_trace = false;
    state.delay_deadline_ms = None;

    // `always` has no hide timer; everything else restarts it.
    state.hide_deadline_ms = if rules.is_always() {
        None
    } else {
        Some(now_ms + rules.timeout_ms())
    };
}

/// `VideoBlock.put_overlay_away` (`video_block.py:984-1005`): the controls
/// gone, what stays of it kept.
fn hide(state: &mut OverlayState, has_trace: bool) {
    state.is_up = false;
    state.is_trace = has_trace;
    state.delay_deadline_ms = None;
    state.hide_deadline_ms = None;
}

/// `OverlayHover._rested` / `_watch` / `VideoBlock._overlay_timed_out`
/// (`video_block_hover.py:112-160`, `video_block.py:1658-1664`).
fn tick(state: &mut OverlayState, now_ms: i64, rules: &OverlayRules, has_trace: bool) {
    // The show delay came due: shown if the pointer is still on the cell.
    if let Some(deadline) = state.delay_deadline_ms {
        if now_ms >= deadline {
            state.delay_deadline_ms = None;
            if state.is_pointer_on_cell {
                show(state, now_ms, rules, has_trace);
            }
        }
    }

    // The pointer has been gone long enough. `always` is held up whatever
    // the pointer does (`video_block.py:1679-1703` `_is_overlay_held_up`).
    if let Some(away) = state.away_since_ms {
        if now_ms - away >= LEAVE_HIDE_MS {
            state.away_since_ms = None;
            if !rules.is_always() {
                hide(state, has_trace);
            }
        }
    }

    // The hide timeout: the pointer resting on the controls keeps it up.
    if let Some(deadline) = state.hide_deadline_ms {
        if now_ms >= deadline {
            if is_kept_by_pointer(state, rules) && rules.timeout_ms() > 0 {
                state.hide_deadline_ms = Some(now_ms + rules.timeout_ms());
            } else {
                hide(state, has_trace);
            }
        }
    }
}

/// `VideoBlock.is_overlay_kept_by_pointer` (`video_block.py:1666-1677`).
fn is_kept_by_pointer(state: &OverlayState, rules: &OverlayRules) -> bool {
    rules.is_kept_pointed
        && rules.is_on_pointer()
        && state.is_up
        && !state.is_rest_used
        && state.is_on_controls
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::rules::OverlaySettings;

    fn rules() -> OverlayRules {
        OverlayRules::from_settings(&OverlaySettings {
            overlay_delayed: true,
            overlay_delay: 0.3,
            overlay_timeout: 3,
            overlay_keep_pointed: true,
            ..OverlaySettings::default()
        })
    }

    fn enter(now: i64, rules: &OverlayRules) -> OverlayState {
        reduce(
            OverlayState::default(),
            &OverlayEvent::PointerEnter { is_real_move: true },
            now,
            rules,
            false,
        )
    }

    #[test]
    fn the_pointer_waits_out_the_delay_before_the_overlay_shows() {
        let rules = rules();
        let state = enter(1_000, &rules);

        assert!(!state.is_up, "not up on arrival");
        assert_eq!(state.delay_deadline_ms, Some(1_300));

        // Ticking early does nothing.
        let early = reduce(state.clone(), &OverlayEvent::Tick, 1_299, &rules, false);
        assert!(!early.is_up);

        let due = reduce(early, &OverlayEvent::Tick, 1_300, &rules, false);
        assert!(due.is_up);
        assert_eq!(due.delay_deadline_ms, None);
        assert_eq!(due.hide_deadline_ms, Some(4_300));
    }

    #[test]
    fn a_zero_delay_shows_at_once() {
        let rules = OverlayRules::from_settings(&OverlaySettings {
            overlay_delayed: false,
            ..OverlaySettings::default()
        });
        let state = enter(10, &rules);

        assert!(state.is_up);
        assert_eq!(state.hide_deadline_ms, Some(3_010));
    }

    #[test]
    fn the_timeout_hides_it_and_keeps_its_trace() {
        let rules = OverlayRules::from_settings(&OverlaySettings {
            overlay_delayed: false,
            overlay_line: true,
            ..OverlaySettings::default()
        });
        let state = enter(0, &rules);
        let hidden = reduce(state, &OverlayEvent::Tick, 3_000, &rules, true);

        assert!(!hidden.is_up);
        assert!(hidden.is_trace, "the line stays");
        assert_eq!(hidden.hide_deadline_ms, None);
    }

    #[test]
    fn the_pointer_resting_on_the_controls_keeps_it_up_until_a_click() {
        let rules = rules();
        let mut state = enter(0, &rules);
        state = reduce(state, &OverlayEvent::Tick, 300, &rules, false);
        assert!(state.is_up);

        // The pointer rests on the controls: the timeout restarts it.
        state = reduce(state, &OverlayEvent::ControlsEnter, 400, &rules, false);
        state = reduce(state, &OverlayEvent::Tick, 3_300, &rules, false);
        assert!(state.is_up, "kept while pointed at");
        assert_eq!(state.hide_deadline_ms, Some(6_300));

        // A click spends the rest: the next timeout hides it.
        state = reduce(state, &OverlayEvent::ControlsPress, 3_400, &rules, false);
        assert!(state.is_rest_used);
        state = reduce(state, &OverlayEvent::Tick, 6_400, &rules, false);
        assert!(!state.is_up);
    }

    #[test]
    fn keep_pointed_off_lets_the_timeout_take_it_even_under_the_pointer() {
        let rules = OverlayRules::from_settings(&OverlaySettings {
            overlay_delayed: false,
            overlay_keep_pointed: false,
            ..OverlaySettings::default()
        });
        let state = enter(0, &rules);
        let state = reduce(state, &OverlayEvent::ControlsEnter, 10, &rules, false);
        let hidden = reduce(state, &OverlayEvent::Tick, 3_000, &rules, false);

        assert!(!hidden.is_up);
    }

    #[test]
    fn moving_again_rests_the_pointer_and_shows_it_again() {
        let rules = OverlayRules::from_settings(&OverlaySettings {
            overlay_delayed: false,
            ..OverlaySettings::default()
        });
        let mut state = enter(0, &rules);
        state = reduce(state, &OverlayEvent::ControlsPress, 10, &rules, false);
        // The click restarted the timeout from 10 ms, so it is due at 3010.
        state = reduce(state, &OverlayEvent::Tick, 3_010, &rules, false);
        assert!(!state.is_up);

        state = reduce(
            state,
            &OverlayEvent::PointerMove { is_dragging: false, is_real_move: true },
            3_100,
            &rules,
            false,
        );
        assert!(state.is_up);
        assert!(!state.is_rest_used);
    }

    #[test]
    fn a_move_with_no_new_position_does_not_rest_the_pointer_again() {
        let rules = OverlayRules::from_settings(&OverlaySettings {
            overlay_delayed: false,
            ..OverlaySettings::default()
        });
        let mut state = enter(0, &rules);
        state = reduce(state, &OverlayEvent::ControlsPress, 10, &rules, false);
        assert!(state.is_rest_used);

        // What the platform reports when the control under a still pointer
        // changes: a "move" to the same place. It must not rest the pointer.
        state = reduce(
            state,
            &OverlayEvent::PointerMove {
                is_dragging: false,
                is_real_move: false,
            },
            100,
            &rules,
            false,
        );
        assert!(state.is_rest_used, "a still pointer is not a new rest");
    }

    #[test]
    fn a_drag_does_not_count_as_a_new_rest() {
        let rules = OverlayRules::from_settings(&OverlaySettings {
            overlay_delayed: false,
            ..OverlaySettings::default()
        });
        let mut state = enter(0, &rules);
        state = reduce(state, &OverlayEvent::ControlsPress, 10, &rules, false);
        state = reduce(
            state,
            &OverlayEvent::PointerMove { is_dragging: true, is_real_move: true },
            100,
            &rules,
            false,
        );

        assert!(state.is_rest_used, "a drag keeps the rest spent");
    }

    #[test]
    fn leaving_hides_it_after_half_a_second() {
        let rules = OverlayRules::from_settings(&OverlaySettings {
            overlay_delayed: false,
            overlay_keep_pointed: true,
            ..OverlaySettings::default()
        });
        let mut state = enter(0, &rules);
        state = reduce(state, &OverlayEvent::ControlsEnter, 10, &rules, false);
        state = reduce(state, &OverlayEvent::PointerLeave, 500, &rules, false);

        let early = reduce(state.clone(), &OverlayEvent::Tick, 999, &rules, false);
        assert!(early.is_up, "still up 499 ms after the leave");

        let gone = reduce(early, &OverlayEvent::Tick, 1_000, &rules, false);
        assert!(!gone.is_up);
        assert_eq!(gone.away_since_ms, None);
    }

    #[test]
    fn coming_back_cancels_the_leave() {
        let rules = OverlayRules::from_settings(&OverlaySettings {
            overlay_delayed: false,
            ..OverlaySettings::default()
        });
        let mut state = enter(0, &rules);
        state = reduce(state, &OverlayEvent::PointerLeave, 100, &rules, false);
        state = reduce(
            state,
            &OverlayEvent::PointerEnter { is_real_move: true },
            400,
            &rules,
            false,
        );
        state = reduce(state, &OverlayEvent::Tick, 900, &rules, false);

        assert!(state.is_up);
        assert_eq!(state.away_since_ms, None);
    }

    #[test]
    fn never_never_shows_but_keeps_its_trace() {
        let rules = OverlayRules::from_settings(&OverlaySettings {
            overlay_show: crate::overlay::rules::OverlayShow::Never,
            overlay_line: true,
            ..OverlaySettings::default()
        });
        let state = reduce(
            OverlayState::default(),
            &OverlayEvent::PointerEnter { is_real_move: true },
            0,
            &rules,
            true,
        );
        let state = reduce(state, &OverlayEvent::Tick, 5_000, &rules, true);

        assert!(!state.is_up, "never shows no controls");
        assert!(state.is_trace, "the line and spinner still do");
        assert_eq!(state.hide_deadline_ms, None);
    }

    #[test]
    fn always_shows_with_no_hide_timer() {
        let rules = OverlayRules::from_settings(&OverlaySettings {
            overlay_show: crate::overlay::rules::OverlayShow::Always,
            ..OverlaySettings::default()
        });
        let mut state = enter(0, &rules);

        assert!(state.is_up);
        assert_eq!(state.delay_deadline_ms, None);
        assert_eq!(state.hide_deadline_ms, None);

        state = reduce(state, &OverlayEvent::Tick, 60_000, &rules, false);
        assert!(state.is_up);
    }

    #[test]
    fn show_on_load_offers_the_overlay_when_a_video_loads() {
        let off = OverlayRules::from_settings(&OverlaySettings::default());
        let state = reduce(
            OverlayState::default(),
            &OverlayEvent::Loaded,
            0,
            &off,
            true,
        );
        assert!(!state.is_up);
        assert!(state.is_trace, "the trace is refreshed instead");

        let on = OverlayRules::from_settings(&OverlaySettings {
            overlay_on_load: true,
            ..OverlaySettings::default()
        });
        let state = reduce(OverlayState::default(), &OverlayEvent::Loaded, 0, &on, true);

        assert!(state.is_up);
        assert_eq!(state.hide_deadline_ms, Some(3_000));
    }

    #[test]
    fn settle_puts_away_what_always_does_not_hold_up() {
        let rules = OverlayRules::from_settings(&OverlaySettings {
            overlay_delayed: false,
            ..OverlaySettings::default()
        });
        let state = enter(0, &rules);
        let settled = reduce(state, &OverlayEvent::Settle, 100, &rules, true);

        assert!(!settled.is_up);
        assert!(settled.is_trace);
        assert_eq!(settled.next_deadline_ms(), None);
    }

    #[test]
    fn a_zero_timeout_never_spins() {
        let rules = OverlayRules::from_settings(&OverlaySettings {
            overlay_delayed: false,
            overlay_timeout: 0,
            ..OverlaySettings::default()
        });
        let state = enter(0, &rules);
        let state = reduce(state, &OverlayEvent::ControlsEnter, 10, &rules, false);
        let hidden = reduce(state, &OverlayEvent::Tick, 10, &rules, false);

        assert!(!hidden.is_up, "a zero timeout hides rather than re-arms");
        assert_eq!(hidden.hide_deadline_ms, None);
    }

    #[test]
    fn the_next_deadline_is_the_soonest_one_pending() {
        let rules = rules();
        let state = enter(1_000, &rules);
        assert_eq!(state.next_deadline_ms(), Some(1_300));

        let up = reduce(state, &OverlayEvent::Tick, 1_300, &rules, false);
        assert_eq!(up.next_deadline_ms(), Some(4_300));
    }

    #[test]
    fn always_survives_the_pointer_leaving() {
        let rules = OverlayRules::from_settings(&OverlaySettings {
            overlay_show: crate::overlay::rules::OverlayShow::Always,
            ..OverlaySettings::default()
        });
        let state = enter(0, &rules);
        let state = reduce(state, &OverlayEvent::PointerLeave, 100, &rules, false);
        let state = reduce(state, &OverlayEvent::Tick, 5_000, &rules, false);

        assert!(state.is_up);
    }

    #[test]
    fn the_whole_walk_matches_the_documented_transitions() {
        let rules = rules();
        let mut state = OverlayState::default();
        let at = |state: OverlayState, event: OverlayEvent, now: i64| {
            reduce(state, &event, now, &rules, true)
        };

        state = at(state, OverlayEvent::PointerEnter { is_real_move: true }, 0);
        assert!(!state.is_up);
        state = at(state, OverlayEvent::Tick, 300);
        assert!(state.is_up);
        state = at(state, OverlayEvent::PointerMove { is_dragging: false, is_real_move: true }, 1_000);
        assert_eq!(state.hide_deadline_ms, Some(4_000), "a move restarts the timeout");
        state = at(state, OverlayEvent::PointerLeave, 1_500);
        state = at(state, OverlayEvent::Tick, 2_000);
        assert!(!state.is_up, "gone 500 ms after the leave");
        assert!(state.is_trace);
    }
}
