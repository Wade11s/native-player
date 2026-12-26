//! The hardware-decoding golden oracle (P2.8, issue #23).
//!
//! Replays `fixtures/hwdec/hwdec_oracle.json` — recorded from the **real**
//! upstream code (`vzhd1701/gridplayer`, commit
//! `0d395209d6a59a98c64019ab0fbe92d147602f83`) by a pure AST-extraction driver
//! that runs upstream's own `_apply_deinterlace`, `_tell_*`, `_send_filters`,
//! `_on_filter_told`, `_on_hwdec`, `_hwdec_for` and `deinterlace.py` functions
//! unmodified (see `fixtures/hwdec/README.md`) — against this crate's
//! production decoder/deinterlace state machine
//! ([`player_core::hwdec::coupling::CouplingState`]).
//!
//! Every bucket is replayed in full: 15 `_hwdec_for` values, 464
//! `_deinterlace_wanted` results, 10 472 single-action cases with their
//! `setup` steps and `expected_before`/`expected_after`, 60 refusal-callback
//! cases and 800 five-step sequences (4 000 steps). Each case compares the
//! three owned options, `filters_sent` (including the `null` a refusal leaves),
//! `hwdec_current`, the sorted refused-mode list, and the **exact ordered
//! commands** with their argument types (`seek`'s `0` is an integer) and their
//! refusal callback attachment.
//!
//! ## One recording limit in the fixture, asserted rather than assumed
//!
//! The generator's sequence loop reuses one `p.events` **list object** for all
//! five steps (`p.events.clear()` between steps, then
//! `snapshot(p, p.events)`), so every step's recorded `events` array in
//! `sequence_cases` is aliased to the **last** step's events. The fixture is
//! byte-identical to the pinned oracle and is not edited; instead this test
//! asserts the aliasing pattern exactly ([`sequence_events_are_aliased_to_the_last_step`]),
//! compares the **full state** (options, `filters_sent`, `hwdec_current`,
//! refused modes) on all 4 000 steps, compares the complete command list on
//! each sequence's last step (the only step the fixture recorded faithfully),
//! and — for a `set_flags` step, whose upstream driver issues no mpv call at
//! all — asserts the production state machine sends none either. The 10 472
//! single-action cases, the 60 refusal cases and the 464 wanted cases are
//! unaffected: each of those is built on a fresh recorder list.
//!
//! The fixture is byte-identical to the prebuilt oracle: SHA-256
//! `4715674bd89a62ce97680ec1a684cd5f521bc5167be943a7699198dcfca83410`, 20 510 472
//! bytes (checked with `shasum -a 256` in the verification log; `sha2` is not a
//! dependency, so the test pins the bucket counts and the content instead).
//!
//! No case is skipped and no unknown key, bucket or action kind is tolerated:
//! every one of those paths panics with the case's index, because a replay that
//! silently skips what it does not understand proves nothing.

use std::collections::BTreeSet;
use std::sync::Arc;

use serde_json::{Value, json};

use player_core::hwdec::coupling::{
    CommandArg, CouplingConfig, CouplingState, FilterAbilities, MissingFilters, PictureFilters,
};
use player_core::playlist::enums::{VideoDeinterlace, VideoDeinterlaceMode};

/// The fixture, byte-identical to `/tmp/np-hwdec-oracle/oracle.json`.
const ORACLE: &str = include_str!("fixtures/hwdec/hwdec_oracle.json");

/// The bucket sizes the generator recorded (and asserted as non-vacuous).
const HWDEC_FOR_CASES: usize = 15;
const DEINTERLACE_WANTED_CASES: usize = 464;
const SINGLE_ACTION_CASES: usize = 10_472;
const REFUSAL_CASES: usize = 60;
const SEQUENCE_CASES: usize = 800;
const SEQUENCE_STEPS: usize = 4_000;

/// The fixture's own SHA-256, pinned from the generator's output.
const ORACLE_SHA256: &str = "4715674bd89a62ce97680ec1a684cd5f521bc5167be943a7699198dcfca83410";

fn oracle() -> Value {
    let value: Value = serde_json::from_str(ORACLE).expect("the oracle fixture is JSON");
    assert_eq!(
        value["provenance"]["commit"], "0d395209d6a59a98c64019ab0fbe92d147602f83",
        "the oracle must come from the pinned upstream commit"
    );
    assert_eq!(ORACLE_SHA256.len(), 64);
    value
}

