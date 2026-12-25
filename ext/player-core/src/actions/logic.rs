//! The upstream `LOGIC` predicate trees (P1.7, issue #13).
//!
//! Upstream GridPlayer describes which menu items are shown, enabled and
//! checked with small data structures built by
//! `gridplayer/utils/command_helpers.py` (`AND`, `OR`, `NOT`,
//! `ParamIsSetTo`, …). The golden oracle
//! (`tests/fixtures/actions/upstream_actions.json`) serializes them as JSON:
//!
//! ```json
//! "show_if": {"__logic__": "AND", "args": ["is_single_mode", "is_more_than_one_video"]}
//! "show_if": {"__logic__": "NOT", "arg": ["is_active_param_set_to", "is_paused", true]}
//! "toggle":  ["is_active_param_set_to", "is_paused", false]
//! "show_if": "is_active_pausable"
//! ```
//!
//! This module evaluates those trees against NativePlayer's own typed
//! context state — a set of named flags plus a parameter map — **without**
//! `eval`, dynamic code loading or any stringly dispatch. An unknown flag or
//! predicate is `false` (deterministic, documented), never a panic: the
//! oracle is external input and a future upstream entry must not be able to
//! crash the app.
//!
//! The port is deliberately small. Upstream's helpers also carry
//! `is_audio_effect_possible("levelling")`-style checks that consult libmpv
//! abilities; those are not P1.7 scope (they belong to the parameters dialogs,
//! P2.2/P2.3), so the evaluator answers `false` for them and the manifest
//! simply does not expose such an action yet.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

/// A named flag or parameter context an expression is evaluated against.
///
/// `flags` are upstream's context predicates that are simply on or off for
/// the current state (`is_active_pausable`, `is_single_mode`, …). `params`
/// are the values the `is_*_param_set_to` predicates compare against
/// (`is_paused`, `is_muted`, `cell_view_mode`, …).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LogicContext {
    /// Boolean context flags, by upstream name.
    pub flags: BTreeMap<String, bool>,
    /// Values `is_active_param_set_to` and friends compare against.
    pub params: BTreeMap<String, Value>,
}

impl LogicContext {
    /// Build the context from the two JSON objects the TSX bridge sends
    /// (`{"flags": {…}, "params": {…}}`, or just a flat params object).
    pub fn from_json(value: &Value) -> Self {
        let mut context = Self::default();

        if let Some(object) = value.as_object() {
            if let Some(flags) = object.get("flags").and_then(Value::as_object) {
                for (name, value) in flags {
                    context
                        .flags
                        .insert(name.clone(), value.as_bool().unwrap_or(false));
                }
            }

            let params = object.get("params").and_then(Value::as_object);
            match params {
                Some(params) => {
                    for (name, value) in params {
                        context.params.insert(name.clone(), value.clone());
                    }
                }
                None => {
                    // A flat object of params: convenient for the bridge and
                    // for tests that only carry parameters.
                    for (name, value) in object {
                        if name != "flags" {
                            context.params.insert(name.clone(), value.clone());
                        }
                    }
                }
            }
        }

        context
    }

    /// One flag, `false` when it is not in the context.
    pub fn flag(&self, name: &str) -> bool {
        self.flags.get(name).copied().unwrap_or(false)
    }

    /// One parameter, absent when the context does not carry it.
    pub fn param(&self, name: &str) -> Option<&Value> {
        self.params.get(name)
    }
}

/// Evaluates one upstream predicate expression.
///
/// A `null` expression is `false`: upstream never writes one, and an absent
/// condition is handled by the caller (`show_if` missing means "show"), not
/// here.
pub fn eval(expr: &Value, context: &LogicContext) -> bool {
    match expr {
        Value::Bool(value) => *value,
        Value::Null => false,
        Value::String(flag) => context.flag(flag),
        Value::Array(call) => eval_call(call, context),
        Value::Object(object) => eval_logic_object(object, context),
        Value::Number(number) => number.as_f64().is_some_and(|value| value != 0.0),
    }
}

/// Evaluates a predicate call — upstream's `[predicate, *args]` shape.
fn eval_call(call: &[Value], context: &LogicContext) -> bool {
    let Some(name) = call.first().and_then(Value::as_str) else {
        return false;
    };

    match name {
        "is_active_param_set_to" | "is_all_videos_param_set_to" => {
            let (Some(param), Some(expected)) = (call.get(1).and_then(Value::as_str), call.get(2))
            else {
                return false;
            };
            context
                .param(param)
                .is_some_and(|actual| actual == expected)
        }
        _ => {
            // `is_grid_mode_set_to("auto_rows")`, `is_seek_sync_mode_set_to(…)`
            // and the rest read one parameter whose name is the predicate
            // without its `is_` prefix and `_set_to` suffix, compared with
            // the first argument (`params/actions.py` uses the same shape for
            // every choice group).
            if let Some(param) = predicate_param_name(name) {
                if let Some(expected) = call.get(1) {
                    if let Some(actual) = context.param(param) {
                        return actual == expected;
                    }
                }
            }

            // A parameter named after the predicate itself: the TSX bridge
            // flattens simple checks into `{"is_fullscreen": true}`.
            context.param(name).is_some_and(|value| match call.get(1) {
                Some(expected) => value == expected,
                None => value.as_bool().unwrap_or(false),
            })
        }
    }
}

