//! The golden upstream action oracle (P1.7, issue #13).
//!
//! `tests/fixtures/actions/upstream_actions.json` is upstream
//! `vzhd1701/gridplayer`'s `params/actions.py` `ACTIONS` plus
//! `params/menu.py`'s `SUBMENUS`/`SECTIONS`, evaluated once in pure Python at
//! commit `0d395209d6a59a98c64019ab0fbe92d147602f83` (provenance in the
//! fixture's README). It is committed unchanged; this test is what stops a
//! hand edit or a regeneration mistake from slipping through.
//!
//! It also runs the ported evaluator over **every** condition in the oracle,
//! so an upstream expression shape the port cannot read is found here rather
//! than in a menu that silently hides an item.

use std::collections::BTreeMap;

use player_core::actions::active_cell::ActiveCellEvent;
use player_core::actions::keys::{is_mouse_sequence, keyboard_sequences};
use player_core::actions::logic::{LogicContext, eval};
use player_core::actions::predicates::ActionPredicates;
use serde_json::{Value, json};

fn oracle() -> Value {
    let text = include_str!("fixtures/actions/upstream_actions.json");
    serde_json::from_str(text).expect("the committed oracle is valid JSON")
}

#[test]
fn the_oracle_has_the_generated_shape_and_counts() {
    let oracle = oracle();

    assert_eq!(
        oracle["upstream_commit"],
        "0d395209d6a59a98c64019ab0fbe92d147602f83"
    );
    assert_eq!(oracle["action_count"], 606);
    assert_eq!(oracle["eval_error_count"], 0);
    assert_eq!(oracle["eval_errors"].as_array().map(Vec::len), Some(0));

    let actions = oracle["actions"].as_object().expect("actions object");
    assert_eq!(actions.len(), 606);
    assert_eq!(actions.len(), oracle["action_count"].as_u64().unwrap() as usize);

    let submenus = oracle["menu_submenus"].as_object().expect("submenus");
    assert_eq!(submenus.len(), 63);

    let sections = oracle["menu_sections"].as_object().expect("sections");
    assert_eq!(
        sections.keys().cloned().collect::<Vec<_>>(),
        vec!["playlist", "program", "video_active", "video_all"]
    );
    assert!(
        sections["video_active"]
            .as_array()
            .is_some_and(|items| items.contains(&json!("Play / Pause")))
    );
}

#[test]
fn every_action_carries_a_title() {
    let oracle = oracle();
    let actions = oracle["actions"].as_object().expect("actions");

    for (name, entry) in actions {
        assert!(
            entry.get("title").is_some(),
            "upstream action {name:?} has no title"
        );
    }
}

#[test]
fn every_condition_in_the_oracle_evaluates_without_panicking() {
    let oracle = oracle();
    let actions = oracle["actions"].as_object().expect("actions");

    // All flags on, every parameter absent: the broadest false/true mix we
    // can build without inventing values. Every spec must still answer a
    // bool.
    let mut context = LogicContext::default();
    for flag in [
        "is_active_pausable",
        "is_active_stoppable",
        "is_active_seekable",
        "is_active_has_video",
        "is_active_has_audio",
        "is_active_has_subtitles",
        "is_single_mode",
        "is_more_than_one_video",
        "is_videos",
        "is_fullscreen",
    ] {
        context.flags.insert(flag.to_owned(), true);
    }
    context
        .params
        .insert("is_paused".into(), json!(false));
    context
        .params
        .insert("cell_view_mode".into(), json!("fill"));
    context
        .params
        .insert("grid_mode".into(), json!("auto_rows"));

    let mut checked = 0;
    let mut shown = 0;
    let mut enabled = 0;

    for (name, entry) in actions {
        let predicates = ActionPredicates::from_entry(entry);
        let _ = predicates.is_shown(&context);
        let _ = predicates.is_enabled(&context);
        let _ = predicates.is_checked(&context);

        if predicates.show_if.is_some() {
            shown += 1;
        }
        if predicates.enable_if.is_some() {
            enabled += 1;
        }
        if predicates.toggle.is_some() || predicates.check_if.is_some() {
            checked += 1;
        }

        // Also evaluate every stored spec directly, including specs that an
        // action's own type ignores.
        for field in ["show_if", "enable_if", "toggle", "check_if"] {
            if let Some(spec) = entry.get(field) {
                let _ = eval(spec, &context);
            }
        }

        assert!(!name.is_empty());
    }

    assert!(shown > 500, "the oracle's show_if specs: {shown}");
    assert!(enabled > 100, "the oracle's enable_if specs: {enabled}");
    assert!(checked > 200, "the oracle's check_if/toggle specs: {checked}");
}