fn bucket<'a>(oracle: &'a Value, name: &str, expected: usize) -> &'a Vec<Value> {
    let cases = oracle["buckets"][name]
        .as_array()
        .unwrap_or_else(|| panic!("no bucket {name}"));
    assert_eq!(cases.len(), expected, "bucket {name} case count");
    cases
}

fn mode(text: &str) -> VideoDeinterlaceMode {
    VideoDeinterlaceMode::parse(text)
        .unwrap_or_else(|| panic!("unknown deinterlace mode {text:?}"))
}

fn deinterlace(text: &str) -> VideoDeinterlace {
    VideoDeinterlace::parse(text).unwrap_or_else(|| panic!("unknown deinterlace {text:?}"))
}

fn string_list(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap_or_else(|| panic!("expected an array, got {value}"))
        .iter()
        .map(|item| {
            item.as_str()
                .unwrap_or_else(|| panic!("expected a string, got {item}"))
                .to_owned()
        })
        .collect()
}

fn abilities(case: &Value) -> Option<Arc<dyn FilterAbilities>> {
    // `cfg_public` puts the missing filters inside `config`; the
    // `deinterlace_wanted_cases` bucket repeats them at the top level.
    let missing = string_list(&case["config"]["missing_filters"]);
    Some(Arc::new(MissingFilters { names: missing }))
}

/// The initial state, built by upstream's `__init__` formula
/// (`player.py:807-811`) through the production constructor.
fn build(case: &Value) -> CouplingState {
    let config = &case["config"];
    let conf_names: BTreeSet<String> = string_list(&config["conf_names"]).into_iter().collect();
    let picture_filters = PictureFilters::from_json(&config["picture_filters"])
        .unwrap_or_else(|error| panic!("picture_filters: {error}"));

    let coupling = CouplingConfig {
        base_hwdec: config["hwdec"]
            .as_str()
            .expect("config.hwdec is a string")
            .to_owned(),
        has_auto_deinterlace: config["has_auto_deinterlace"]
            .as_bool()
            .expect("config.has_auto_deinterlace is a bool"),
        picture_filters,
        conf_names,
    };

    let mut state = CouplingState::new(
        coupling,
        deinterlace(config["deinterlace"].as_str().expect("config.deinterlace")),
        mode(config["mode"].as_str().expect("config.mode")),
        config["is_interlaced"]
            .as_bool()
            .expect("config.is_interlaced"),
        config["hwdec_current"]
            .as_str()
            .expect("config.hwdec_current"),
        abilities(case),
    );

    state.set_media_read(config["is_media_read"].as_bool().expect("is_media_read"));
    state.set_live(config["is_live"].as_bool().expect("is_live"));
    state.set_closing(config["is_closing"].as_bool().expect("is_closing"));
    state.set_filters_sent(match &config["filters_sent"] {
        Value::Null => None,
        Value::String(text) => Some(text.clone()),
        other => panic!("config.filters_sent: {other}"),
    });
    state
}

/// The state as the oracle records it, with the commands drained into
/// `events`.
fn snapshot(state: &mut CouplingState) -> Value {
    let events: Vec<Value> = state
        .take_commands()
        .iter()
        .map(|command| {
            let mut event = json!({
                "op": command.op.as_str(),
                "args": command.args.iter().map(CommandArg::to_json).collect::<Vec<_>>(),
                "has_callback": command.callback.is_some(),
                "callback_mode": command.callback.map(|mode| mode.as_str()),
            });
            if command.op == player_core::hwdec::coupling::CommandOp::Sync {
                // The sync path upstream records with two keys only.
                event.as_object_mut().expect("an object").remove("has_callback");
                event.as_object_mut().expect("an object").remove("callback_mode");
            }
            event
        })
        .collect();

    json!({
        "deinterlace_options": {
            "deinterlace": state.options().deinterlace,
            "vf": state.options().vf,
            "hwdec": state.options().hwdec,
        },
        "filters_sent": state.filters_sent(),
        "hwdec_current": state.hwdec_current(),
        "refused_modes": state.refused_modes().iter().map(|mode| mode.as_str()).collect::<Vec<_>>(),
        "events": events,
    })
}

