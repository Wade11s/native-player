//! The `OverlayEngine` nshm as TSX sees it (P1.6, issue #12): the same JSON
//! strings `src/features/overlay/overlayBridge.ts` parses, driven through a
//! whole cell's life — pointer on, delay, timeout, the trace left behind, a
//! buffering wait — with no window, no mpv and no real clock anywhere.
//!
//! It proves the bridge's answers are complete and well formed (an `ok` on
//! every call, `null` where nothing is bound, an `error` instead of a panic),
//! not just that the pure reducers work: those have their own unit tests, and
//! the oracle cases are in `overlay_oracle.rs`.

use player_core::overlay::bridge::OverlayEngine;
use serde_json::{Value, json};

fn parse(answer: String) -> Value {
    serde_json::from_str(&answer).expect("every answer is JSON")
}

fn default_rules() -> String {
    let answer = parse(OverlayEngine::default_rules());
    answer["value"]["rules"].to_string()
}

fn default_state() -> String {
    OverlayEngine::default_state()
}

fn reduce(state: &Value, event: Value, now_ms: i64, rules: &str, has_trace: bool) -> Value {
    // The state is the answer's `value`: the envelope (`ok`/`value`) is the
    // bridge's, never part of what it works on.
    parse(OverlayEngine::reduce(
        state["value"].to_string(),
        event.to_string(),
        now_ms,
        rules.to_owned(),
        has_trace,
    ))
}

#[test]
fn a_cell_shows_its_overlay_after_the_delay_and_puts_it_away_after_the_timeout() {
    let rules = default_rules();
    let mut state = parse(default_state());

    state = reduce(&state, json!({ "type": "pointer_enter", "is_real_move": true }), 1_000, &rules, false);
    assert_eq!(state["ok"], true);
    assert_eq!(state["value"]["is_up"], false);
    assert_eq!(state["value"]["next_deadline_ms"], 1_300);

    state = reduce(&state, json!({ "type": "tick" }), 1_300, &rules, false);
    assert_eq!(state["value"]["is_up"], true);
    assert_eq!(state["value"]["next_deadline_ms"], 4_300);

    state = reduce(&state, json!({ "type": "tick" }), 4_300, &rules, false);
    assert_eq!(state["value"]["is_up"], false);
    assert_eq!(state["value"]["is_trace"], false, "nothing stays by default");
    assert!(state["value"]["next_deadline_ms"].is_null());
}

#[test]
fn a_mark_keeps_the_cell_visible_after_its_controls_go() {
    // A playlist that keeps paused marks, and a paused cell.
    let mut settings: Value = parse(OverlayEngine::default_rules())["value"]["settings"].clone();
    settings["overlay_marks"] = json!(true);
    settings["overlay_marks_shown"] = json!(["paused"]);
    settings["overlay_delayed"] = json!(false);

    let rules = parse(OverlayEngine::rules_from_settings(settings.to_string()));
    assert_eq!(rules["ok"], true);
    let rules_json = rules["value"].to_string();

    let trace = parse(OverlayEngine::overlay_trace(
        json!({ "mode": "video", "is_playing": false }).to_string(),
        json!({ "is_active": false, "length_ms": 60_000, "position_ms": 0 }).to_string(),
        rules_json.clone(),
    ));
    assert_eq!(trace["ok"], true);
    assert_eq!(trace["value"]["marks"][0]["kind"], "paused");
    assert_eq!(trace["value"]["has_trace"], true);

    let has_trace = trace["value"]["has_trace"].as_bool().expect("a boolean");
    let mut state = parse(default_state());
    state = reduce(&state, json!({ "type": "pointer_enter", "is_real_move": true }), 0, &rules_json, has_trace);
    assert_eq!(state["value"]["is_up"], true);

    state = reduce(&state, json!({ "type": "tick" }), 3_000, &rules_json, has_trace);
    assert_eq!(state["value"]["is_up"], false);
    assert_eq!(state["value"]["is_trace"], true);
}

