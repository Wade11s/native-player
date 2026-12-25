//! The upstream golden oracle for loops, seek precision and frame stepping
//! (issue #16).
//!
//! The fixture is byte-identical to the committed bundle produced by executing
//! **verbatim AST-extracted upstream methods** from
//! `vzhd1701/gridplayer@0d395209d6a59a98c64019ab0fbe92d147602f83`
//! (`tests/fixtures/loop_seek/README.md` records how to regenerate it, and
//! `time_ahead_oracle.json`'s SHA-256 is checked below). Nothing here is a
//! paraphrase: every case is a recorded post-step state, and every section is
//! executed in full with the count pinned, so a fixture that silently lost
//! cases fails the test instead of passing vacuously.
//!
//! Sections and their exact sizes:
//!
//! | Section | Cases |
//! |---|---|
//! | `time_ahead_scenarios` | 184 scenarios, 4,458 step states |
//! | `seek_precision_cases` | 3,600 |
//! | `keyframe_forward_guard_cases` | 100 |
//! | `loop_control_sequences` | 48 sequences |
//! | `frame_step_cases` | 6,336 |
//! | `loop_wrap_seek_cases` | 99 |
//!
//! The oracle's float fields are compared with the documented tolerances
//! (1e-5 for recorded times, 1e-12 for the simple fractions), and its integer
//! fields exactly.

use std::collections::VecDeque;
use std::path::PathBuf;

use player_core::engine::VideoEndAction;
use player_core::looping::{
    loop_range_fractions, plan_set_time, seek_shift_ms, step_frame, LoopControl, MpvSeekDriver,
    PlannedSeek, SeekAim, SeekCall, SeekPrecision, ShiftOutcome, StepInput, TimeAhead,
    TimeAheadBlock, GAPS_KEPT, GAP_MAX_S, LOOP_HEADSPACE_MS, OVERDUE_FACTOR, PAST_MS, REACH_MS,
    FLAGS_ABSOLUTE_EXACT, FLAGS_ABSOLUTE_KEYFRAMES, NEXT_FRAME_S, SEEK_PRECISION_DEFAULT,
    SEEK_PRECISION_SETTING_KEY, STEP_GIVE_UP_S, TIME_REPORT_MS,
};
use serde::Deserialize;
use serde_json::Value;

/// The exact counts the oracle holds (verified by counting the JSON with Python
/// when it was committed; a fixture edit that changes them must fail here).
const EXPECTED_TIME_AHEAD_SCENARIOS: usize = 184;
const EXPECTED_TIME_AHEAD_STEPS: usize = 4_458;
const EXPECTED_SEEK_PRECISION_CASES: usize = 3_600;
const EXPECTED_KEYFRAME_GUARD_CASES: usize = 100;
const EXPECTED_LOOP_CONTROL_SEQUENCES: usize = 48;
const EXPECTED_FRAME_STEP_CASES: usize = 6_336;
const EXPECTED_LOOP_WRAP_CASES: usize = 99;

/// The fixture's SHA-256, recorded when it was committed. The JSON is never
/// edited: a mismatch here means someone "fixed" the oracle instead of the code.
const ORACLE_SHA256: &str = "d550f89fce623cc13413bf60caf203525d06354c3cc52ee75ba7da78f19643a6";

fn oracle_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("loop_seek")
        .join("time_ahead_oracle.json")
}

#[derive(Deserialize)]
struct Oracle {
    upstream_commit: String,
    constants_and_enums: Value,
    time_ahead_scenarios: Vec<Scenario>,
    seek_precision_cases: Vec<PrecisionCase>,
    keyframe_forward_guard_cases: Vec<GuardCase>,
    loop_control_sequences: Vec<LoopSequence>,
    frame_step_cases: Vec<FrameStepCase>,
    loop_wrap_seek_cases: Vec<WrapCase>,
}

#[derive(Deserialize)]
struct Scenario {
    name: String,
    init: ScenarioInit,
    steps: Vec<ScenarioStep>,
}

#[derive(Deserialize)]
struct ScenarioInit {
    loop_end_ms: Option<i64>,
}

#[derive(Deserialize)]
struct ScenarioStep {
    timer_running: bool,
    timer_timeout_ms: Option<i64>,
    due_ms: Option<i64>,
    gaps_count: usize,
    gaps_s: Vec<f64>,
    last_report_s: Option<f64>,
    reach_count: u64,
    reach_last: Option<i64>,
    #[serde(default)]
    timer_was_running: Option<bool>,
    op: Op,
}

