//! The `OverlayEngine` nshm: what TSX calls for the cell overlay (P1.6,
//! issue #12).
//!
//! Every method answers **JSON text** rather than throwing across the bridge
//! (the convention `PlaylistCodec.inspect` and `Library` set): a settings map
//! with an unknown enum string, a state that is not an object and a tier name
//! that is not one of the four are all ordinary answers with `ok: false` and
//! an `error` naming the problem, so the shell never has to tell "the bridge
//! threw" from "the playlist is odd".
//!
//! The module owns **no state**: the controller keeps the state in TSX and
//! hands it back on every call. That keeps the overlay's timing testable from
//! both sides (a `cargo test` with virtual milliseconds, and `nsh test` with a
//! manual clock) and means hot reload cannot lose a cell's overlay position.
//!
//! Surface:
//!
//! - `OverlayEngine.rulesFromSettings(settingsJson)` → `{ ok, rules }`.
//! - `OverlayEngine.defaultRules()` → the 13 upstream defaults as `{ ok, settings, rules }`.
//! - `OverlayEngine.overlayFromLegacy(isDisabled, isHiddenOnTimeout)` → the
//!   settings that replace the two removed ones.
//! - `OverlayEngine.layoutFor(width, height, current)` → `{ ok, tier, parts }`.
//! - `OverlayEngine.reduce(stateJson, eventJson, nowMs, rulesJson, hasTrace)` →
//!   the next overlay state, with its `next_deadline_ms`.
//! - `OverlayEngine.overlayTrace(cellJson, traceJson, rulesJson)` → the marks,
//!   whether anything stays, and whether the line/border are wanted.
//! - `OverlayEngine.progressTxt(positionMs, lengthMs)` → `"01:23 / 04:00"`.
//! - `OverlayEngine.wheelNotches(stateJson, turnJson)` → whole notches.
//! - `OverlayEngine.mouseAction(sequence)` → the bound action, or `null`.
//! - `OverlayEngine.mouseBindings()` → the default sequence → action list.
//! - `OverlayEngine.isMouseEventEnabled(guardsJson, kind)` → the two flags.
//! - `OverlayEngine.stallReduce(stateJson, eventJson, contextJson)` → the
//!   buffering detector's next state.

use nsh_core::prelude::*;
use serde_json::{Value, json};

use super::input::{
    DEFAULT_MOUSE_BINDINGS, HeldModifiers, MouseEventKind, MouseGuards, WheelDeltaMode,
    WheelNotchState, WheelTurn, action_for_sequence, is_mouse_event_enabled, wheel_notches,
};
use super::layout::{LAYOUT_SLACK_PX, OverlayTier, layout_for, tier_parts};
use super::loading::{StallContext, StallEvent, StallState, reduce as stall_reduce};
use super::marks::{
    CellMarkState, OverlayMode, TraceState, active_marks, has_trace, is_border_wanted,
    is_line_shown_alone,
};
use super::rules::{
    OVERLAY_SETTINGS, OverlayRules, OverlaySettings, OverlayShow, overlay_from_legacy,
};
use super::time::progress_txt;
use super::visibility::{OverlayEvent, OverlayState, reduce as overlay_reduce};

/// The overlay's TSX-facing module.
#[module]
pub struct OverlayEngine;

#[module]
impl OverlayEngine {
    /// Read the 13 playlist overlay settings into the rules the cell overlay
    /// runs on. Unknown extra settings are ignored; an unknown enum string is
    /// an answer with `ok: false` and the offending value named, never a
    /// panic.
    pub fn rules_from_settings(settings_json: String) -> String {
        match parse_settings(&settings_json) {
            Ok(settings) => {
                let rules = OverlayRules::from_settings(&settings);
                ok_value(serde_json::to_value(&rules).unwrap_or(Value::Null))
            }
            Err(error) => failure(error),
        }
    }

    /// The 13 overlay settings at upstream's defaults, and the rules they make
    /// (`settings.py` `_default_settings`).
    pub fn default_rules() -> String {
        let settings = OverlaySettings::default();
        let rules = OverlayRules::from_settings(&settings);

        let settings_json: Value = serde_json::to_value(&settings).unwrap_or(Value::Null);

        let mut body = json!({ "settings": settings_json });
        if let Ok(rules_json) = serde_json::to_value(&rules) {
            body["rules"] = rules_json;
        }

        ok_value(body)
    }