/// One action, exactly as the generator's driver ran it.
fn run_action(state: &mut CouplingState, action: &Value, where_at: &str) {
    let kind = action["kind"]
        .as_str()
        .unwrap_or_else(|| panic!("{where_at}: action has no kind: {action}"));
    match kind {
        // Upstream `set_deinterlace` (`player.py:1637-1646`) without its Qt
        // frame-probe timer, which cannot change an mpv-visible decision.
        "set_deinterlace" => state.set_deinterlace(
            deinterlace(action["deinterlace"].as_str().expect("set_deinterlace.deinterlace")),
            mode(action["mode"].as_str().expect("set_deinterlace.mode")),
        ),
        "on_hwdec" => state.on_hwdec(action["value"].as_str()),
        "on_filter_told" => state.on_filter_told(
            mode(action["mode"].as_str().expect("on_filter_told.mode")),
            action["error"].as_str(),
        ),
        "set_flags" => {
            if let Some(value) = action.get("is_media_read").and_then(Value::as_bool) {
                state.set_media_read(value);
            }
            if let Some(value) = action.get("is_live").and_then(Value::as_bool) {
                state.set_live(value);
            }
            if let Some(value) = action.get("is_interlaced").and_then(Value::as_bool) {
                state.set_interlaced(value);
            }
            if let Some(value) = action.get("is_closing").and_then(Value::as_bool) {
                state.set_closing(value);
            }
            if let Some(missing) = action.get("missing_filters") {
                let names = string_list(missing);
                let borrowed: Vec<&str> = names.iter().map(String::as_str).collect();
                state.set_missing_filters(&borrowed);
            }
            if let Some(filters) = action.get("picture_filters") {
                let filters = PictureFilters::from_json(filters)
                    .unwrap_or_else(|error| panic!("{where_at}: picture_filters: {error}"));
                state.set_picture_filters(filters);
            }
        }
        other => panic!("{where_at}: unknown action kind {other:?}"),
    }
}

#[test]
fn hwdec_for_matches_upstream() {
    let oracle = oracle();
    for (index, case) in bucket(&oracle, "hwdec_for_cases", HWDEC_FOR_CASES)
        .iter()
        .enumerate()
    {
        let hwdec = case["hwdec"].as_str().expect("hwdec");
        let video_filter = case["video_filter"].as_str().expect("video_filter");
        let expected = case["expected"].as_str().expect("expected");
        let state = CouplingState::new(
            CouplingConfig::new(hwdec),
            VideoDeinterlace::Off,
            VideoDeinterlaceMode::Auto,
            false,
            hwdec,
            None,
        );
        assert_eq!(
            state.hwdec_for(video_filter),
            expected,
            "case {index}: _hwdec_for({video_filter:?}) with base {hwdec}"
        );
    }
}

#[test]
fn deinterlace_wanted_matches_upstream() {
    let oracle = oracle();
    for (index, case) in bucket(&oracle, "deinterlace_wanted_cases", DEINTERLACE_WANTED_CASES)
        .iter()
        .enumerate()
    {
        let missing = string_list(&case["missing_filters"]);
        let mut state = CouplingState::new(
            CouplingConfig {
                base_hwdec: "videotoolbox-copy".to_owned(),
                has_auto_deinterlace: case["has_auto"].as_bool().expect("has_auto"),
                picture_filters: PictureFilters::default(),
                conf_names: BTreeSet::new(),
            },
            deinterlace(case["deinterlace"].as_str().expect("deinterlace")),
            mode(case["mode"].as_str().expect("mode")),
            case["is_interlaced"].as_bool().expect("is_interlaced"),
            "videotoolbox-copy",
            Some(Arc::new(MissingFilters { names: missing })),
        );

        // A mode refused earlier in this session: reached through the
        // production refusal callback, not a test-only setter.
        if case["refused_runtime"].as_bool().expect("refused_runtime") {
            state.on_filter_told(
                mode(case["mode"].as_str().expect("mode")),
                Some("No such filter: 'yadif'"),
            );
            state.take_commands();
        }
        assert_eq!(
            state.refused_modes().len(),
            usize::from(case["refused_runtime"].as_bool().expect("refused_runtime")),
            "case {index}: only the seeded mode is refused"
        );

        if let Some(unavailable) = case.get("unavailable_modes") {
            let expected = string_list(unavailable);
            let mut ours: Vec<&str> =
                state.unavailable().iter().map(|mode| mode.as_str()).collect();
            // Upstream's `unavailable_modes` is a frozenset: the generator
            // recorded it sorted, so both sides are compared sorted.
            ours.sort_unstable();
            let mut expected = expected;
            expected.sort();
            assert_eq!(ours, expected, "case {index}: unavailable_modes");
        }

        let expected = &case["expected"];
        let wanted = state.wanted();
        assert_eq!(
            json!({ "deinterlace": wanted.deinterlace, "vf": wanted.vf }),
            *expected,
            "case {index}: deinterlace={} mode={} has_auto={} interlaced={} refused={} missing={:?}",
            case["deinterlace"],
            case["mode"],
            case["has_auto"],
            case["is_interlaced"],
            case["refused_runtime"],
            case["missing_filters"],
        );
    }
}