/// The parameter a `is_<parameter>_set_to` predicate reads, if the name has
/// that shape.
fn predicate_param_name(name: &str) -> Option<&str> {
    name.strip_prefix("is_")?.strip_suffix("_set_to")
}

/// Evaluates upstream's `{"__logic__": "AND" | "OR" | "NOT"}` objects.
fn eval_logic_object(object: &Map<String, Value>, context: &LogicContext) -> bool {
    let Some(operator) = object.get("__logic__").and_then(Value::as_str) else {
        return false;
    };

    match operator {
        "AND" => object
            .get("args")
            .and_then(Value::as_array)
            .is_some_and(|args| args.iter().all(|arg| eval(arg, context))),
        "OR" => object
            .get("args")
            .and_then(Value::as_array)
            .is_some_and(|args| args.iter().any(|arg| eval(arg, context))),
        "NOT" => object
            .get("arg")
            .is_some_and(|arg| !eval(arg, context)),
        _ => false,
    }
}

/// Upstream semantics for an absent condition: `show_if`/`enable_if` missing
/// means "shown"/"enabled", and a present one is evaluated.
pub fn eval_optional(spec: Option<&Value>, context: &LogicContext) -> bool {
    match spec {
        None | Some(Value::Null) => true,
        Some(spec) => eval(spec, context),
    }
}

/// The checked state of an action: upstream's `toggle` is a predicate that is
/// true when the item is checked, and `check_if` is the same check for a
/// choice. A `toggle` of the form `["…", "param", expected]` is just another
/// predicate call.
pub fn eval_toggle(toggle: Option<&Value>, context: &LogicContext) -> Option<bool> {
    toggle.map(|spec| eval(spec, context))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn context() -> LogicContext {
        let mut context = LogicContext::default();
        context.flags.insert("is_active_pausable".into(), true);
        context.flags.insert("is_single_mode".into(), false);
        context.flags.insert("is_more_than_one_video".into(), true);
        context
            .params
            .insert("is_paused".into(), json!(false));
        context
            .params
            .insert("cell_view_mode".into(), json!("fill"));
        context.params.insert("grid_mode".into(), json!("auto_rows"));
        context
    }

    #[test]
    fn a_bare_string_is_a_flag() {
        assert!(eval(&json!("is_active_pausable"), &context()));
        assert!(!eval(&json!("is_single_mode"), &context()));
        assert!(!eval(&json!("is_unknown"), &context()));
    }

    #[test]
    fn an_and_tree_requires_every_arg() {
        let expr = json!({
            "__logic__": "AND",
            "args": ["is_active_pausable", "is_more_than_one_video"]
        });
        assert!(eval(&expr, &context()));

        let expr = json!({
            "__logic__": "AND",
            "args": ["is_active_pausable", "is_single_mode"]
        });
        assert!(!eval(&expr, &context()));
    }

    #[test]
    fn an_or_tree_takes_one_arg_and_a_not_tree_inverts_one() {
        let expr = json!({
            "__logic__": "OR",
            "args": ["is_single_mode", "is_more_than_one_video"]
        });
        assert!(eval(&expr, &context()));

        let expr = json!({"__logic__": "NOT", "arg": "is_single_mode"});
        assert!(eval(&expr, &context()));

        let nested = json!({
            "__logic__": "NOT",
            "arg": {"__logic__": "OR", "args": ["is_single_mode", "is_active_pausable"]}
        });
        assert!(!eval(&nested, &context()));
    }

    #[test]
    fn param_predicates_compare_the_parameter_value() {
        assert!(eval(
            &json!(["is_active_param_set_to", "is_paused", false]),
            &context()
        ));
        assert!(!eval(
            &json!(["is_active_param_set_to", "is_paused", true]),
            &context()
        ));
        assert!(eval(
            &json!(["is_active_param_set_to", "cell_view_mode", "fill"]),
            &context()
        ));
        assert!(eval(
            &json!(["is_grid_mode_set_to", "auto_rows"]),
            &context()
        ));
        assert!(!eval(
            &json!(["is_grid_mode_set_to", "fixed"]),
            &context()
        ));
        // An unknown parameter is a miss, never a panic.
        assert!(!eval(
            &json!(["is_active_param_set_to", "nope", true]),
            &context()
        ));
    }

    #[test]
    fn an_absent_condition_is_true_and_a_present_one_is_evaluated() {
        assert!(eval_optional(None, &context()));
        assert!(eval_optional(Some(&Value::Null), &context()));
        assert!(eval_optional(Some(&json!("is_active_pausable")), &context()));
        assert!(!eval_optional(Some(&json!("is_single_mode")), &context()));
    }

    #[test]
    fn unknown_operators_and_malformed_trees_are_false() {
        assert!(!eval(&json!({"__logic__": "XOR", "args": [true]}), &context()));
        assert!(!eval(&json!({"__logic__": "AND"}), &context()));
        assert!(!eval(&json!({"no": "operator"}), &context()));
        assert!(!eval(&json!([]), &context()));
    }

    #[test]
    fn a_flat_params_object_is_accepted_like_the_bridge_sends_it() {
        let context = LogicContext::from_json(&json!({
            "flags": {"is_active_pausable": true},
            "params": {"is_paused": false}
        }));
        assert!(context.flag("is_active_pausable"));
        assert_eq!(context.param("is_paused"), Some(&json!(false)));

        let flat = LogicContext::from_json(&json!({"is_paused": true}));
        assert_eq!(flat.param("is_paused"), Some(&json!(true)));
        assert!(!flat.flag("is_paused"));
    }
}