    /// The keys the rules are made of, in upstream's order, with their
    /// defaults as JSON text (`overlay_rules.py:13-27`).
    pub fn setting_keys() -> String {
        let keys: Vec<Value> = OVERLAY_SETTINGS
            .iter()
            .map(|setting| {
                json!({
                    "key": setting.key,
                    "default": serde_json::from_str::<Value>(setting.default_json)
                        .unwrap_or(Value::Null),
                })
            })
            .collect();

        ok_value(json!({ "keys": keys }))
    }

    /// The playlist settings "Disable overlay" and "Hide overlay after
    /// timeout" come to now that "Show overlay" has taken their place
    /// (`overlay_rules.py:89-102`). `null` is a setting the playlist never had,
    /// which is not the same as `false`.
    pub fn overlay_from_legacy(is_disabled: Option<bool>, is_hidden_on_timeout: Option<bool>) -> String {
        let settings = overlay_from_legacy(is_disabled, is_hidden_on_timeout);

        let mut map = serde_json::Map::new();
        for (key, value) in settings {
            map.insert(
                key.to_owned(),
                serde_json::from_str(&value).unwrap_or(Value::String(value)),
            );
        }

        ok_value(Value::Object(map))
    }

    /// The overlay layout for a cell of this size, coming from the one it has
    /// (`layout_for`): `current` is `null` for a cell laid out for the first
    /// time. Answers the tier and the parts that tier shows.
    pub fn layout_for(width: f64, height: f64, current: Option<String>) -> String {
        let current = match current.as_deref() {
            None | Some("") => None,
            Some(name) => match OverlayTier::parse(name) {
                Some(tier) => Some(tier),
                None => {
                    return failure(format!(
                        "Unknown overlay layout {name:?}. Expected one of full, compact, strip, mini."
                    ));
                }
            },
        };

        let tier = layout_for(width, height, current);

        ok_value(json!({
            "tier": tier.as_str(),
            "parts": tier_parts(tier),
            "slack": LAYOUT_SLACK_PX,
        }))
    }

    /// Apply one overlay event at `now_ms` and answer the next state, with the
    /// next moment it has something to do (`next_deadline_ms`).
    pub fn reduce(
        state_json: String,
        event_json: String,
        now_ms: i64,
        rules_json: String,
        has_trace: bool,
    ) -> String {
        let state: OverlayState = match serde_json::from_str(&state_json) {
            Ok(state) => state,
            Err(error) => return failure(format!("Could not read the overlay state: {error}")),
        };
        let event: OverlayEvent = match serde_json::from_str(&event_json) {
            Ok(event) => event,
            Err(error) => return failure(format!("Could not read the overlay event: {error}")),
        };
        let rules: OverlayRules = match serde_json::from_str(&rules_json) {
            Ok(rules) => rules,
            Err(error) => return failure(format!("Could not read the overlay rules: {error}")),
        };

        let next = overlay_reduce(state, &event, now_ms, &rules, has_trace);

        let mut body = serde_json::to_value(&next).unwrap_or(Value::Null);
        if let Value::Object(ref mut map) = body {
            map.insert(
                "next_deadline_ms".to_owned(),
                serde_json::to_value(next.next_deadline_ms()).unwrap_or(Value::Null),
            );
        }

        ok_value(body)
    }

    /// The state a cell's overlay starts at.
    pub fn default_state() -> String {
        ok_value(serde_json::to_value(OverlayState::default()).unwrap_or(Value::Null))
    }

    /// What the cell keeps with its controls gone: the marks it shows (in
    /// display order) and whether anything stays at all.
    pub fn overlay_trace(cell_json: String, trace_json: String, rules_json: String) -> String {
        let cell: CellMarkState = match serde_json::from_str(&cell_json) {
            Ok(cell) => cell,
            Err(error) => return failure(format!("Could not read the cell state: {error}")),
        };
        let trace: TraceState = match serde_json::from_str(&trace_json) {
            Ok(trace) => trace,
            Err(error) => return failure(format!("Could not read the trace state: {error}")),
        };
        let rules: OverlayRules = match serde_json::from_str(&rules_json) {
            Ok(rules) => rules,
            Err(error) => return failure(format!("Could not read the overlay rules: {error}")),
        };

        let marks = active_marks(&cell, &rules);
        let is_kept = has_trace(&rules, &trace, &marks);

        ok_value(json!({
            "marks": marks,
            "has_trace": is_kept,
            "is_line": is_line_shown_alone(&rules, &trace),
            "is_border": is_border_wanted(&rules, &trace),
        }))
    }

