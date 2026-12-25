//! The cell's mouse and trackpad bindings (P1.6, issue #12): upstream's
//! default mouse sequences, its wheel-notch accumulator, and the guards that
//! turn mouse events off.
//!
//! # Defaults, cited
//!
//! | Sequence | Action | Upstream |
//! |---|---|---|
//! | `Click` | play/pause | `params/actions.py:115-123` (`"keys": ["Ctrl+Space", "Click"]`, `:117`) |
//! | `Double Click` | Single Mode on/off | `params/actions.py:129-138` |
//! | `Wheel-Up` | −1 % of the length | `params/actions.py:370-375` |
//! | `Wheel-Down` | +1 % | `params/actions.py:349-354` |
//! | `Shift+Wheel-Up` | −5 % | `params/actions.py:377-383` |
//! | `Shift+Wheel-Down` | +5 % | `params/actions.py:356-362` |
//! | `Ctrl+Wheel-Up` | Zoom in | `params/actions.py:759-764` |
//! | `Ctrl+Wheel-Down` | Zoom out | `params/actions.py:766-771` |
//! | `Middle-Drag` | move the picture (`GESTURE_PAN`) | `params/gestures.py:44` |
//! | `Ctrl+Drag` | zoom to a selection (`GESTURE_ZOOM_SELECT`) | `params/gestures.py:46-49` |
//!
//! `Back-Click`, `Forward-Click`, `Middle-Click` and `Right-Click` are
//! *recognized* sequences (`utils/keymap.py:104-107`) but no action in
//! `params/actions.py` is bound to one, so they answer no action — the same as
//! upstream, where a click nothing is bound to does nothing
//! (`player/managers/actions.py:348-350`). A right click opens the context
//! menu instead,
//! which is P1.7's (`onContextMenu`, #5 measured it firing).
//!
//! # Wheel normalization
//!
//! Upstream counts Qt's `angleDelta()` eighths of a degree: one notch is
//! [`WHEEL_NOTCH`] (120) units, a plain wheel reports one turn per notch, and
//! a touchpad reports one notch in many small turns that must add up
//! (`utils/keymap.py:33-69`). NSH's `onWheel` reports either `"lines"` (a
//! mouse wheel: one line is one notch) or `"points"` (a precise device) — see
//! `.nsh/types/nsh/types.d.ts` `WheelEvent`. So:
//!
//! - `"lines"`: `units = delta.y × 120` — one line, one notch;
//! - `"points"`: `units = delta.y × (120 / 50)` — [`POINTS_PER_NOTCH`]
//!   points of travel make one notch, so a gentle two-finger brush does not
//!   seek the video on the first pixel.
//!
//! Direction, axis and the held keys are part of the accumulation key, and a
//! pause of more than [`WHEEL_PAUSE_MS`] resets it: turning the other way, or
//! after a pause, starts a new count rather than finishing an old notch
//! (`utils/keymap.py:60-64`).
//!
//! # Signs
//!
//! NSH follows the DOM: positive `y` scrolls **down**. Qt's positive angle is
//! **up**. So NSH's positive `delta.y` is upstream's `Wheel-Down` — which is
//! `+1 %`, i.e. forward. Scrolling down moves forward, exactly as upstream.

use serde::{Deserialize, Serialize};

/// One notch of a plain mouse wheel, in the eighths of a degree Qt counts a
/// turn in (`utils/keymap.py:25`).
pub const WHEEL_NOTCH: i64 = 120;

/// Left that long, what a wheel turned short of a notch is let go
/// (`utils/keymap.py:29`).
pub const WHEEL_PAUSE_MS: i64 = 500;

/// How far a precise device travels for one notch, in points. Chosen so a
/// trackpad brush is not hypersensitive; the same accumulator then applies.
pub const POINTS_PER_NOTCH: f64 = 50.0;

