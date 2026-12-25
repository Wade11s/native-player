//! The `ActionCommands` nshm: what TSX asks of the action registry's pure
//! Rust side (P1.7, issue #13).
//!
//! Every method is **pure and state-free**: the TSX store owns the active
//! cell, the manifest and the menu state, and hands them in. That keeps the
//! reducer's rules in one place (`src/actions/active_cell.rs`, proved by
//! `cargo test`) and lets hot reload keep the UI state.
//!
//! Surface:
//!
//! - `ActionCommands.evalLogic(exprJson, contextJson)` — one upstream
//!   predicate tree.
//! - `ActionCommands.evaluateAction(entryJson, contextJson)` — an oracle
//!   entry's `show_if`/`enable_if`/`toggle`/`check_if`.
//! - `ActionCommands.activeCellReduce(stateJson, eventJson)` — the next
//!   active-cell state.
//! - `ActionCommands.isMouseSequence(text)` — upstream's mouse sequences.
//! - `ActionCommands.seekSteps()` — the three upstream seek steps.
//! - `ActionCommands.seekDeltaMs(slot, direction)` — one seek press.
//! - `ActionCommands.nextRate(current, direction)` — one rate press.
//! - `ActionCommands.nextVolumePercent(current, direction, maximum)`.
//! - `ActionCommands.keymapOracle()` — the golden oracle's keyboard-only
//!   summary, read by the TSX shortcut-parity test (`upstream_actions.json`
//!   is embedded at compile time, so no test-time Python and no second copy
//!   of the oracle).
//!
//! Answers that can fail answer `{"ok": false, "error": "…"}` rather than
//! throwing across the bridge (the convention `PlaylistCodec` and the
//! `OverlayEngine` set).

use std::sync::OnceLock;

use nsh_core::prelude::*;
use serde_json::{Value, json};

use super::active_cell::{ActiveCellEvent, ActiveCellState, reduce as reduce_active_cell};
use super::keys::{is_keyboard_sequence, is_mouse_sequence, keyboard_sequences};
use super::logic::{LogicContext, eval};
use super::predicates::ActionPredicates;
use super::steps::{
    SeekStep, next_rate, next_volume_percent, seek_step_label, seek_step_ms,
};

/// The golden upstream oracle, committed unchanged under `tests/fixtures`.
const UPSTREAM_ACTIONS: &str =
    include_str!("../../tests/fixtures/actions/upstream_actions.json");

/// The parsed oracle, built once per process.
fn oracle() -> &'static Value {
    static ORACLE: OnceLock<Value> = OnceLock::new();
    ORACLE.get_or_init(|| {
        serde_json::from_str(UPSTREAM_ACTIONS).expect("the committed action oracle is JSON")
    })
}

/// The action registry's TSX-facing module.
#[module]
pub struct ActionCommands;

#[module]
impl ActionCommands {
    /// Evaluate one upstream predicate tree against a context of flags and
    /// parameters. Unknown flags and predicates are `false`; a malformed
    /// expression is `false` too, never a panic.
    pub fn eval_logic(expr_json: String, context_json: String) -> bool {
        match serde_json::from_str::<Value>(&expr_json) {
            Ok(expr) => {
                let context_value: Value =
                    serde_json::from_str(&context_json).unwrap_or(Value::Null);
                let context = LogicContext::from_json(&context_value);
                eval(&expr, &context)
            }
            Err(_) => false,
        }
    }

    /// An oracle entry's conditions as `{ shown, enabled, checked }`
    /// (`checked` is `null` for an item that is not checkable).
    pub fn evaluate_action(entry_json: String, context_json: String) -> String {
        let entry: Value = match serde_json::from_str(&entry_json) {
            Ok(entry) => entry,
            Err(error) => return failure(format!("not an action entry: {error}")),
        };
        let context_value: Value = match serde_json::from_str(&context_json) {
            Ok(value) => value,
            Err(error) => return failure(format!("not a context object: {error}")),
        };
        let context = LogicContext::from_json(&context_value);
        let predicates = ActionPredicates::from_entry(&entry);

        ok_value(json!({
            "shown": predicates.is_shown(&context),
            "enabled": predicates.is_enabled(&context),
            "checked": predicates.is_checked(&context),
        }))
    }