    /// The time part: the position over the length (`video_overlay.py`
    /// `_sync_progress_label`), laid out by upstream's `get_time_txt`.
    pub fn progress_txt(position_ms: i64, length_ms: i64) -> String {
        progress_txt(position_ms, length_ms)
    }

    /// One time, laid out against a maximum (`get_time_txt`): a bare position
    /// for the marks and the seek bar's tooltip.
    pub fn time_txt(seconds: i64, max_seconds: Option<i64>) -> String {
        super::time::get_time_txt(seconds, max_seconds, false)
    }

    /// How many whole notches a wheel turn came to, and the accumulator to
    /// hand back next time (`WheelNotches.notches`).
    pub fn wheel_notches(state_json: String, turn_json: String) -> String {
        let state: WheelNotchState = match serde_json::from_str(&state_json) {
            Ok(state) => state,
            Err(error) => return failure(format!("Could not read the wheel state: {error}")),
        };
        let turn: WheelTurn = match serde_json::from_str(&turn_json) {
            Ok(turn) => turn,
            Err(error) => return failure(format!("Could not read the wheel turn: {error}")),
        };

        let result = wheel_notches(&state, &turn);
        let sequence = result.direction.sequence();

        let mut body = serde_json::to_value(&result).unwrap_or(Value::Null);
        if let Value::Object(ref mut map) = body {
            map.insert("sequence".to_owned(), Value::String(sequence));
        }

        ok_value(body)
    }

    /// The action a mouse sequence is bound to (`"Click"`, `"Double Click"`,
    /// `"Ctrl+Wheel-Up"`, `"Middle-Drag"`), or `null` where nothing is bound.
    pub fn mouse_action(sequence: String) -> String {
        match action_for_sequence(&sequence) {
            Some(action) => ok_value(serde_json::to_value(&action).unwrap_or(Value::Null)),
            None => ok_value(Value::Null),
        }
    }

    /// Every default mouse sequence and the action it runs, in upstream's
    /// `params/actions.py` order.
    pub fn mouse_bindings() -> String {
        let bindings: Vec<Value> = DEFAULT_MOUSE_BINDINGS
            .iter()
            .map(|(sequence, action)| {
                json!({
                    "sequence": sequence,
                    "action": serde_json::to_value(action).unwrap_or(Value::Null),
                })
            })
            .collect();

        ok_value(json!({ "bindings": bindings }))
    }

    /// Whether a mouse event of `kind` (`click`, `wheel`, `aux`) reaches the
    /// cell, given the playlist's two guards (`actions.py:342-346`).
    pub fn is_mouse_event_enabled(guards_json: String, kind: String) -> bool {
        let guards: MouseGuards = serde_json::from_str(&guards_json).unwrap_or_default();

        match kind.as_str() {
            "click" => is_mouse_event_enabled(guards, MouseEventKind::Click),
            "wheel" => is_mouse_event_enabled(guards, MouseEventKind::Wheel),
            "aux" => is_mouse_event_enabled(guards, MouseEventKind::Aux),
            // An unknown kind reaches nothing: the shell's own mistake, and
            // doing nothing is the safe answer.
            _ => false,
        }
    }

    /// Apply one event to the buffering detector and answer its next state
    /// (`video_block_buffering.py`).
    pub fn stall_reduce(state_json: String, event_json: String, context_json: String) -> String {
        let state: StallState = match serde_json::from_str(&state_json) {
            Ok(state) => state,
            Err(error) => return failure(format!("Could not read the stall state: {error}")),
        };
        let event: StallEvent = match serde_json::from_str(&event_json) {
            Ok(event) => event,
            Err(error) => return failure(format!("Could not read the stall event: {error}")),
        };
        let context: StallContext = match serde_json::from_str(&context_json) {
            Ok(context) => context,
            Err(error) => return failure(format!("Could not read the stall context: {error}")),
        };

        let next = stall_reduce(state, &event, &context);

        ok_value(serde_json::to_value(&next).unwrap_or(Value::Null))
    }