/// What a mouse sequence does, with the amount upstream's action carries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MouseAction {
    /// Play or pause the cell (`Play / Pause`, `params/actions.py:115-123`).
    PlayPause,
    /// Enter or leave Single Mode (`Single Mode ON / OFF`,
    /// `params/actions.py:129-138`).
    SingleMode,
    /// Seek by a percentage of the video's length (`seek_shift_percent`,
    /// `widgets/video_block.py:2866-2869`).
    SeekPercent {
        /// Signed percent of the length: `1.0` is a hundredth forward.
        percent: f64,
    },
    /// Zoom the picture in (`Zoom In`, `actions.py:759-764`).
    ZoomIn,
    /// Zoom the picture out (`Zoom Out`, `actions.py:766-771`).
    ZoomOut,
    /// Move the picture within its cell (`GESTURE_PAN`, `gestures.py:44`).
    Pan,
    /// Zoom into a dragged selection (`GESTURE_ZOOM_SELECT`,
    /// `gestures.py:46-49`).
    ZoomSelect,
}

/// The modifier keys, in upstream's written order (Ctrl, Alt, Shift, Meta —
/// `utils/keymap.py:110-115`), which is also the order a sequence is written.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HeldModifiers {
    /// The Control key.
    pub control: bool,
    /// The Alt / Option key.
    pub alt: bool,
    /// The Shift key.
    pub shift: bool,
    /// The Meta / Command key.
    pub meta: bool,
}

impl HeldModifiers {
    /// The sequence prefix as upstream writes it (`"Ctrl+Shift"`), empty for
    /// none.
    pub fn prefix(&self) -> String {
        let mut parts = Vec::new();
        if self.control {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push("Alt");
        }
        if self.shift {
            parts.push("Shift");
        }
        if self.meta {
            parts.push("Meta");
        }
        parts.join("+")
    }

    /// The modifiers as one comparable key (for the notch accumulator).
    pub fn key(&self) -> String {
        self.prefix()
    }

    /// The modifiers a sequence prefix names, or `None` for anything else.
    /// The order does not matter: "Shift+Ctrl" and "Ctrl+Shift" are the same.
    pub fn parse(prefix: &str) -> Option<Self> {
        let mut modifiers = Self::default();

        for part in prefix.split('+').filter(|part| !part.is_empty()) {
            match part {
                "Ctrl" => modifiers.control = true,
                "Alt" => modifiers.alt = true,
                "Shift" => modifiers.shift = true,
                "Meta" => modifiers.meta = true,
                _ => return None,
            }
        }

        Some(modifiers)
    }
}

/// Every mouse sequence upstream recognizes for the bindings we implement,
/// as written (`"Ctrl+Wheel-Up"`, `"Middle-Drag"`).
pub const DEFAULT_MOUSE_BINDINGS: [(&str, MouseAction); 10] = [
    ("Click", MouseAction::PlayPause),
    ("Double Click", MouseAction::SingleMode),
    ("Wheel-Up", MouseAction::SeekPercent { percent: -1.0 }),
    ("Wheel-Down", MouseAction::SeekPercent { percent: 1.0 }),
    ("Shift+Wheel-Up", MouseAction::SeekPercent { percent: -5.0 }),
    ("Shift+Wheel-Down", MouseAction::SeekPercent { percent: 5.0 }),
    ("Ctrl+Wheel-Up", MouseAction::ZoomIn),
    ("Ctrl+Wheel-Down", MouseAction::ZoomOut),
    ("Middle-Drag", MouseAction::Pan),
    ("Ctrl+Drag", MouseAction::ZoomSelect),
];

/// The action a sequence (as written, keys in any order) is bound to, or
/// `None` where nothing is bound — a `Back-Click`, a `Middle-Click`, a right
/// click.
pub fn action_for_sequence(sequence: &str) -> Option<MouseAction> {
    let (prefix, button) = split_sequence(sequence)?;
    let modifiers = HeldModifiers::parse(prefix)?;
    let written = if modifiers.prefix().is_empty() {
        button.to_owned()
    } else {
        format!("{}+{button}", modifiers.prefix())
    };

    DEFAULT_MOUSE_BINDINGS
        .iter()
        .find(|(bound, _)| *bound == written)
        .map(|(_, action)| action.clone())
}

/// Split `"Ctrl+Wheel-Up"` into its modifier prefix and its button.
///
/// A button never contains a `+`, but a modifier list may be empty, so the
/// last `+` separates them.
fn split_sequence(sequence: &str) -> Option<(&str, &str)> {
    let sequence = sequence.trim();
    if sequence.is_empty() {
        return None;
    }

    match sequence.rsplit_once('+') {
        Some((prefix, button)) if !button.is_empty() => Some((prefix, button)),
        Some(_) => None,
        None => Some(("", sequence)),
    }
}