#[test]
fn representative_conditions_answer_upstreams_meaning() {
    let oracle = oracle();
    let actions = oracle["actions"].as_object().expect("actions");

    let mut context = LogicContext::default();
    context.flags.insert("is_active_pausable".into(), true);
    context.flags.insert("is_active_has_video".into(), true);
    context.params.insert("is_paused".into(), json!(false));
    context
        .params
        .insert("cell_view_mode".into(), json!("fill"));

    // Play / Pause: shown and checked while playing (upstream's toggle is
    // `is_paused == false`), and its title pair's second entry is "Pause".
    let play_pause = ActionPredicates::from_entry(&actions["Play / Pause"]);
    assert!(play_pause.is_shown(&context));
    assert_eq!(play_pause.is_checked(&context), Some(true));
    assert_eq!(
        actions["Play / Pause"]["title"],
        json!(["Play", "Pause"]),
        "the unchecked title first, the checked one second"
    );

    // A view mode choice is checked only for its own value.
    let fill = ActionPredicates::from_entry(&actions["View Mode Fill"]);
    let fit = ActionPredicates::from_entry(&actions["View Mode Fit"]);
    assert_eq!(fill.is_checked(&context), Some(true));
    assert_eq!(fit.is_checked(&context), Some(false));

    // A NOT over an OR, as upstream writes it for grid-only items.
    let snap = ActionPredicates::from_entry(&actions["Snap Lines"]);
    assert!(snap.show_if.is_some());
    assert!(snap.is_shown(&context), "a NOT/OR spec must answer a bool");
}