    /// The mode strings the shell sets on a cell (`video`, `stopped`,
    /// `loading`, `held`, `error`), and the guard flags' own names — a version
    /// check the shell can run without hard-coding them.
    pub fn describe() -> String {
        ok_value(json!({
            "modes": [
                OverlayMode::Video.as_str(),
                OverlayMode::Stopped.as_str(),
                OverlayMode::Loading.as_str(),
                OverlayMode::Held.as_str(),
                OverlayMode::Error.as_str(),
            ],
            "shows": OverlayShow::ALL.map(OverlayShow::as_str),
            "tiers": OverlayTier::ALL.map(OverlayTier::as_str),
            "delta_modes": [
                WheelDeltaMode::Lines,
                WheelDeltaMode::Points,
            ],
            "modifiers": HeldModifiers::default(),
        }))
    }
}

/// `{ ok: false, error }`: the shape every failure of this module has.
fn failure(error: String) -> String {
    json!({ "ok": false, "error": error }).to_string()
}

/// `{ ok: true, value }`: every successful answer has the same two keys, so a
/// payload can never be confused with the envelope (a `null` action, an empty
/// legacy-settings map and an unbound sequence all read the same way).
fn ok_value(body: Value) -> String {
    json!({ "ok": true, "value": body }).to_string()
}