/// Which way a wheel turned, and on which axis, with which keys held: what
/// the accumulator starts over on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WheelDirection {
    /// The vertical axis turned (`false`: horizontal).
    pub is_vertical: bool,
    /// The turn was positive on that axis (NSH: down, right).
    pub is_positive: bool,
    /// Other keys were held, in upstream's written order.
    pub modifiers: String,
}

impl WheelDirection {
    /// The upstream sequence name for this turn plus the held keys
    /// (`"Wheel-Down"`, `"Shift+Wheel-Up"`, `"Ctrl+Wheel-Down"`).
    pub fn sequence(&self) -> String {
        let button = match (self.is_vertical, self.is_positive) {
            // NSH's positive y is down.
            (true, true) => "Wheel-Down",
            (true, false) => "Wheel-Up",
            (false, true) => "Wheel-Right",
            (false, false) => "Wheel-Left",
        };

        if self.modifiers.is_empty() {
            button.to_owned()
        } else {
            format!("{}+{button}", self.modifiers)
        }
    }
}

/// One wheel event, as NSH reports it (`.nsh/types` `WheelEvent`), plus the
/// moment it arrived on the caller's clock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WheelTurn {
    /// `delta.x`, in `delta_mode` units.
    pub delta_x: f64,
    /// `delta.y`, in `delta_mode` units (positive scrolls down).
    pub delta_y: f64,
    /// `"lines"` for a mouse wheel, `"points"` for a precise device.
    pub delta_mode: WheelDeltaMode,
    /// The keys held.
    pub modifiers: HeldModifiers,
    /// When it arrived, in milliseconds.
    pub timestamp_ms: i64,
}

impl Default for WheelTurn {
    fn default() -> Self {
        Self {
            delta_x: 0.0,
            delta_y: 0.0,
            delta_mode: WheelDeltaMode::Lines,
            modifiers: HeldModifiers::default(),
            timestamp_ms: 0,
        }
    }
}

/// NSH's `WheelEvent.deltaMode`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WheelDeltaMode {
    /// Mouse wheel notches.
    #[default]
    Lines,
    /// A precise device's points.
    Points,
}

/// The wheel's leftover travel between events (`WheelNotches`,
/// `utils/keymap.py:33-69`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WheelNotchState {
    /// Travel not yet a whole notch, in Qt's eighth-degree units.
    pub rest: f64,
    /// What the last turn was: a different direction starts over.
    pub turned: Option<WheelDirection>,
    /// When the last turn arrived: a long pause starts over.
    pub last_ms: Option<i64>,
}

/// What one wheel event came to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WheelResult {
    /// How many whole notches this event added (0 for a small turn).
    pub notches: i32,
    /// Which way it turned, for the action to pick.
    pub direction: WheelDirection,
    /// Whether the accumulator started over on this event.
    pub restarted: bool,
    /// The leftover travel, to hand back next time.
    pub state: WheelNotchState,
}

/// Whole notches out of a wheel's turns, however finely it reports them
/// (`WheelNotches.notches`, `utils/keymap.py:49-69`).
pub fn wheel_notches(state: &WheelNotchState, turn: &WheelTurn) -> WheelResult {
    let is_vertical = turn.delta_y != 0.0;
    let raw = if is_vertical { turn.delta_y } else { turn.delta_x };
    let direction = WheelDirection {
        is_vertical,
        is_positive: raw > 0.0,
        modifiers: turn.modifiers.key(),
    };

    let is_paused = state
        .last_ms
        .is_some_and(|last| turn.timestamp_ms - last > WHEEL_PAUSE_MS);
    let restarted = state.turned.as_ref() != Some(&direction) || is_paused;

    let units = match turn.delta_mode {
        WheelDeltaMode::Lines => raw * WHEEL_NOTCH as f64,
        WheelDeltaMode::Points => raw * WHEEL_NOTCH as f64 / POINTS_PER_NOTCH,
    };

    let mut rest = if restarted { 0.0 } else { state.rest };
    rest += units.abs();

    let notches = (rest / WHEEL_NOTCH as f64).floor();
    rest -= notches * WHEEL_NOTCH as f64;

    WheelResult {
        notches: notches as i32,
        direction: direction.clone(),
        restarted,
        state: WheelNotchState {
            rest,
            turned: Some(direction),
            last_ms: Some(turn.timestamp_ms),
        },
    }
}