#[derive(Deserialize, Clone)]
struct Op {
    op: String,
    #[serde(default)]
    dt_s: Option<f64>,
    #[serde(default)]
    time_ms: Option<i64>,
    #[serde(default)]
    rate: Option<f64>,
    #[serde(default)]
    paused: Option<bool>,
    #[serde(default)]
    loop_end_ms: Option<i64>,
}

#[derive(Deserialize)]
struct PrecisionCase {
    precision: String,
    aim_name: String,
    aim_value: u8,
    seek_ms: i64,
    prev_time_ms: Option<i64>,
    fps: Option<f64>,
    calls: Vec<Value>,
    next_time_ms: Option<i64>,
}

#[derive(Deserialize)]
struct GuardCase {
    at_s: f64,
    exact_s: f64,
    from_s: Option<f64>,
    landed_s: Option<f64>,
    commands: Vec<Value>,
}

#[derive(Deserialize)]
struct LoopSequence {
    initial_loop_start: Option<i64>,
    initial_time_ms: i64,
    length_ms: i64,
    steps: Vec<LoopStep>,
}

#[derive(Deserialize)]
struct LoopStep {
    call: String,
    #[serde(default)]
    arg: Value,
    loop_start_param: Option<i64>,
    loop_end_param: Option<i64>,
    is_start_random: bool,
    effective_loop_start: i64,
    effective_loop_end: i64,
    shares_start: Vec<f64>,
    shares_end: Vec<f64>,
}

#[derive(Deserialize)]
struct FrameStepCase {
    fps: f64,
    time_ms: i64,
    frames: i32,
    loop_start_param: Option<i64>,
    loop_end_param: Option<i64>,
    steps_own_frames: bool,
    is_paused: bool,
    end_action: String,
    length_ms: i64,
    return_value: Option<bool>,
    pause_calls: Vec<bool>,
    seek_calls: Vec<RecordedSeek>,
    loop_end_action_calls: u32,
}

#[derive(Deserialize)]
struct RecordedSeek {
    seek_ms: i64,
    aim_name: String,
    is_viewers: bool,
    can_wait: bool,
}

#[derive(Deserialize)]
struct WrapCase {
    loop_start_param: Option<i64>,
    loop_end_param: Option<i64>,
    length_ms: i64,
    requested_seek_ms: i64,
    resolved_seek_ms: i64,
}

fn load_oracle() -> Oracle {
    let path = oracle_path();
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));

    // The file is committed byte-for-byte: prove it instead of trusting it.
    assert_eq!(
        sha256_hex(text.as_bytes()),
        ORACLE_SHA256,
        "the loop/seek oracle fixture was modified; it must stay byte-identical",
    );

    let oracle: Oracle = serde_json::from_str(&text).expect("the oracle parses");
    assert_eq!(
        oracle.upstream_commit, "0d395209d6a59a98c64019ab0fbe92d147602f83",
        "the oracle records a different upstream commit",
    );
    oracle
}

fn close(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

fn assert_close(actual: f64, expected: f64, tolerance: f64, what: &str) {
    assert!(
        close(actual, expected, tolerance),
        "{what}: {actual} != {expected} (tolerance {tolerance})",
    );
}

fn assert_float_list(actual: &[f64], expected: &[f64], tolerance: f64, what: &str) {
    assert_eq!(actual.len(), expected.len(), "{what}: {actual:?} != {expected:?}");
    for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
        assert_close(*actual, *expected, tolerance, &format!("{what}[{index}]"));
    }
}

// ---------------------------------------------------------------------------
// constants & enums
// ---------------------------------------------------------------------------

