//! Predicate parity against the oracle (P1.7, issue #13).
//!
//! The unit tests in `src/actions/logic.rs` cover the evaluator's shapes.
//! This file drives the **oracle's own** predicate values: every
//! `toggle`/`check_if` parameter comparison is evaluated with the expected
//! value and with a contradictory one, so the port is tested against all the
//! condition shapes upstream actually writes, not only the three examples a
//! unit test happens to pick.

use player_core::actions::logic::{LogicContext, eval};
use player_core::actions::predicates::ActionPredicates;
use serde_json::{Value, json};

fn oracle() -> Value {
    serde_json::from_str(include_str!("fixtures/actions/upstream_actions.json"))
        .expect("valid oracle")
}

/// The parameter comparison a `toggle`/`check_if` spec carries, when it is
/// the common `["is_active_param_set_to", "param", value]` shape.
fn param_comparison(spec: &Value) -> Option<(&str, &Value)> {
    let call = spec.as_array()?;
    if call.len() != 3 {
        return None;
    }
    if call[0].as_str()? != "is_active_param_set_to" {
        return None;
    }
    Some((call[1].as_str()?, &call[2]))
}

fn context_with(param: &str, value: &Value) -> LogicContext {
    let mut context = LogicContext::default();
    context.params.insert(param.to_owned(), value.clone());
    context
}

#[test]
fn every_toggle_and_choice_parameter_compares_the_way_upstream_means() {
    let oracle = oracle();
    let actions = oracle["actions"].as_object().expect("actions");

    let mut checked = 0;

    for (name, entry) in actions {
        let predicates = ActionPredicates::from_entry(entry);

        for spec in [predicates.toggle.as_ref(), predicates.check_if.as_ref()]
            .into_iter()
            .flatten()
        {
            let Some((param, expected)) = param_comparison(spec) else {
                continue;
            };

            // With the expected value the condition is true.
            assert_eq!(
                eval(spec, &context_with(param, expected)),
                true,
                "{name}: {param} == {expected}"
            );

            // With a contradictory one it is false. Booleans and strings are
            // the two shapes upstream compares.
            let other = match expected {
                Value::Bool(value) => Value::Bool(!value),
                Value::String(value) => Value::String(format!("{value}?")),
                Value::Number(value) => json!(value.as_f64().unwrap() + 1.0),
                other => other.clone(),
            };
            assert_eq!(
                eval(spec, &context_with(param, &other)),
                false,
                "{name}: {param} == {other} must be false"
            );

            checked += 1;
        }
    }

    assert_eq!(
        checked, 121,
        "the oracle's `is_active_param_set_to` toggle/check_if comparisons"
    );
}

#[test]
fn choice_titles_are_checked_only_where_the_value_matches() {
    let oracle = oracle();
    let actions = oracle["actions"].as_object().expect("actions");

    let mut context = LogicContext::default();
    context.flags.insert("is_active_has_video".into(), true);
    context.flags.insert("is_active_initialized".into(), true);
    context
        .params
        .insert("cell_view_mode".into(), json!("fit"));
    context
        .params
        .insert("aspect_ratio".into(), json!("16:9"));
    context
        .params
        .insert("audio_channel_mode".into(), json!("stereo"));

    let view_mode = |name: &str| {
        ActionPredicates::from_entry(&actions[name]).is_checked(&context)
    };

    assert_eq!(view_mode("View Mode Fit"), Some(true));
    assert_eq!(view_mode("View Mode Fill"), Some(false));
    assert_eq!(view_mode("View Mode Stretch"), Some(false));

    let aspect = |name: &str| {
        ActionPredicates::from_entry(&actions[name]).is_checked(&context)
    };
    assert_eq!(aspect("Aspect Ratio 16:9"), Some(true));
    assert_eq!(aspect("Aspect Ratio 4:3"), Some(false));

    let audio = |name: &str| {
        ActionPredicates::from_entry(&actions[name]).is_checked(&context)
    };
    assert_eq!(audio("Audio Mode - Stereo"), Some(true));
    assert_eq!(audio("Audio Mode - Mono"), Some(false));
}

#[test]
fn every_show_if_and_enable_if_spec_answers_a_bool_in_both_polarities() {
    let oracle = oracle();
    let actions = oracle["actions"].as_object().expect("actions");

    let all_on = LogicContext::from_json(&json!({
        "flags": {
            "is_active_pausable": true,
            "is_active_stoppable": true,
            "is_active_initialized": true,
            "is_active_seekable": true,
            "is_active_navigable": true,
            "is_active_has_video": true,
            "is_active_has_audio": true,
            "is_active_has_subtitles": true,
            "is_active_has_chapters": true,
            "is_active_local_file": true,
            "is_single_mode": true,
            "is_more_than_one_video": true,
            "is_videos": true,
            "is_playlist_saved": true,
            "is_playlist_changed": true,
            "is_fullscreen": true,
            "is_view_sync": true,
            "is_pause_sync": true,
            "is_rate_sync": true,
            "is_grid_size_auto": true,
            "is_grid_line_snap": true
        },
        "params": {
            "is_paused": false,
            "is_muted": false,
            "cell_view_mode": "fill",
            "aspect_ratio": "16:9",
            "transform": "none",
            "grid_mode": "auto_rows",
            "seek_sync_mode": "percent",
            "strip_mode": "off"
        }
    }));
    let all_off = LogicContext::default();

    let mut evaluated = 0;

    for (name, entry) in actions {
        let predicates = ActionPredicates::from_entry(entry);

        for context in [&all_on, &all_off] {
            let shown = predicates.is_shown(context);
            let enabled = predicates.is_enabled(context);
            assert!(
                !enabled || shown,
                "{name}: an enabled item must be shown"
            );
            let _ = predicates.is_checked(context);
        }

        if predicates.show_if.is_some() {
            evaluated += 1;
        }
        if predicates.enable_if.is_some() {
            evaluated += 1;
        }
    }

    assert!(evaluated > 600, "show_if+enable_if specs: {evaluated}");
}