    /// Apply one active-cell event and answer the next state
    /// (`{"ok": true, "state": {...}}`).
    pub fn active_cell_reduce(state_json: String, event_json: String) -> String {
        let state: ActiveCellState = match serde_json::from_str(&state_json) {
            Ok(state) => state,
            Err(error) => return failure(format!("not an active-cell state: {error}")),
        };
        let event: ActiveCellEvent = match serde_json::from_str(&event_json) {
            Ok(event) => event,
            Err(error) => return failure(format!("not an active-cell event: {error}")),
        };

        let next = reduce_active_cell(&state, &event);
        ok_value(json!({
            "state": serde_json::to_value(next).unwrap_or(Value::Null),
        }))
    }

    /// Whether `sequence` is one of upstream's mouse sequences.
    pub fn is_mouse_sequence(sequence: String) -> bool {
        is_mouse_sequence(&sequence)
    }

    /// The three upstream seek steps: slot, seconds, milliseconds and label.
    pub fn seek_steps() -> String {
        let steps: Vec<Value> = SeekStep::ALL
            .into_iter()
            .map(|step| {
                let seconds = step.default_seconds();
                json!({
                    "slot": step.as_str(),
                    "seconds": seconds,
                    "milliseconds": seek_step_ms(seconds),
                    "label": seek_step_label(seconds),
                })
            })
            .collect();

        ok_value(json!({ "steps": steps }))
    }

    /// How far one seek press of `slot` moves: positive forward, negative
    /// backward, `0` for an unknown slot.
    pub fn seek_delta_ms(slot: String, direction: i32) -> i64 {
        match SeekStep::parse(&slot) {
            Some(step) => seek_step_ms(step.default_seconds()) * i64::from(direction.signum()),
            None => 0,
        }
    }

    /// One playback-rate press: `direction` is `1`, `-1` or `0` (normal).
    pub fn next_rate(current: f64, direction: i32) -> f64 {
        next_rate(current, direction)
    }

    /// One volume press in percent, clamped to `maximum`.
    pub fn next_volume_percent(current: f64, direction: i32, maximum: f64) -> f64 {
        next_volume_percent(current, direction, maximum)
    }

    /// The golden oracle's keyboard-only summary: every upstream action's
    /// title and its keyboard chords (mouse sequences and media keys
    /// filtered out), plus the counts. `src/features/actions/shortcutParity`
    /// compares the manifest with this.
    pub fn keymap_oracle() -> String {
        let oracle = oracle();
        let empty = serde_json::Map::new();
        let actions = oracle.get("actions").and_then(Value::as_object).unwrap_or(&empty);

        let mut summary = serde_json::Map::new();
        for (name, entry) in actions {
            let mut keyboard: Vec<String> = entry
                .get("keys")
                .and_then(Value::as_array)
                .map(|keys| {
                    let keys: Vec<String> = keys
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect();
                    keyboard_sequences(&keys)
                })
                .unwrap_or_default();

            if let Some(key) = entry.get("key").and_then(Value::as_str) {
                if is_keyboard_sequence(key) {
                    keyboard.push(key.to_owned());
                }
            }

            summary.insert(
                name.clone(),
                json!({
                    "title": entry.get("title").cloned().unwrap_or(Value::Null),
                    "keyboardKeys": keyboard,
                }),
            );
        }

        ok_value(json!({
            "upstreamCommit": oracle.get("upstream_commit").cloned().unwrap_or(Value::Null),
            "actionCount": oracle.get("action_count").cloned().unwrap_or(Value::Null),
            "evalErrorCount": oracle.get("eval_error_count").cloned().unwrap_or(Value::Null),
            "actions": summary,
        }))
    }
}