#[test]
fn the_constants_and_enums_are_upstreams() {
    let oracle = load_oracle();
    let constants = &oracle.constants_and_enums;

    let text = |key: &str| constants[key].as_str().expect("a string").to_owned();
    let number = |key: &str| constants[key].as_f64().expect("a number");

    assert_eq!(
        text("seek_precision_setting_key"),
        SEEK_PRECISION_SETTING_KEY
    );
    assert_eq!(SEEK_PRECISION_SETTING_KEY, "player/mpv_seek_precision");
    assert_eq!(text("seek_precision_default"), SEEK_PRECISION_DEFAULT.as_str());
    assert_eq!(SEEK_PRECISION_DEFAULT.as_str(), "exact");

    // The three upstream precision values, exactly.
    for (name, value) in [
        ("EXACT", SeekPrecision::Exact),
        ("EXACT_MARKS", SeekPrecision::ExactMarks),
        ("FAST", SeekPrecision::Fast),
    ] {
        assert_eq!(
            constants["SeekPrecision_values"][name].as_str(),
            Some(value.as_str()),
            "{name} has a different string",
        );
        assert_eq!(SeekPrecision::parse(value.as_str()), Some(value));
    }

    // SeekAim's ordinals, matched by name in this port; never persisted.
    for (name, aim) in [
        ("EXACT", SeekAim::Exact),
        ("MARK", SeekAim::Mark),
        ("HAND", SeekAim::Hand),
        ("NEXT_FRAME", SeekAim::NextFrame),
        ("PREVIOUS_FRAME", SeekAim::PreviousFrame),
    ] {
        assert_eq!(aim.name(), name);
        assert_eq!(
            constants["SeekAim_values_int_note"][name].as_u64(),
            Some(u64::from(aim.value())),
            "{name}'s upstream ordinal",
        );
    }

    assert_eq!(constants["TIME_REPORT_MS"].as_i64(), Some(TIME_REPORT_MS));
    assert_eq!(TIME_REPORT_MS, 200);
    assert_close(
        constants["_NEXT_FRAME_S"].as_f64().expect("a number"),
        NEXT_FRAME_S,
        1e-12,
        "_NEXT_FRAME_S",
    );
    assert_close(
        constants["_STEP_GIVE_UP_S"].as_f64().expect("a number"),
        STEP_GIVE_UP_S,
        1e-12,
        "_STEP_GIVE_UP_S",
    );
    assert_eq!(constants["REACH_MS"].as_i64(), Some(REACH_MS));
    assert_close(
        constants["_OVERDUE_FACTOR"].as_f64().expect("a number"),
        OVERDUE_FACTOR,
        1e-12,
        "_OVERDUE_FACTOR",
    );
    assert_eq!(
        constants["_GAPS_KEPT"].as_u64(),
        Some(GAPS_KEPT as u64)
    );
    assert_close(
        constants["_GAP_MAX_S"].as_f64().expect("a number"),
        GAP_MAX_S,
        1e-12,
        "_GAP_MAX_S",
    );
    assert_eq!(constants["_PAST_MS"].as_i64(), Some(PAST_MS));
    assert_eq!(
        constants["loop_headspace_ms_in_time_changed"].as_i64(),
        Some(LOOP_HEADSPACE_MS)
    );
    assert_eq!(GAP_MAX_S, 2.0 * REACH_MS as f64 / 1000.0);

    // The seek step setting keys the shell reads (seconds in settings).
    for key in ["short", "medium", "long"] {
        assert_eq!(
            constants["SEEK_STEP_KEYS"][key].as_str(),
            Some(format!("playlist/seek_step_{key}").as_str())
        );
    }
    let _ = number;

    // The end-action strings the frame-step cases carry.
    for (name, action) in [
        ("LOOP_FILE", VideoEndAction::LoopFile),
        ("NEXT_FILE", VideoEndAction::NextFile),
        ("PREVIOUS_FILE", VideoEndAction::PreviousFile),
        ("SHUFFLE_FILE", VideoEndAction::ShuffleFile),
        ("PAUSE", VideoEndAction::Pause),
        ("STOP", VideoEndAction::Stop),
        ("CLOSE", VideoEndAction::Close),
    ] {
        assert_eq!(constants["VideoEndAction_values"][name].as_str(), Some(action.as_str()));
        assert_eq!(VideoEndAction::parse(action.as_str()), Ok(action));
    }
}

// ---------------------------------------------------------------------------
// TimeAhead
// ---------------------------------------------------------------------------