#[test]
fn the_pointer_on_the_controls_keeps_it_up_until_a_click() {
    let rules = default_rules();
    let mut state = parse(default_state());
    state = reduce(&state, json!({ "type": "pointer_enter", "is_real_move": true }), 0, &rules, false);
    state = reduce(&state, json!({ "type": "tick" }), 300, &rules, false);

    state = reduce(&state, json!({ "type": "controls_enter" }), 400, &rules, false);
    state = reduce(&state, json!({ "type": "tick" }), 3_300, &rules, false);
    assert_eq!(state["value"]["is_up"], true, "kept while pointed at");

    state = reduce(&state, json!({ "type": "controls_press" }), 3_400, &rules, false);
    state = reduce(&state, json!({ "type": "tick" }), 6_400, &rules, false);
    assert_eq!(state["value"]["is_up"], false, "the click spent the rest");
}

#[test]
fn the_buffering_detector_waits_a_second_of_standing_still() {
    let context = json!({ "is_watched": true, "ms_per_frame": 40.0, "rate": 1.0, "now_ms": 0 });

    let state = parse(OverlayEngine::stall_reduce(
        "{}".to_owned(),
        json!({ "type": "time", "time_ms": 0 }).to_string(),
        context.to_string(),
    ));
    assert_eq!(state["ok"], true);
    assert_eq!(state["value"]["is_waiting"], false);
    assert_eq!(state["value"]["deadline_ms"], 1_000);

    let waiting = parse(OverlayEngine::stall_reduce(
        state["value"].to_string(),
        json!({ "type": "tick" }).to_string(),
        json!({ "is_watched": true, "ms_per_frame": 40.0, "rate": 1.0, "now_ms": 1_000 })
            .to_string(),
    ));
    assert_eq!(waiting["value"]["is_waiting"], true);
}

#[test]
fn the_buffering_detector_re_arms_at_the_end_of_a_loop() {
    // Held near the loop's end, the deadline starts again instead of the
    // spinner showing (`video_block_buffering.py:79-84`).
    let context = json!({
        "is_watched": true,
        "ms_per_frame": 40.0,
        "rate": 1.0,
        "now_ms": 0,
        "loop_end_ms": 60_000
    });
    let state = parse(OverlayEngine::stall_reduce(
        "{}".to_owned(),
        json!({ "type": "time", "time_ms": 59_500 }).to_string(),
        context.to_string(),
    ));
    assert_eq!(state["value"]["deadline_ms"], 1_000);

    let ticked = parse(OverlayEngine::stall_reduce(
        state["value"].to_string(),
        json!({ "type": "tick" }).to_string(),
        json!({
            "is_watched": true,
            "ms_per_frame": 40.0,
            "rate": 1.0,
            "now_ms": 1_000,
            "loop_end_ms": 60_000
        })
        .to_string(),
    ));
    assert_eq!(ticked["value"]["is_waiting"], false);
    assert_eq!(ticked["value"]["deadline_ms"], 2_000);
}

#[test]
fn the_line_shows_alone_only_over_a_video_through_the_bridge() {
    let mut settings: Value = parse(OverlayEngine::default_rules())["value"]["settings"].clone();
    settings["overlay_line"] = json!(true);
    settings["overlay_marks"] = json!(false);
    settings["show_overlay_border"] = json!(false);

    let rules = parse(OverlayEngine::rules_from_settings(settings.to_string()));
    let rules_json = rules["value"].to_string();

    let video = parse(OverlayEngine::overlay_trace(
        json!({ "mode": "video", "is_playing": true }).to_string(),
        json!({ "mode": "video", "is_active": false, "length_ms": 60_000, "position_ms": 0 })
            .to_string(),
        rules_json.clone(),
    ));
    assert_eq!(video["value"]["is_line"], true);
    assert_eq!(video["value"]["has_trace"], true);

    // A held cell with a stale length draws no line, and nothing keeps it.
    let held = parse(OverlayEngine::overlay_trace(
        json!({ "mode": "held", "is_playing": false }).to_string(),
        json!({ "mode": "held", "is_active": false, "length_ms": 60_000, "position_ms": 0 })
            .to_string(),
        rules_json,
    ));
    assert_eq!(held["value"]["is_line"], false);
    assert_eq!(held["value"]["has_trace"], false);
}