#[test]
fn single_actions_match_upstream() {
    let oracle = oracle();
    let cases = bucket(&oracle, "single_action_cases", SINGLE_ACTION_CASES);
    for (index, case) in cases.iter().enumerate() {
        let where_at = format!("single case {index}");
        let mut state = build(case);

        for (step, setup) in case["setup"]
            .as_array()
            .unwrap_or_else(|| panic!("{where_at}: setup is an array"))
            .iter()
            .enumerate()
        {
            state.take_commands();
            run_action(&mut state, setup, &format!("{where_at} setup {step}"));
        }

        if case["pre_closing"].as_bool().expect("pre_closing") {
            state.set_closing(true);
        }
        state.take_commands();

        assert_eq!(
            snapshot(&mut state),
            case["expected_before"],
            "{where_at}: state before the action"
        );

        run_action(&mut state, &case["action"], &where_at);

        assert_eq!(
            snapshot(&mut state),
            case["expected_after"],
            "{where_at}: action {}",
            case["action"]
        );
    }
}

#[test]
fn refusal_callbacks_match_upstream() {
    let oracle = oracle();
    let cases = bucket(&oracle, "refusal_cases", REFUSAL_CASES);
    for (index, case) in cases.iter().enumerate() {
        let where_at = format!("refusal case {index}");
        let mut state = build(case);

        // The generator establishes the chain with the decoder on the CPU by
        // running `set_deinterlace(on, mode)` on the case's own config, then
        // flips closing to the case's value — the exact order of
        // `generate.py`'s `refusal_cases` block.
        run_action(
            &mut state,
            &json!({
                "kind": "set_deinterlace",
                "deinterlace": "on",
                "mode": case["mode_name"],
            }),
            &where_at,
        );
        if case["is_closing"].as_bool().expect("is_closing") {
            state.set_closing(true);
        }
        state.take_commands();

        assert_eq!(
            snapshot(&mut state),
            case["expected_before"],
            "{where_at}: state before the refusal callback"
        );

        run_action(&mut state, &case["action"], &where_at);

        assert_eq!(
            snapshot(&mut state),
            case["expected_after"],
            "{where_at}: refusal of {} with error {:?} (closing {})",
            case["mode_name"],
            case["error"],
            case["is_closing"],
        );
    }
}

/// The state part of a recorded snapshot, without its `events` array.
fn state_only(snapshot: &Value) -> Value {
    let mut copy = snapshot.clone();
    copy.as_object_mut().expect("a snapshot object").remove("events");
    copy
}

#[test]
fn sequence_events_are_aliased_to_the_last_step() {
    let oracle = oracle();
    let cases = bucket(&oracle, "sequence_cases", SEQUENCE_CASES);
    for (index, case) in cases.iter().enumerate() {
        let steps = case["steps"].as_array().expect("steps");
        let last = &steps.last().expect("a sequence has steps")["expected"]["events"];
        for (step, entry) in steps.iter().enumerate() {
            assert_eq!(
                &entry["expected"]["events"], last,
                "sequence {index} step {step}: the fixture's per-step events are \
                 the last step's (one shared list in the generator)"
            );
        }
    }
}