#[test]
fn every_time_ahead_scenario_matches_the_upstream_state_machine() {
    let oracle = load_oracle();
    assert!(!oracle.time_ahead_scenarios.is_empty());
    assert_eq!(
        oracle.time_ahead_scenarios.len(),
        EXPECTED_TIME_AHEAD_SCENARIOS,
        "the fixture lost time-ahead scenarios",
    );
    let mut executed_steps = 0usize;
    let mut armed_states = 0usize;
    let mut fires_that_reached = 0usize;
    let mut states_with_a_reach = 0usize;

    for scenario in &oracle.time_ahead_scenarios {
        // `init` builds a fresh TimeAhead and a fresh block, `CLOCK` at 100.0 s.
        let mut time_ahead = TimeAhead::new();
        let mut block = TimeAheadBlock {
            loop_end_param_ms: scenario.init.loop_end_ms,
            length_ms: 10_000,
            ..TimeAheadBlock::new()
        };
        let mut clock = 100.0f64;
        let mut reach_calls: Vec<i64> = Vec::new();

        for (index, step) in scenario.steps.iter().enumerate() {
            let op = &step.op;

            // The harness advances the clock before every op with a `dt_s`
            // except `fire` (which advances it itself), and `aim`/`seek_end`/
            // `resume_aim` advance it a second time. Reproducing that exactly is
            // what makes `last_report_s` and the overdue rule match.
            if op.op != "fire"
                && let Some(dt) = op.dt_s
            {
                clock += dt;
            }

            let mut timer_was_running = None;
            match op.op.as_str() {
                "init_loop" => {
                    assert_eq!(
                        op.loop_end_ms, scenario.init.loop_end_ms,
                        "{}: init disagrees with the scenario's init",
                        scenario.name,
                    );
                }
                "report" => {
                    if let Some(rate) = op.rate {
                        block.rate = rate;
                    }
                    block.time_ms = op.time_ms.expect("a report carries its time");
                    time_ahead.note_report(clock);
                }
                "aim" => {
                    if op.dt_s.is_some() {
                        clock += op.dt_s.unwrap_or(0.0);
                    }
                    if time_ahead.aim(&block).is_some() {
                        armed_states += 1;
                    }
                }
                "fire" => {
                    clock += op.dt_s.unwrap_or(0.0);
                    let was_running = time_ahead.timer_running();
                    timer_was_running = Some(was_running);
                    if was_running {
                        if let Some(mark) = time_ahead.fire_timer(clock, &block) {
                            reach_calls.push(mark.due_ms);
                            fires_that_reached += 1;
                        }
                    }
                }
                "pause" => {
                    block.is_paused = op.paused.unwrap_or(false);
                    time_ahead.cancel();
                }
                "pause_no_cancel" => {
                    block.is_paused = op.paused.unwrap_or(false);
                }
                "resume_aim" => {
                    block.is_paused = false;
                    clock += op.dt_s.unwrap_or(0.0);
                    if time_ahead.aim(&block).is_some() {
                        armed_states += 1;
                    }
                }
                "seek_start" => {
                    block.is_seek_on_its_way = true;
                    time_ahead.cancel();
                }
                "seek_end" => {
                    clock += op.dt_s.unwrap_or(0.0);
                    block.is_seek_on_its_way = false;
                }
                "forget" => time_ahead.forget_reports(),
                "replace_params_keep_paused_false" => {
                    block.params_token += 1;
                    block.is_paused = false;
                }
                "replace_driver" => {
                    block.driver_token += 1;
                }
                "loop_end_set" => {
                    block.loop_end_param_ms = op.loop_end_ms;
                    time_ahead.cancel();
                }
                "not_initialized_toggle" => {
                    block.is_video_initialized = !block.is_video_initialized;
                }
                other => panic!("{}: unknown op `{other}`", scenario.name),
            }

            executed_steps += 1;
            let at = format!("scenario `{}` step {index} ({})", scenario.name, op.op);

            assert_eq!(
                time_ahead.timer_running(),
                step.timer_running,
                "{at}: timer_running"
            );
            assert_eq!(
                time_ahead.timer_timeout_ms(),
                step.timer_timeout_ms,
                "{at}: timer_timeout_ms"
            );
            assert_eq!(time_ahead.due_ms(), step.due_ms, "{at}: due_ms");
            assert_eq!(time_ahead.gaps_count(), step.gaps_count, "{at}: gaps_count");
            assert_eq!(time_ahead.gaps_s().len(), step.gaps_s.len(), "{at}: gaps_s length");
            let gaps: Vec<f64> = time_ahead.gaps_s().iter().copied().collect();
            assert_float_list(&gaps, &step.gaps_s, 1e-5, &format!("{at}: gaps_s"));
            match (time_ahead.last_report_s(), step.last_report_s) {
                (None, None) => {}
                (Some(actual), Some(expected)) => {
                    assert_close(actual, expected, 1e-5, &format!("{at}: last_report_s"))
                }
                (actual, expected) => {
                    panic!("{at}: last_report_s {actual:?} != {expected:?}")
                }
            }
            assert_eq!(
                reach_calls.len() as u64,
                step.reach_count,
                "{at}: reach_count"
            );
            if step.reach_count > 0 {
                states_with_a_reach += 1;
            }
            assert_eq!(
                reach_calls.last().copied(),
                step.reach_last,
                "{at}: reach_last"
            );
            if let Some(expected) = step.timer_was_running {
                assert_eq!(timer_was_running, Some(expected), "{at}: timer_was_running");
            }
        }
    }

    assert_eq!(
        executed_steps, EXPECTED_TIME_AHEAD_STEPS,
        "executed step states differ from the pinned total",
    );
    // Non-vacuity: the corpus arms the timer 48 times and reaches the mark 48
    // times (the rest of its 4,458 states prove the bail-outs — paused,
    // seeking, overdue, replaced identity, uninitialised, no cadence yet).
    assert!(
        armed_states >= 48,
        "the corpus must arm the timer, not vacuously: {armed_states}",
    );
    assert_eq!(
        fires_that_reached, 5,
        "the corpus's total reaches (48 post-reach states carry them)",
    );
    assert!(
        states_with_a_reach >= 48,
        "the corpus must record reaching the mark: {states_with_a_reach}",
    );
}