/// Read a settings map, naming what was wrong when it cannot.
fn parse_settings(settings_json: &str) -> Result<OverlaySettings, String> {
    serde_json::from_str::<OverlaySettings>(settings_json)
        .map_err(|error| format!("Could not read the overlay settings: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_settings_map_reads_into_rules() {
        let answer = OverlayEngine::rules_from_settings(
            r#"{"overlay_show":"never","overlay_parts":["title"],"overlay_marks_shown":[],
                "overlay_delayed":true,"overlay_delay":0.3,"overlay_timeout":3,
                "overlay_keep_pointed":true,"overlay_fade":true,"overlay_on_load":false,
                "overlay_line":false,"overlay_marks":false,"overlay_opacity":70,
                "show_overlay_border":true}"#
                .to_owned(),
        );
        let value: Value = serde_json::from_str(&answer).expect("JSON");

        assert_eq!(value["ok"], true);
        assert_eq!(value["value"]["show"], "never");
        assert_eq!(value["value"]["is_never"], true);
        assert_eq!(value["value"]["parts"][0], "title");
        assert_eq!(value["value"]["delay_ms"], 300);
    }

    #[test]
    fn a_bad_setting_is_an_answer_not_a_panic() {
        let value: Value = serde_json::from_str(&OverlayEngine::rules_from_settings(
            r#"{"overlay_show":"sometimes"}"#.to_owned(),
        ))
        .expect("JSON");

        assert_eq!(value["ok"], false);
        assert!(
            value["error"].as_str().unwrap_or("").contains("sometimes"),
            "{value}"
        );
    }

    #[test]
    fn the_defaults_are_upstreams() {
        let value: Value = serde_json::from_str(&OverlayEngine::default_rules()).expect("JSON");

        assert_eq!(value["ok"], true);
        assert_eq!(value["value"]["settings"]["overlay_show"], "pointer");
        assert_eq!(value["value"]["settings"]["overlay_delay"], 0.3);
        assert_eq!(value["value"]["rules"]["delay_ms"], 300);
        assert_eq!(value["value"]["rules"]["timeout_s"], 3);
        assert_eq!(value["value"]["rules"]["opacity"], 70);
        assert_eq!(value["value"]["rules"]["parts"][0], "title");
        assert_eq!(value["value"]["rules"]["mark_kinds"][0], "paused");
    }

    #[test]
    fn the_layout_answers_the_tier_and_its_parts() {
        let value: Value =
            serde_json::from_str(&OverlayEngine::layout_for(300.0, 160.0, None)).expect("JSON");

        assert_eq!(value["ok"], true);
        assert_eq!(value["value"]["tier"], "compact");
        assert!(
            !value["value"]["parts"]
                .as_array()
                .expect("parts")
                .iter()
                .any(|part| part == "size"),
            "compact leaves the size buttons out"
        );

        let bad: Value =
            serde_json::from_str(&OverlayEngine::layout_for(300.0, 160.0, Some("huge".to_owned())))
                .expect("JSON");
        assert_eq!(bad["ok"], false);
        assert!(bad["error"].as_str().unwrap_or("").contains("huge"));
    }

    #[test]
    fn the_reducer_answers_the_next_state_and_its_deadline() {
        let rules = OverlayEngine::default_rules();
        let rules: Value = serde_json::from_str(&rules).expect("JSON");
        let rules_json = rules["value"]["rules"].to_string();

        let state_json = OverlayEngine::default_state();
        let value: Value = serde_json::from_str(&OverlayEngine::reduce(
            state_json,
            r#"{"type":"pointer_enter","is_real_move":true}"#.to_owned(),
            1_000,
            rules_json,
            false,
        ))
        .expect("JSON");

        assert_eq!(value["ok"], true);
        assert_eq!(value["value"]["is_up"], false);
        assert_eq!(value["value"]["delay_deadline_ms"], 1_300);
        assert_eq!(value["value"]["next_deadline_ms"], 1_300);
    }

    #[test]
    fn a_bad_event_is_an_answer_not_a_panic() {
        let value: Value = serde_json::from_str(&OverlayEngine::reduce(
            "{}".to_owned(),
            r#"{"type":"teleport"}"#.to_owned(),
            0,
            "{}".to_owned(),
            false,
        ))
        .expect("JSON");

        assert_eq!(value["ok"], false);
        assert!(value["error"].as_str().unwrap_or("").contains("overlay event"));
    }

    #[test]
    fn the_trace_answers_marks_and_whether_anything_stays() {
        let rules: Value =
            serde_json::from_str(&OverlayEngine::default_rules()).expect("JSON");
        let rules_json = rules["value"]["rules"].to_string();

        let value: Value = serde_json::from_str(&OverlayEngine::overlay_trace(
            r#"{"mode":"video","is_playing":false}"#.to_owned(),
            r#"{"is_active":false,"length_ms":60000,"position_ms":1000}"#.to_owned(),
            rules_json,
        ))
        .expect("JSON");

        // The default playlist leaves marks off, so nothing stays.
        assert_eq!(value["ok"], true);
        assert_eq!(value["value"]["marks"].as_array().expect("marks").len(), 0);
        assert_eq!(value["value"]["has_trace"], false);
    }

    #[test]
    fn the_wheel_answer_carries_the_notches_and_the_sequence() {
        let value: Value = serde_json::from_str(&OverlayEngine::wheel_notches(
            "{}".to_owned(),
            r#"{"delta_x":0,"delta_y":3,"delta_mode":"lines","timestamp_ms":0}"#.to_owned(),
        ))
        .expect("JSON");

        assert_eq!(value["ok"], true);
        assert_eq!(value["value"]["notches"], 3);
        assert_eq!(value["value"]["sequence"], "Wheel-Down");
        assert_eq!(value["value"]["direction"]["is_positive"], true);
    }

    #[test]
    fn an_unbound_sequence_answers_null() {
        let value: Value =
            serde_json::from_str(&OverlayEngine::mouse_action("Back-Click".to_owned()))
                .expect("JSON");

        assert_eq!(value["ok"], true);
        assert!(value["value"].is_null());
    }

    #[test]
    fn the_guards_are_read_by_name() {
        let guards = r#"{"disable_mouse_click_events":true,"disable_mouse_wheel_events":false}"#;

        assert!(!OverlayEngine::is_mouse_event_enabled(guards.to_owned(), "click".to_owned()));
        assert!(OverlayEngine::is_mouse_event_enabled(guards.to_owned(), "wheel".to_owned()));
        assert!(OverlayEngine::is_mouse_event_enabled(guards.to_owned(), "aux".to_owned()));
        assert!(!OverlayEngine::is_mouse_event_enabled(guards.to_owned(), "sneeze".to_owned()));
    }

    #[test]
    fn the_stall_reducer_answers_a_boolean() {
        let value: Value = serde_json::from_str(&OverlayEngine::stall_reduce(
            "{}".to_owned(),
            r#"{"type":"time","time_ms":0}"#.to_owned(),
            r#"{"is_watched":true,"ms_per_frame":40,"rate":1,"now_ms":0}"#.to_owned(),
        ))
        .expect("JSON");

        assert_eq!(value["ok"], true);
        assert_eq!(value["value"]["deadline_ms"], 1_000);
        assert_eq!(value["value"]["is_waiting"], false);
    }

    #[test]
    fn legacy_settings_answer_json_values() {
        let value: Value =
            serde_json::from_str(&OverlayEngine::overlay_from_legacy(Some(true), None))
                .expect("JSON");

        assert_eq!(value["ok"], true);
        assert_eq!(value["value"]["overlay_show"], "never");
        assert_eq!(value["value"]["show_overlay_border"], false);

        let none: Value =
            serde_json::from_str(&OverlayEngine::overlay_from_legacy(None, None)).expect("JSON");
        assert_eq!(none["ok"], true);
        assert!(none["value"].get("overlay_show").is_none());
    }
}