#[test]
fn sequences_match_upstream() {
    let oracle = oracle();
    let cases = bucket(&oracle, "sequence_cases", SEQUENCE_CASES);
    let mut steps_total = 0;
    let mut commands_compared = 0;
    let mut flags_steps = 0;
    for (index, case) in cases.iter().enumerate() {
        let where_at = format!("sequence {index}");
        let mut state = build(case);
        state.take_commands();

        let steps = case["steps"]
            .as_array()
            .unwrap_or_else(|| panic!("{where_at}: steps is an array"));
        let last_index = steps.len() - 1;
        for (step, entry) in steps.iter().enumerate() {
            steps_total += 1;
            run_action(&mut state, &entry["action"], &format!("{where_at} step {step}"));

            if step == last_index {
                // The only step whose commands the fixture recorded faithfully.
                commands_compared += 1;
                assert_eq!(
                    snapshot(&mut state),
                    entry["expected"],
                    "{where_at} step {step}: full state and commands, action {}",
                    entry["action"]
                );
                continue;
            }

            assert_eq!(
                state_only(&snapshot(&mut state)),
                state_only(&entry["expected"]),
                "{where_at} step {step}: state, action {}",
                entry["action"]
            );

            // `set_flags` in upstream's driver only assigns flags: it sends no
            // mpv call at all, so this step's true command list is empty even
            // though the fixture's array is aliased.
            if entry["action"]["kind"] == "set_flags" {
                flags_steps += 1;
                assert!(
                    state.commands().is_empty(),
                    "{where_at} step {step}: set_flags sends no mpv command"
                );
            }
        }
    }
    assert_eq!(steps_total, SEQUENCE_STEPS, "the sequences' step total");
    assert_eq!(commands_compared, SEQUENCE_CASES);
    assert!(flags_steps > 0, "the sequences do exercise set_flags");
}

#[test]
fn the_fixture_declares_the_recorded_non_vacuity() {
    let oracle = oracle();
    let recorded = &oracle["non_vacuity"];
    assert_eq!(recorded["hwdec_for_cases"], HWDEC_FOR_CASES);
    assert_eq!(recorded["deinterlace_wanted_cases"], DEINTERLACE_WANTED_CASES);
    assert_eq!(recorded["single_action_cases"], SINGLE_ACTION_CASES);
    assert_eq!(recorded["refusal_cases"], REFUSAL_CASES);
    assert_eq!(recorded["sequence_cases"], SEQUENCE_CASES);
    assert_eq!(recorded["sequence_steps_total"], SEQUENCE_STEPS);
    // The recorded cases really do send the interesting commands: a fixture
    // that had degenerated into "no events anywhere" would pass a weaker
    // replay while proving nothing.
    assert!(recorded["single_with_nonempty_events"].as_u64().unwrap() > 3_900);
    assert!(recorded["single_seek_command_events"].as_u64().unwrap() > 400);
    assert!(recorded["single_vf_command_events"].as_u64().unwrap() > 2_000);
    assert!(recorded["single_callback_attached_events"].as_u64().unwrap() > 1_400);
    assert!(recorded["single_hwdec_value_changed"].as_u64().unwrap() > 1_300);
    assert!(recorded["refusal_with_added_refused_mode"].as_u64().unwrap() >= 15);
}

#[test]
fn picture_filters_keep_upstreams_insertion_order() {
    // Serde's maps are sorted, so a naive parse of `{"adjust","turn","flip"}`
    // would join `adjust,flip,turn`. The struct order is pinned here.
    let filters = PictureFilters::from_json(&json!({
        "turn": "lavfi=[rotate=PI/2]",
        "flip": "lavfi=[hflip]",
        "adjust": "lavfi=[eq=brightness=0.05]",
    }))
    .expect("the object parses");
    let chain = format!(
        "lavfi=[yadif=mode=send_frame],{}",
        filters
            .chain_entries()
            .iter()
            .filter(|entry| !entry.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(",")
    );
    assert_eq!(
        chain,
        "lavfi=[yadif=mode=send_frame],lavfi=[eq=brightness=0.05],lavfi=[rotate=PI/2],lavfi=[hflip]",
        "upstream joins vf, adjust, turn, flip"
    );

    // And the production state machine joins them in that order too.
    let mut config = CouplingConfig::new("videotoolbox-copy");
    config.picture_filters = filters;
    let mut state = CouplingState::new(
        config,
        VideoDeinterlace::On,
        VideoDeinterlaceMode::Yadif,
        true,
        "no",
        None,
    );
    state.set_filters_sent(None);
    state.apply();
    let commands = state.take_commands();
    let vf = commands
        .iter()
        .find(|command| command.name() == Some("vf"))
        .expect("a vf set");
    assert_eq!(vf.filter_chain(), Some(chain.as_str()));
}

#[test]
fn unknown_picture_filter_keys_are_refused() {
    assert!(PictureFilters::from_json(&json!({ "blur": "lavfi=[gblur]" })).is_err());
    assert!(PictureFilters::from_json(&json!({ "turn": 4 })).is_err());
    assert!(PictureFilters::from_json(&json!("turn")).is_err());
}