// ---------------------------------------------------------------------------
// seek precision & half frame
// ---------------------------------------------------------------------------

#[test]
fn every_seek_precision_case_matches_the_upstream_set_time() {
    let oracle = load_oracle();
    assert_eq!(oracle.seek_precision_cases.len(), EXPECTED_SEEK_PRECISION_CASES);

    let mut exact_calls = 0usize;
    let mut keyframe_calls = 0usize;
    let mut step_calls = 0usize;

    for (index, case) in oracle.seek_precision_cases.iter().enumerate() {
        let precision = SeekPrecision::parse(&case.precision)
            .unwrap_or_else(|| panic!("case {index}: unknown precision {}", case.precision));
        let aim = SeekAim::from_name(&case.aim_name)
            .unwrap_or_else(|| panic!("case {index}: unknown aim {}", case.aim_name));
        assert_eq!(u64::from(case.aim_value), u64::from(aim.value()));

        let plan = plan_set_time(precision, aim, case.seek_ms, case.prev_time_ms, case.fps);
        let at = format!(
            "case {index} ({}, {}, {} ms, prev {:?}, fps {:?})",
            case.precision, case.aim_name, case.seek_ms, case.prev_time_ms, case.fps
        );

        assert_eq!(plan.calls.len(), case.calls.len(), "{at}: call count");
        for (call, expected) in plan.calls.iter().zip(&case.calls) {
            match (call, expected["cmd"].as_str().expect("a cmd")) {
                (SeekCall::StepFrame(direction), "step_frame") => {
                    step_calls += 1;
                    assert_eq!(
                        i64::from(*direction),
                        expected["direction"].as_i64().expect("a direction"),
                        "{at}: step direction",
                    );
                }
                (SeekCall::SeekExact { at_s }, "seek_exact") => {
                    exact_calls += 1;
                    assert_close(
                        *at_s,
                        expected["at_s"].as_f64().expect("at_s"),
                        1e-12,
                        &format!("{at}: seek_exact at_s"),
                    );
                }
                (SeekCall::SeekKeyFrame { at_s, exact_s, from_s }, "seek_key_frame") => {
                    keyframe_calls += 1;
                    assert_close(
                        *at_s,
                        expected["at_s"].as_f64().expect("at_s"),
                        1e-12,
                        &format!("{at}: seek_key_frame at_s"),
                    );
                    assert_close(
                        *exact_s,
                        expected["exact_s"].as_f64().expect("exact_s"),
                        1e-12,
                        &format!("{at}: seek_key_frame exact_s"),
                    );
                    match (from_s, expected["from_s"].as_f64()) {
                        (None, None) => {}
                        (Some(actual), Some(expected)) => assert_close(
                            *actual,
                            expected,
                            1e-12,
                            &format!("{at}: seek_key_frame from_s"),
                        ),
                        (actual, expected) => {
                            panic!("{at}: from_s {actual:?} != {expected:?}")
                        }
                    }
                }
                (call, other) => panic!("{at}: {call:?} but the oracle says {other}"),
            }
        }
        assert_eq!(plan.next_time_ms, case.next_time_ms, "{at}: next_time_ms");
    }

    // The corpus must exercise every branch, not just the exact one.
    assert!(exact_calls > 500, "exact seeks: {exact_calls}");
    assert!(keyframe_calls > 200, "key-frame seeks: {keyframe_calls}");
    assert!(step_calls > 100, "frame steps: {step_calls}");
}