#[test]
fn a_wheel_turn_accumulates_into_whole_notches_and_names_its_sequence() {
    let first = parse(OverlayEngine::wheel_notches(
        "{}".to_owned(),
        json!({ "delta_x": 0.0, "delta_y": 20.0, "delta_mode": "points", "timestamp_ms": 0 })
            .to_string(),
    ));
    assert_eq!(first["ok"], true);
    assert_eq!(first["value"]["notches"], 0, "20 points is under a notch");
    assert_eq!(first["value"]["sequence"], "Wheel-Down");

    let second = parse(OverlayEngine::wheel_notches(
        first["value"]["state"].to_string(),
        json!({ "delta_x": 0.0, "delta_y": 30.0, "delta_mode": "points", "timestamp_ms": 16 })
            .to_string(),
    ));
    assert_eq!(second["value"]["notches"], 1, "the two together are one notch");

    // And that sequence is upstream's forward seek of 1 %.
    let action = parse(OverlayEngine::mouse_action("Wheel-Down".to_owned()));
    assert_eq!(action["ok"], true);
    assert_eq!(action["value"]["kind"], "seek_percent");
    assert_eq!(action["value"]["percent"], 1.0);
}

#[test]
fn the_guards_name_what_they_turn_off() {
    assert_eq!(
        OverlayEngine::is_mouse_event_enabled("{}".to_owned(), "click".to_owned()),
        true
    );
    assert_eq!(
        OverlayEngine::is_mouse_event_enabled(
            json!({ "disable_mouse_click_events": true }).to_string(),
            "click".to_owned()
        ),
        false
    );
    assert_eq!(
        OverlayEngine::is_mouse_event_enabled(
            json!({ "disable_mouse_click_events": true }).to_string(),
            "wheel".to_owned()
        ),
        true,
        "the click guard does not silence the wheel"
    );
}

#[test]
fn the_time_part_reads_like_upstream() {
    assert_eq!(OverlayEngine::progress_txt(0, 0), "0:00");
    assert_eq!(OverlayEngine::progress_txt(83_000, 240_000), "01:23 / 04:00");
    assert_eq!(
        OverlayEngine::progress_txt(3_600_000, 5_400_000),
        "01:00:00 / 01:30:00"
    );
    assert_eq!(OverlayEngine::time_txt(65, None), "01:05");
}

#[test]
fn the_tiers_answer_their_parts_at_every_size_the_issue_lists() {
    let sizes = [
        (600.0, 320.0, "full"),
        (520.0, 280.0, "compact"),
        (320.0, 180.0, "compact"),
        (250.0, 120.0, "strip"),
        (140.0, 80.0, "mini"),
    ];

    let mut current: Option<String> = None;
    for (width, height, expected) in sizes {
        let answer = parse(OverlayEngine::layout_for(
            width,
            height,
            current.clone(),
        ));

        assert_eq!(answer["ok"], true);
        assert_eq!(answer["value"]["tier"], expected, "{width}×{height}");
        assert!(!answer["value"]["parts"].as_array().expect("parts").is_empty());

        current = Some(answer["value"]["tier"].as_str().expect("a tier").to_owned());
    }
}

#[test]
fn nothing_the_engine_is_given_can_make_it_panic() {
    let calls = [
        OverlayEngine::rules_from_settings("{".to_owned()),
        OverlayEngine::rules_from_settings(
            json!({ "overlay_show": "sometimes" }).to_string(),
        ),
        OverlayEngine::reduce("nope".to_owned(), "nope".to_owned(), 0, "nope".to_owned(), false),
        OverlayEngine::overlay_trace("nope".to_owned(), "nope".to_owned(), "nope".to_owned()),
        OverlayEngine::wheel_notches("nope".to_owned(), "nope".to_owned()),
        OverlayEngine::stall_reduce("nope".to_owned(), "nope".to_owned(), "nope".to_owned()),
        OverlayEngine::layout_for(100.0, 100.0, Some("gigantic".to_owned())),
    ];

    for answer in calls {
        let value = parse(answer);
        assert_eq!(value["ok"], false, "{value}");
        assert!(
            value["error"].as_str().is_some_and(|error| !error.is_empty()),
            "{value}"
        );
    }

    // And the ones that cannot fail still say `ok`.
    assert_eq!(parse(OverlayEngine::describe())["ok"], true);
    assert_eq!(parse(OverlayEngine::setting_keys())["ok"], true);
    assert_eq!(parse(OverlayEngine::mouse_bindings())["ok"], true);
}