/// The `{"ok": true, …}` envelope every answer uses.
fn ok_value(value: Value) -> String {
    match value {
        Value::Object(mut object) => {
            object.insert("ok".to_owned(), Value::Bool(true));
            Value::Object(object).to_string()
        }
        other => json!({ "ok": true, "value": other }).to_string(),
    }
}

/// The `{"ok": false, "error": …}` envelope.
fn failure(error: String) -> String {
    json!({ "ok": false, "error": error }).to_string()
}

/// Compile-time checks the bridge relies on.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_embedded_oracle_is_the_committed_fixture() {
        let oracle = oracle();
        assert_eq!(oracle["action_count"], 606);
        assert_eq!(oracle["eval_error_count"], 0);
        assert_eq!(
            oracle["actions"].as_object().map(serde_json::Map::len),
            Some(606)
        );
        assert_eq!(
            oracle["menu_submenus"].as_object().map(serde_json::Map::len),
            Some(63)
        );
    }

    #[test]
    fn the_bridge_answers_ok_envelopes() {
        let answer: Value = serde_json::from_str(&ActionCommands::active_cell_reduce(
            "{}".to_owned(),
            r#"{"type":"press","id":"a"}"#.to_owned(),
        ))
        .expect("JSON");
        assert_eq!(answer["ok"], true);

        let answer: Value =
            serde_json::from_str(&ActionCommands::active_cell_reduce(
                "not json".to_owned(),
                "{}".to_owned(),
            ))
            .expect("JSON");
        assert_eq!(answer["ok"], false);
    }

    #[test]
    fn the_oracle_summary_keeps_keyboard_chords_and_drops_mouse_sequences() {
        let answer: Value = serde_json::from_str(&ActionCommands::keymap_oracle()).expect("JSON");
        assert_eq!(answer["ok"], true);

        let play_pause = &answer["actions"]["Play / Pause"]["keyboardKeys"];
        assert_eq!(play_pause, &json!(["Ctrl+Space"]));

        let close = &answer["actions"]["Close"]["keyboardKeys"];
        assert_eq!(close, &json!(["Ctrl+W", "Ctrl+F4"]));

        let next_video = &answer["actions"]["Next Video"]["keyboardKeys"];
        assert_eq!(next_video, &json!(["N"]), "the media key is filtered out");

        assert_eq!(answer["actions"]["Settings"]["keyboardKeys"], json!(["F6"]));
    }

    #[test]
    fn the_step_helpers_answer_upstreams_numbers() {
        let answer: Value = serde_json::from_str(&ActionCommands::seek_steps()).expect("JSON");
        assert_eq!(answer["steps"][0]["label"], "5s");
        assert_eq!(answer["steps"][1]["milliseconds"], 15000);
        assert_eq!(CommandSeek::delta("medium", 1), 15000);
        assert_eq!(CommandSeek::delta("long", -1), -30000);
        assert_eq!(CommandSeek::delta("nope", 1), 0);
        assert_eq!(ActionCommands::next_rate(1.0, 1), 1.1);
        assert_eq!(ActionCommands::next_volume_percent(50.0, 1, 100.0), 55.0);
        assert_eq!(super::super::steps::VOLUME_MAXIMUMS, [100, 150, 200]);
    }

    #[test]
    fn the_evaluator_answers_an_oracle_entry() {
        let entry = json!({
            "show_if": "is_active_pausable",
            "toggle": ["is_active_param_set_to", "is_paused", false]
        })
        .to_string();
        let context = json!({
            "flags": {"is_active_pausable": true},
            "params": {"is_paused": false}
        })
        .to_string();

        let answer: Value =
            serde_json::from_str(&ActionCommands::evaluate_action(entry, context)).expect("JSON");
        assert_eq!(answer["shown"], true);
        assert_eq!(answer["enabled"], true);
        assert_eq!(answer["checked"], true);
    }

    /// `seek_delta_ms` is a module method; this alias keeps the test readable.
    struct CommandSeek;

    impl CommandSeek {
        fn delta(slot: &str, direction: i32) -> i64 {
            ActionCommands::seek_delta_ms(slot.to_owned(), direction)
        }
    }
}