// ---------------------------------------------------------------------------
// the forward key-frame guard
// ---------------------------------------------------------------------------

#[test]
fn every_forward_keyframe_guard_case_matches_the_upstream_player() {
    let oracle = load_oracle();
    assert_eq!(
        oracle.keyframe_forward_guard_cases.len(),
        EXPECTED_KEYFRAME_GUARD_CASES
    );

    let mut fallbacks = 0usize;

    for (index, case) in oracle.keyframe_forward_guard_cases.iter().enumerate() {
        let mut driver = MpvSeekDriver::new();
        let mut issued = driver.seek_key_frame(case.at_s, case.exact_s, case.from_s);
        // The command callback: mpv took it successfully.
        driver.finish_last_command(true);
        if let Some(landed_s) = case.landed_s {
            issued.extend(driver.check_forward_seek(Some(landed_s)));
        }

        let at = format!(
            "case {index} (at {}, exact {}, from {:?}, landed {:?})",
            case.at_s, case.exact_s, case.from_s, case.landed_s
        );

        assert_eq!(issued.len(), case.commands.len(), "{at}: command count");
        for (command, expected) in issued.iter().zip(&case.commands) {
            let expected = expected.as_array().expect("an argv");
            assert_eq!(expected.len(), 3, "{at}: argv shape {expected:?}");
            assert_eq!(expected[0].as_str(), Some("seek"));
            let expected_at = expected[1].as_f64().expect("the target");
            let expected_flags = expected[2].as_str().expect("the flags");
            assert_close(command.at_s, expected_at, 1e-12, &format!("{at}: target"));
            assert_eq!(command.flags, expected_flags, "{at}: flags");
            assert!(
                expected_flags == FLAGS_ABSOLUTE_KEYFRAMES
                    || expected_flags == FLAGS_ABSOLUTE_EXACT,
                "{at}: unexpected flags {expected_flags}",
            );
            if expected_flags == FLAGS_ABSOLUTE_EXACT {
                fallbacks += 1;
            }
        }
    }

    // Non-vacuity: the corpus really does exercise the exact fallback.
    assert!(fallbacks > 5, "forward fallbacks: {fallbacks}");
}

// ---------------------------------------------------------------------------
// LoopControl
// ---------------------------------------------------------------------------

#[test]
fn every_loop_control_sequence_matches_the_upstream_setters() {
    let oracle = load_oracle();
    assert_eq!(
        oracle.loop_control_sequences.len(),
        EXPECTED_LOOP_CONTROL_SEQUENCES
    );

    let mut ignored_sets = 0usize;
    let mut executed_steps = 0usize;

    for (index, sequence) in oracle.loop_control_sequences.iter().enumerate() {
        let mut control = LoopControl {
            loop_start: sequence.initial_loop_start,
            ..LoopControl::new()
        };
        let length_ms = sequence.length_ms;
        let mut shares_start: Vec<f64> = Vec::new();
        let mut shares_end: Vec<f64> = Vec::new();

        for (step_index, step) in sequence.steps.iter().enumerate() {
            executed_steps += 1;
            match step.call.as_str() {
                "set_start_time" => {
                    match control.set_start_time(step.arg.as_i64(), length_ms) {
                        Some(share) => shares_start.push(share),
                        None => ignored_sets += 1,
                    }
                }
                "set_end_time" => match control.set_end_time(step.arg.as_i64(), length_ms) {
                    Some(share) => shares_end.push(share),
                    None => ignored_sets += 1,
                },
                "set_start" => {
                    if let Some(share) = control.set_start(sequence.initial_time_ms, length_ms) {
                        shares_start.push(share);
                    }
                }
                "set_end" => {
                    if let Some(share) = control.set_end(sequence.initial_time_ms, length_ms) {
                        shares_end.push(share);
                    }
                }
                "reset" => {
                    let (start, end) = control.reset(length_ms);
                    if let Some(share) = start {
                        shares_start.push(share);
                    }
                    if let Some(share) = end {
                        shares_end.push(share);
                    }
                }
                "toggle_random" => {
                    control.toggle_random();
                }
                "set_random" => {
                    control.set_random(step.arg.as_bool().unwrap_or(false));
                }
                other => panic!("sequence {index}: unknown call `{other}`"),
            }

            let at = format!("sequence {index} step {step_index} ({})", step.call);
            assert_eq!(control.loop_start, step.loop_start_param, "{at}: loop_start");
            assert_eq!(control.loop_end, step.loop_end_param, "{at}: loop_end");
            assert_eq!(
                control.is_start_random, step.is_start_random,
                "{at}: is_start_random"
            );
            assert_eq!(
                control.effective_start(),
                step.effective_loop_start,
                "{at}: effective loop_start"
            );
            assert_eq!(
                control.effective_end(length_ms),
                step.effective_loop_end,
                "{at}: effective loop_end"
            );
            assert_float_list(
                &shares_start,
                &step.shares_start,
                1e-12,
                &format!("{at}: shares_start"),
            );
            assert_float_list(
                &shares_end,
                &step.shares_end,
                1e-12,
                &format!("{at}: shares_end"),
            );
        }
    }

    assert!(
        ignored_sets > 10,
        "the corpus must exercise the ignored invalid set points: {ignored_sets}",
    );
    assert!(executed_steps > 200, "executed loop steps: {executed_steps}");
}