/// Whether a mouse event of this kind reaches the cell at all.
///
/// Upstream returns `False` — "not handled, let it go" — for a click while
/// `disable_mouse_click_events` is set and for a wheel while
/// `disable_mouse_wheel_events` is set (`player/managers/actions.py:342-346`),
/// so the event does nothing there; `VideoBlock` ignores the event so it can
/// bubble (`widgets/video_block.py:913-919`, `930-960`). Our hit layer is the
/// innermost surface, so "let it go" is: do nothing and let the platform have
/// it (no pause, no seek, no zoom).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseEventKind {
    /// A left click (single or double).
    Click,
    /// A wheel turn.
    Wheel,
    /// Another button: middle, back, forward.
    Aux,
}

/// The two playlist flags that turn mouse events off (`playlist/…`, the
/// `.gpls` keys `disable_mouse_click_events` and
/// `disable_mouse_wheel_events`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MouseGuards {
    /// Clicks do nothing on the video.
    pub disable_mouse_click_events: bool,
    /// Wheel turns do nothing on the video.
    pub disable_mouse_wheel_events: bool,
}

/// Whether this event kind is allowed through by the playlist's guards.
pub fn is_mouse_event_enabled(guards: MouseGuards, kind: MouseEventKind) -> bool {
    match kind {
        MouseEventKind::Click => !guards.disable_mouse_click_events,
        MouseEventKind::Wheel => !guards.disable_mouse_wheel_events,
        // Auxiliary buttons are not what either flag names.
        MouseEventKind::Aux => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(delta_y: f64, mode: WheelDeltaMode, at: i64) -> WheelTurn {
        WheelTurn {
            delta_x: 0.0,
            delta_y,
            delta_mode: mode,
            modifiers: HeldModifiers::default(),
            timestamp_ms: at,
        }
    }

    #[test]
    fn one_mouse_line_is_one_notch() {
        let state = WheelNotchState::default();
        let result = wheel_notches(&state, &turn(1.0, WheelDeltaMode::Lines, 0));

        assert_eq!(result.notches, 1);
        assert_eq!(result.direction.sequence(), "Wheel-Down");
        assert_eq!(result.state.rest, 0.0);
    }

    #[test]
    fn a_mouse_three_lines_at_once_is_three_notches() {
        let result = wheel_notches(
            &WheelNotchState::default(),
            &turn(3.0, WheelDeltaMode::Lines, 0),
        );

        assert_eq!(result.notches, 3);
    }

    #[test]
    fn a_negative_turn_is_the_other_way() {
        let result = wheel_notches(
            &WheelNotchState::default(),
            &turn(-1.0, WheelDeltaMode::Lines, 0),
        );

        assert_eq!(result.notches, 1);
        assert_eq!(result.direction.sequence(), "Wheel-Up");
    }

    #[test]
    fn tiny_trackpad_deltas_add_up_to_whole_notches() {
        let mut state = WheelNotchState::default();
        let mut restarts = 0;

        // 5 points an event; 50 points make one notch, so nine events
        // (45 points) fire nothing.
        for step in 0..9 {
            let result = wheel_notches(&state, &turn(5.0, WheelDeltaMode::Points, step * 16));
            assert_eq!(result.notches, 0, "step {step} is under a notch");
            if result.restarted {
                restarts += 1;
            }
            state = result.state;
        }

        // The tenth makes exactly the notch.
        let result = wheel_notches(&state, &turn(5.0, WheelDeltaMode::Points, 9 * 16));
        assert_eq!(result.notches, 1, "50 points of travel is one notch");
        assert_eq!(result.state.rest, 0.0);
        assert_eq!(restarts, 1, "only the first event starts the count");
    }

    #[test]
    fn a_long_pause_lets_a_half_turned_notch_go() {
        let mut state = WheelNotchState::default();
        state = wheel_notches(&state, &turn(7.0, WheelDeltaMode::Points, 0)).state;
        assert!(state.rest > 0.0);

        // 600 ms later: the leftover is dropped, so this small turn alone
        // does not finish the notch begun before.
        let result = wheel_notches(&state, &turn(30.0, WheelDeltaMode::Points, 600));
        assert!(result.restarted);
        assert_eq!(result.notches, 0);
        assert!(result.state.rest < WHEEL_NOTCH as f64);
    }

    #[test]
    fn turning_back_starts_a_new_count() {
        let mut state = WheelNotchState::default();
        state = wheel_notches(&state, &turn(40.0, WheelDeltaMode::Points, 0)).state;

        let back = wheel_notches(&state, &turn(-10.0, WheelDeltaMode::Points, 10));
        assert!(back.restarted, "the other way is a new count");
        assert_eq!(back.notches, 0);
        assert_eq!(back.direction.sequence(), "Wheel-Up");
    }

    #[test]
    fn held_keys_are_part_of_what_starts_the_count_over() {
        let mut state = WheelNotchState::default();
        state = wheel_notches(&state, &turn(40.0, WheelDeltaMode::Points, 0)).state;

        let mut shifted = turn(5.0, WheelDeltaMode::Points, 10);
        shifted.modifiers = HeldModifiers {
            shift: true,
            ..HeldModifiers::default()
        };
        let result = wheel_notches(&state, &shifted);

        assert!(result.restarted);
        assert_eq!(result.direction.sequence(), "Shift+Wheel-Down");
    }

    #[test]
    fn the_horizontal_axis_counts_too() {
        let mut state = WheelNotchState::default();
        let sideways = WheelTurn {
            delta_x: -2.0,
            delta_y: 0.0,
            delta_mode: WheelDeltaMode::Lines,
            modifiers: HeldModifiers::default(),
            timestamp_ms: 0,
        };
        let result = wheel_notches(&state, &sideways);
        state = result.state;

        assert_eq!(result.notches, 2);
        assert_eq!(result.direction.sequence(), "Wheel-Left");
        assert!(!result.direction.is_vertical);
        assert_eq!(state.turned.expect("a direction").sequence(), "Wheel-Left");
    }

    #[test]
    fn the_default_bindings_are_upstreams() {
        assert_eq!(action_for_sequence("Click"), Some(MouseAction::PlayPause));
        assert_eq!(
            action_for_sequence("Double Click"),
            Some(MouseAction::SingleMode)
        );
        assert_eq!(
            action_for_sequence("Wheel-Down"),
            Some(MouseAction::SeekPercent { percent: 1.0 })
        );
        assert_eq!(
            action_for_sequence("Wheel-Up"),
            Some(MouseAction::SeekPercent { percent: -1.0 })
        );
        assert_eq!(
            action_for_sequence("Shift+Wheel-Down"),
            Some(MouseAction::SeekPercent { percent: 5.0 })
        );
        assert_eq!(
            action_for_sequence("Ctrl+Wheel-Up"),
            Some(MouseAction::ZoomIn)
        );
        assert_eq!(action_for_sequence("Middle-Drag"), Some(MouseAction::Pan));
        assert_eq!(
            action_for_sequence("Ctrl+Drag"),
            Some(MouseAction::ZoomSelect)
        );
    }

    #[test]
    fn keys_in_another_order_name_the_same_sequence() {
        assert_eq!(
            action_for_sequence("Shift+Ctrl+Wheel-Down"),
            action_for_sequence("Ctrl+Shift+Wheel-Down")
        );
        assert_eq!(
            action_for_sequence("Ctrl+Shift+Wheel-Down"),
            None,
            "no default for Ctrl+Shift together"
        );
    }

    #[test]
    fn unbound_buttons_answer_nothing() {
        for sequence in [
            "Right-Click",
            "Middle-Click",
            "Back-Click",
            "Forward-Click",
            "Ctrl+Click",
            "",
            "Wheel-Sideways",
            "Bogus+Click",
        ] {
            assert_eq!(action_for_sequence(sequence), None, "{sequence}");
        }
    }

    #[test]
    fn the_guards_turn_their_own_events_off_and_no_others() {
        let both = MouseGuards {
            disable_mouse_click_events: true,
            disable_mouse_wheel_events: true,
        };
        assert!(!is_mouse_event_enabled(both, MouseEventKind::Click));
        assert!(!is_mouse_event_enabled(both, MouseEventKind::Wheel));
        assert!(is_mouse_event_enabled(both, MouseEventKind::Aux));

        let none = MouseGuards::default();
        assert!(is_mouse_event_enabled(none, MouseEventKind::Click));
        assert!(is_mouse_event_enabled(none, MouseEventKind::Wheel));
    }
}