#[test]
fn the_mouse_sequences_in_the_oracle_are_classified() {
    let oracle = oracle();
    let actions = oracle["actions"].as_object().expect("actions");

    // Play / Pause: "Ctrl+Space" is the keyboard chord, "Click" the mouse.
    let keys = actions["Play / Pause"]["keys"]
        .as_array()
        .expect("keys")
        .iter()
        .map(|value| value.as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    assert!(is_mouse_sequence("Click"));
    assert_eq!(keyboard_sequences(&keys), vec!["Ctrl+Space".to_owned()]);

    // Zoom In mixes the keyboard "+" with a Ctrl-wheel sequence.
    let keys = actions["Zoom In"]["keys"]
        .as_array()
        .expect("keys")
        .iter()
        .map(|value| value.as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(keyboard_sequences(&keys), vec!["+".to_owned()]);

    // Every sequence the oracle calls a key or a key list is either a
    // keyboard chord or one of upstream's mouse/media words.
    for entry in actions.values() {
        let mut sequences: Vec<String> = Vec::new();
        if let Some(key) = entry.get("key").and_then(Value::as_str) {
            sequences.push(key.to_owned());
        }
        if let Some(keys) = entry.get("keys").and_then(Value::as_array) {
            sequences.extend(keys.iter().filter_map(Value::as_str).map(str::to_owned));
        }

        for sequence in sequences {
            let known_mouse = is_mouse_sequence(&sequence);
            let media = player_core::actions::keys::is_media_key(&sequence);
            let plain = player_core::actions::keys::is_keyboard_sequence(&sequence);
            assert!(
                known_mouse || media || plain,
                "{sequence:?} is neither a mouse sequence, a media key nor a keyboard chord"
            );
        }
    }
}

#[test]
fn the_local_action_subset_is_named_in_upstream_where_it_exists() {
    let oracle = oracle();
    let actions = oracle["actions"].as_object().expect("actions");

    // The manifest's `upstreamKey` values (src/runtime/actions.ts) must all be
    // real upstream names. This list is duplicated in the TSX parity test,
    // which compares the manifest itself; here the fixture side is proved.
    let expected = [
        "Play / Pause",
        "Stop",
        "Play Previous File",
        "Play Next File",
        "Faster",
        "Slower",
        "Normal",
        "+5s",
        "+15s",
        "+30s",
        "-5s",
        "-15s",
        "-30s",
        "Set Loop Start",
        "Set Loop End",
        "Loop Reset",
        "When Finished Loop File",
        "Audio Volume - Increase",
        "Audio Volume - Decrease",
        "Audio Volume - Mute / Unmute",
        "Maximum Volume 100%",
        "Maximum Volume 150%",
        "Maximum Volume 200%",
        "View Mode Fill",
        "View Mode Fit",
        "View Mode Stretch",
        "Aspect Ratio Default",
        "Aspect Ratio 16:9",
        "Rotate 90",
        "Flip Horizontally",
        "No Transform",
        "Zoom In",
        "Zoom Out",
        "Zoom Reset",
        "Fullscreen",
        "Single Mode ON / OFF",
        "Show Grid Lines",
        "Show Overlay Border",
        "Add - Files",
        "Add - Folder",
        "Open Playlist",
        "Save Playlist",
        "Save Playlist As",
        "Close",
        "Close Playlist",
        "Settings",
        "About",
        "Quit",
        "Sync Play / Pause",
        "Sync Speed",
        "Sync Zoom and Position",
        "Seek Sync (Disabled)",
        "Seek Sync (Percent)",
        "Seek Sync (Timecode)",
        "Next frame",
        "Previous frame",
    ];

    for name in expected {
        assert!(actions.contains_key(name), "missing upstream action {name:?}");
    }
}

#[test]
fn an_active_cell_scenario_matches_the_issue_acceptance() {
    // A press makes a cell active; an empty-cell load makes the loaded cell
    // active; closing the active cell falls back; the last close is `None`.
    let state = player_core::actions::active_cell::reduce(
        &Default::default(),
        &ActiveCellEvent::SetCells {
            order: vec!["a".into(), "b".into(), "c".into()],
            videos: vec!["a".into(), "b".into(), "c".into()],
        },
    );
    let state = player_core::actions::active_cell::reduce(
        &state,
        &ActiveCellEvent::Press { id: "a".into() },
    );
    assert_eq!(state.active_id.as_deref(), Some("a"));

    let state = player_core::actions::active_cell::reduce(
        &state,
        &ActiveCellEvent::Closed { id: "a".into() },
    );
    assert_eq!(
        state.active_id.as_deref(),
        Some("b"),
        "closing the active cell falls back to the first non-empty one"
    );

    let state = player_core::actions::active_cell::reduce(
        &state,
        &ActiveCellEvent::Closed { id: "b".into() },
    );
    let state = player_core::actions::active_cell::reduce(
        &state,
        &ActiveCellEvent::Closed { id: "c".into() },
    );
    assert_eq!(state.active_id, None);
    assert_eq!(
        state.has_video.values().filter(|has| **has).count(),
        0,
        "the cells stay as empty slots"
    );
}

#[test]
fn a_flag_context_is_a_plain_map_with_no_implicit_values() {
    let context = LogicContext::from_json(&json!({ "flags": {"x": true} }));
    assert!(context.flag("x"));
    assert!(!context.flag("y"));
    assert!(BTreeMap::from([("x", true)]).contains_key("x"));
}