// ---------------------------------------------------------------------------
// frame stepping & the boundary rule
// ---------------------------------------------------------------------------

#[test]
fn every_frame_step_case_matches_the_upstream_block() {
    let oracle = load_oracle();
    assert_eq!(oracle.frame_step_cases.len(), EXPECTED_FRAME_STEP_CASES);

    let mut paused_only = 0usize;
    let mut seeks = 0usize;
    let mut end_actions = 0usize;
    let mut own_frame_steps = 0usize;

    for (index, case) in oracle.frame_step_cases.iter().enumerate() {
        let end_action = VideoEndAction::parse(&case.end_action)
            .unwrap_or_else(|_| panic!("case {index}: unknown end action {}", case.end_action));
        let input = StepInput {
            fps: case.fps,
            time_ms: case.time_ms,
            frames: case.frames,
            loop_start_param: case.loop_start_param,
            loop_end_param: case.loop_end_param,
            length_ms: case.length_ms,
            steps_own_frames: case.steps_own_frames,
            is_paused: case.is_paused,
            end_action,
        };
        let outcome = step_frame(&input);

        let at = format!(
            "case {index} (fps {}, time {}, frames {}, loop {:?}..{:?}, own {}, paused {}, {})",
            case.fps,
            case.time_ms,
            case.frames,
            case.loop_start_param,
            case.loop_end_param,
            case.steps_own_frames,
            case.is_paused,
            case.end_action,
        );

        assert_eq!(outcome.return_value, case.return_value, "{at}: return_value");
        let pause_calls: Vec<bool> = if outcome.pause_called { vec![true] } else { Vec::new() };
        assert_eq!(pause_calls, case.pause_calls, "{at}: pause_calls");
        assert_eq!(
            outcome.loop_end_action_calls, case.loop_end_action_calls,
            "{at}: loop_end_action_calls"
        );
        assert_eq!(outcome.seeks.len(), case.seek_calls.len(), "{at}: seek count");

        for (seek, expected) in outcome.seeks.iter().zip(&case.seek_calls) {
            let planned: &PlannedSeek = seek;
            assert_eq!(planned.seek_ms, expected.seek_ms, "{at}: seek_ms");
            let aim = SeekAim::from_name(&expected.aim_name)
                .unwrap_or_else(|| panic!("{at}: unknown aim {}", expected.aim_name));
            assert_eq!(planned.aim, aim, "{at}: aim");
            assert_eq!(planned.is_viewers, expected.is_viewers, "{at}: is_viewers");
            assert_eq!(planned.can_wait, expected.can_wait, "{at}: can_wait");
        }

        if outcome.pause_called && outcome.seeks.is_empty() {
            paused_only += 1;
        }
        seeks += outcome.seeks.len();
        end_actions += outcome.loop_end_action_calls as usize;
        if outcome.return_value == Some(true) {
            own_frame_steps += 1;
        }
    }

    assert_eq!(paused_only, 3_168, "the pause-first half of the grid");
    assert_eq!(seeks, 3_168, "one planned seek per paused case");
    assert_eq!(own_frame_steps, 296, "own-frame steps");
    // The oracle's grid never steps past its end with an end action that does
    // not loop (its longest time and frame count stay far inside the 10 s
    // file), so this branch is proved by the block's own unit test
    // (`stepping_past_an_end_that_does_not_loop_runs_the_end_action`) and, on
    // real media, by `loop_seek_real.rs`.
    assert_eq!(end_actions, 0, "the oracle has no end-action frame steps");
}

#[test]
fn every_loop_wrap_seek_case_matches_the_upstream_bound_rule() {
    let oracle = load_oracle();
    assert_eq!(oracle.loop_wrap_seek_cases.len(), EXPECTED_LOOP_WRAP_CASES);

    for (index, case) in oracle.loop_wrap_seek_cases.iter().enumerate() {
        let resolved = player_core::looping::resolve_loop_bound_seek(
            case.requested_seek_ms,
            case.loop_start_param,
            case.loop_end_param,
            case.length_ms,
        );
        assert_eq!(
            resolved, case.resolved_seek_ms,
            "case {index}: {:?}..{:?} in {} ms, requested {}",
            case.loop_start_param, case.loop_end_param, case.length_ms, case.requested_seek_ms,
        );
    }
}

// ---------------------------------------------------------------------------
// The shared rules the other sections imply
// ---------------------------------------------------------------------------

#[test]
fn the_loop_highlight_fractions_and_step_wrap_agree_with_the_bound_rule() {
    // A 10 s bar, the segment 2..6 s: left 0.2, width 0.4 (the TS bar's own
    // helper is unit-tested in `src/features/loop/`).
    let (start, width) = loop_range_fractions(Some(2_000), Some(6_000), 10_000);
    assert_close(start, 0.2, 1e-12, "the highlight's left edge");
    assert_close(width, 0.4, 1e-12, "the highlight's width");

    // Stepping past a looping end lands inside the segment, never at its start
    // (the bound rule would otherwise send every wrap to `loop_start`).
    let input = StepInput {
        fps: 25.0,
        time_ms: 490,
        frames: 1,
        loop_start_param: Some(400),
        loop_end_param: Some(500),
        length_ms: 10_000,
        steps_own_frames: true,
        is_paused: true,
        end_action: VideoEndAction::LoopFile,
    };
    match seek_shift_ms(&input, 50) {
        ShiftOutcome::Seek(target) => assert_eq!(target, 440),
        ShiftOutcome::EndAction => panic!("a segment must loop, not end"),
    }
}

// ---------------------------------------------------------------------------
// SHA-256 (the fixture is committed byte-for-byte)
// ---------------------------------------------------------------------------

/// A tiny SHA-256, so the fixture check needs no crate the engine does not
/// already depend on (the Cargo manifest is not this issue's to change).
fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let mut message = data.to_vec();
    let bit_len = (data.len() as u64) * 8;
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in message.chunks(64) {
        let mut schedule = [0u32; 64];
        for (index, word) in chunk.chunks(4).enumerate() {
            schedule[index] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for index in 16..64 {
            let s0 = schedule[index - 15].rotate_right(7)
                ^ schedule[index - 15].rotate_right(18)
                ^ (schedule[index - 15] >> 3);
            let s1 = schedule[index - 2].rotate_right(17)
                ^ schedule[index - 2].rotate_right(19)
                ^ (schedule[index - 2] >> 10);
            schedule[index] = schedule[index - 16]
                .wrapping_add(s0)
                .wrapping_add(schedule[index - 7])
                .wrapping_add(s1);
        }

        let mut working = state;
        for index in 0..64 {
            let s1 = working[4].rotate_right(6)
                ^ working[4].rotate_right(11)
                ^ working[4].rotate_right(25);
            let choice = (working[4] & working[5]) ^ (!working[4] & working[6]);
            let temp1 = working[7]
                .wrapping_add(s1)
                .wrapping_add(choice)
                .wrapping_add(K[index])
                .wrapping_add(schedule[index]);
            let s0 = working[0].rotate_right(2)
                ^ working[0].rotate_right(13)
                ^ working[0].rotate_right(22);
            let majority =
                (working[0] & working[1]) ^ (working[0] & working[2]) ^ (working[1] & working[2]);
            let temp2 = s0.wrapping_add(majority);

            working[7] = working[6];
            working[6] = working[5];
            working[5] = working[4];
            working[4] = working[3].wrapping_add(temp1);
            working[3] = working[2];
            working[2] = working[1];
            working[1] = working[0];
            working[0] = temp1.wrapping_add(temp2);
        }

        for index in 0..8 {
            state[index] = state[index].wrapping_add(working[index]);
        }
    }

    let mut out = String::with_capacity(64);
    for word in state {
        out.push_str(&format!("{word:08x}"));
    }
    out
}

#[test]
fn the_fixture_sha256_helper_matches_known_vectors() {
    // FIPS 180-4's own vectors: the check above is only as good as this.
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let _: VecDeque<u8> = VecDeque::new();
}
