//! Parity with upstream GridPlayer's Now Playing session, against the committed
//! golden oracle (`tests/fixtures/media_session/now_playing_oracle.json`, copied
//! byte for byte from the reviewed generator run at upstream commit
//! `0d395209d6a59a98c64019ab0fbe92d147602f83`; its README sits beside it as
//! `now_playing_oracle.README.md`).
//!
//! What is replayed, all of it against the production core
//! ([`MediaSessionCore`] / [`NowPlayingSession`]) with upstream's profile
//! ([`MediaSessionConfig::upstream_parity`]) and a
//! [`RecordingHost`](player_core::media_session::testing::RecordingHost):
//!
//! 1. **13 scenarios, 72 steps**: `init`, `set_enabled`, `refresh`, a timer
//!    fire, context changes, real media-key presses through the registered
//!    command, a direct `run_media_key`, `raise_window` and pure key lookups.
//!    Every step's `events` must match **in order**, and its `stateAfter` fields
//!    (`sessionActive`, `timerActive`, `timerIntervalMs`, `enabledKeys`,
//!    `nowPlayingInfo`, `playbackState`, `scenarioSessionsActiveTargets`,
//!    `unusedCommandsEnabled`) must match, plus `handlerReturn` /
//!    `actionForKeyResult` / `expectedMediaState` where the oracle records them.
//! 2. **2 direct session cases, 7 operations**: `update`/`close` on a bare
//!    session, including `STOPPED` (`playbackState = 3` with the dictionary
//!    still set) and a double `close()`.
//! 3. **The counts** the oracle declares (`13`/`72`/`2`/`7`), so a scenario can
//!    never be silently skipped, and the fixture's SHA-256.
//!
//! Two honest normalizations, and nothing else:
//!
//! - **Target tokens.** The oracle records the random object pointer the fake
//!   command center returned (`"token": "tok-…"`); the recording host mints its
//!   own and keeps it. Tokens are therefore compared by *pairing*: the host
//!   panics if a target is removed without one or removed twice (see
//!   `RecordingHost`), and `scenarioSessionsActiveTargets` counts the live ones.
//!   The token string itself is dropped from both sides.
//! - **Fake helper markers are *not* dropped.** `makeSessionRequested`,
//!   `makeSession`, `timerFire` and `sessionDeleteLater` are in the oracle
//!   because the fakes wrote them; the recording host writes the same four at
//!   the same points (the harness fires the timer marker explicitly for a
//!   `timer_fire` step), so they are compared like every other event.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use player_core::media_session::core::{MediaSessionCore, NowPlayingSession};
use player_core::media_session::model::{
    COMMAND_TARGETS, CellMediaInfo, ContextData, KEY_NEXT, KEY_PAUSE, KEY_PLAY, KEY_PLAY_PAUSE,
    KEY_PREVIOUS, KEY_STOP, MEDIA_KEYS, MediaKeyActionMap, MediaSessionConfig, MediaState,
    PlaybackStatus, REFRESH_MS,
};
use player_core::media_session::testing::{RecordingHost, SharedContext, TriggerBehaviour};
use serde_json::{Value, json};

const ORACLE: &str = include_str!("fixtures/media_session/now_playing_oracle.json");

/// The reviewed fixture's SHA-256 (the oracle's README records the same value).
const ORACLE_SHA256: &str = "03a52ef2df2cbd5307cb337d9203d98f98a42d6fe50da697538ec4dfc33c471f";

fn oracle() -> Value {
    serde_json::from_str(ORACLE).expect("the committed oracle parses")
}

// ---------------------------------------------------------------------------
// The scenario specs, transcribed from the generator
// (`generate.py`, section 4: `add(name, ctx, steps, …)`).
// ---------------------------------------------------------------------------

/// One video of a fake player context.
#[derive(Debug, Clone)]
struct Video {
    uri_name: String,
    title: String,
}

fn video(uri_name: impl Into<String>, title: impl Into<String>) -> Video {
    Video {
        uri_name: uri_name.into(),
        title: title.into(),
    }
}

/// A change to the fake player context (the oracle's `set_ctx` step).
#[derive(Debug, Clone)]
enum Patch {
    Videos(Vec<Video>),
    Unpaused(bool),
    Keymap(Vec<(&'static str, &'static str)>),
    Available(Vec<(&'static str, bool)>),
    WindowAway(bool),
    Playlist(Option<String>),
    SingleMode {
        on: bool,
        big_index: Option<usize>,
    },
    /// The fake player's action behaviours change (S6 rebinds Play/Pause to
    /// their own actions, which do what their names say).
    OnTrigger,
}

/// One step of a scenario (the oracle's `op`).
#[derive(Debug, Clone)]
enum Op {
    Init,
    SetEnabled(bool),
    Refresh,
    TimerFire,
    SetCtx(Vec<Patch>),
    MediaKey(&'static str),
    RunMediaKey(&'static str),
    RaiseWindow,
    ActionForKey(&'static str),
}

/// A scenario's starting context and steps.
#[derive(Debug, Clone)]
struct ScenarioSpec {
    name: &'static str,
    initial_setting: bool,
    session_available: bool,
    videos: Vec<Video>,
    unpaused: bool,
    keymap: Vec<(&'static str, &'static str)>,
    available: Vec<(&'static str, bool)>,
    window_away: bool,
    playlist: Option<String>,
    on_trigger: Vec<(&'static str, TriggerBehaviour)>,
    steps: Vec<Op>,
}

/// Upstream's `FULL_KEYMAP` (the generator's seven bindings).
fn full_keymap() -> Vec<(&'static str, &'static str)> {
    vec![
        (KEY_PLAY_PAUSE, "Play / Pause"),
        (KEY_PLAY, "Play"),
        (KEY_PAUSE, "Pause"),
        (KEY_STOP, "Stop"),
        (KEY_NEXT, "Next"),
        (KEY_PREVIOUS, "Previous"),
    ]
}

fn toggle_only_keymap() -> Vec<(&'static str, &'static str)> {
    vec![(KEY_PLAY_PAUSE, "Play / Pause")]
}

/// The thirteen scenarios, in the oracle's own order, with the contexts and
/// steps the generator ran.
fn scenarios() -> Vec<ScenarioSpec> {
    let base = |name: &'static str| ScenarioSpec {
        name,
        initial_setting: true,
        session_available: true,
        videos: vec![video("a.mp4", "A")],
        unpaused: true,
        keymap: full_keymap(),
        available: Vec::new(),
        window_away: false,
        playlist: None,
        on_trigger: Vec::new(),
        steps: Vec::new(),
    };

    let mut specs = Vec::new();

    // S1: the setting off at init never creates a session; enabling then
    // releasing works, and both are idempotent.
    specs.push(ScenarioSpec {
        initial_setting: false,
        videos: vec![video("a.mp4", "Alpha")],
        steps: vec![
            Op::Init,
            Op::SetEnabled(true),
            Op::SetEnabled(true),
            Op::SetEnabled(false),
            Op::SetEnabled(false),
        ],
        ..base("initial_setting_off_then_manual_enable_and_disable")
    });

    // S2: zero videos holds Now Playing released and all six keys disabled;
    // a context change is not pushed until the next refresh.
    specs.push(ScenarioSpec {
        videos: Vec::new(),
        unpaused: false,
        steps: vec![
            Op::Init,
            Op::SetCtx(vec![
                Patch::Videos(vec![video("clip.mp4", "Solo Title")]),
                Patch::Unpaused(true),
            ]),
            Op::Refresh,
            Op::SetCtx(vec![Patch::Videos(Vec::new()), Patch::Unpaused(false)]),
            Op::Refresh,
            Op::Refresh,
        ],
        ..base("zero_videos_releases_now_playing")
    });

    // S3: title resolution — the single video's file name, Single Mode's big
    // cell, the saved playlist's stem, and `Videos: {count:,}`.
    let playlist = Some("/Users/alice/Movies/My Vacation.gpls".to_owned());
    let two = || {
        vec![
            video("one.mp4", "First Title"),
            video("two.mp4", "Second"),
        ]
    };
    specs.push(ScenarioSpec {
        videos: vec![video("only.mp4", "")],
        unpaused: false,
        steps: vec![
            Op::Init,
            Op::SetCtx(vec![
                Patch::Videos(two()),
                Patch::Unpaused(true),
                Patch::Playlist(playlist.clone()),
            ]),
            Op::Refresh,
            Op::SetCtx(vec![
                Patch::Videos(two()),
                Patch::SingleMode {
                    on: true,
                    big_index: Some(1),
                },
            ]),
            Op::Refresh,
            // The big one closed while Single Mode has not heard of it.
            Op::SetCtx(vec![
                Patch::Videos(vec![video("one.mp4", "First Title")]),
                Patch::SingleMode {
                    on: true,
                    big_index: Some(5),
                },
            ]),
            Op::Refresh,
            Op::SetCtx(vec![
                Patch::Videos(
                    (0..40)
                        .map(|index| video(format!("v{index}.mp4"), format!("T{index}")))
                        .collect(),
                ),
                Patch::Playlist(None),
            ]),
            Op::Refresh,
            Op::SetCtx(vec![
                Patch::Videos(
                    (0..1234)
                        .map(|index| video(format!("v{index}.mp4"), format!("T{index}")))
                        .collect(),
                ),
                Patch::Playlist(None),
            ]),
            Op::Refresh,
        ],
        ..base("title_resolution_all_four_rules")
    });

    // S4: command enablement subsets: unbound keys, unavailable actions and the
    // play/pause fallbacks.
    specs.push(ScenarioSpec {
        keymap: vec![(KEY_PLAY_PAUSE, "Play / Pause"), (KEY_NEXT, "Next")],
        steps: vec![
            Op::Init,
            Op::SetCtx(vec![Patch::Available(vec![
                ("Play / Pause", true),
                ("Next", false),
                ("Play", true),
                ("Pause", true),
            ])]),
            Op::Refresh,
            // Play and Pause unbound directly, Play/Pause still bound.
            Op::SetCtx(vec![
                Patch::Keymap(toggle_only_keymap()),
                Patch::Available(vec![("Play / Pause", true)]),
            ]),
            Op::Refresh,
            Op::SetCtx(vec![Patch::Available(vec![("Play / Pause", false)])]),
            Op::Refresh,
        ],
        ..base("key_enablement_subset_unbound_unavailable_and_play_pause_fallback")
    });

    // S5: the toggle key unbound falls back to Pause while playing and Play
    // while paused.
    specs.push(ScenarioSpec {
        keymap: vec![
            (KEY_PAUSE, "Pause Action"),
            (KEY_PLAY, "Play Action"),
        ],
        on_trigger: vec![
            ("Pause Action", TriggerBehaviour::Pause),
            ("Play Action", TriggerBehaviour::Play),
        ],
        steps: vec![
            Op::Init,
            Op::MediaKey(KEY_PLAY_PAUSE),
            Op::MediaKey(KEY_PLAY_PAUSE),
        ],
        ..base("unbound_toggle_media_key_uses_pause_when_playing_play_when_paused")
    });

    // S6: Play while playing and Pause while paused are suppressed, and a
    // separately bound Play is never suppressed.
    specs.push(ScenarioSpec {
        keymap: vec![
            (KEY_PLAY_PAUSE, "Play / Pause"),
            (KEY_PLAY, "Play / Pause"),
            (KEY_PAUSE, "Play / Pause"),
        ],
        on_trigger: vec![("Play / Pause", TriggerBehaviour::TogglePause)],
        steps: vec![
            Op::Init,
            Op::MediaKey(KEY_PLAY),
            Op::MediaKey(KEY_PAUSE),
            Op::MediaKey(KEY_PAUSE),
            Op::MediaKey(KEY_PLAY),
            // Now Play and Pause are bound to their own actions: never
            // suppressed.
            Op::SetCtx(vec![
                Patch::Unpaused(false),
                Patch::Keymap(vec![
                    (KEY_PLAY_PAUSE, "Play / Pause"),
                    (KEY_PLAY, "Dedicated Play"),
                    (KEY_PAUSE, "Dedicated Pause"),
                ]),
                Patch::OnTrigger,
            ]),
            Op::MediaKey(KEY_PLAY),
            Op::MediaKey(KEY_PLAY),
        ],
        ..base("play_while_playing_and_pause_while_paused_suppressed")
    });

    // S7: an unknown key string resolves to nothing; the toggle resolves.
    specs.push(ScenarioSpec {
        steps: vec![
            Op::Init,
            Op::ActionForKey("Media Fast Forward"),
            Op::ActionForKey(KEY_PLAY_PAUSE),
        ],
        ..base("unknown_media_key_noop")
    });

    // S8: a media key while the window is away forgets the minimize pause, and
    // only when it actually ran.
    specs.push(ScenarioSpec {
        window_away: true,
        keymap: vec![
            (KEY_PLAY_PAUSE, "Play / Pause"),
            (KEY_PLAY, "Play / Pause"),
            (KEY_PAUSE, "Play / Pause"),
        ],
        on_trigger: vec![("Play / Pause", TriggerBehaviour::TogglePause)],
        steps: vec![
            Op::Init,
            Op::MediaKey(KEY_PLAY),
            Op::MediaKey(KEY_PAUSE),
            Op::SetCtx(vec![Patch::WindowAway(false)]),
            Op::MediaKey(KEY_PLAY),
            Op::RaiseWindow,
        ],
        ..base("window_away_forget_minimize_pause")
    });

    // S9: the 1 Hz refresh catches a title change with no signal to say so, and
    // turning the session off stops the timer and closes the targets.
    specs.push(ScenarioSpec {
        videos: vec![video("a.mp4", "Before")],
        steps: vec![
            Op::Init,
            Op::SetCtx(vec![Patch::Videos(vec![video(
                "a.mp4",
                "After Title Edit",
            )])]),
            Op::TimerFire,
            Op::TimerFire,
            Op::SetEnabled(false),
            Op::SetEnabled(true),
            Op::TimerFire,
        ],
        ..base("timer_refresh_catches_title_change_and_cleanup_closes_targets")
    });

    // S10: no session to be had: nothing is created, and the next enable asks
    // the factory again.
    specs.push(ScenarioSpec {
        session_available: false,
        steps: vec![
            Op::Init,
            Op::SetEnabled(true),
            Op::SetEnabled(true),
            Op::Refresh,
        ],
        ..base("session_unavailable_factory_none_then_available_retry")
    });

    // S11: the full state matrix, then the release.
    specs.push(ScenarioSpec {
        steps: vec![Op::Init, Op::SetEnabled(false)],
        ..base("nowplaying_session_direct_stopped_and_full_state_matrix")
    });

    // S12: frozenset equality ignores insertion order, so flipping the keymap's
    // order writes nothing.
    specs.push(ScenarioSpec {
        keymap: vec![(KEY_STOP, "Stop"), (KEY_NEXT, "Next")],
        steps: vec![
            Op::Init,
            Op::SetCtx(vec![Patch::Keymap(vec![
                (KEY_NEXT, "Next"),
                (KEY_STOP, "Stop"),
            ])]),
            Op::Refresh,
            Op::SetCtx(vec![Patch::Unpaused(false)]),
            Op::Refresh,
            Op::SetCtx(vec![Patch::Unpaused(true)]),
            Op::Refresh,
        ],
        ..base("keys_frozenset_order_independence_dedupe")
    });

    // S13: a direct `run_media_key` with an unmapped key is a no-op.
    specs.push(ScenarioSpec {
        keymap: Vec::new(),
        steps: vec![
            Op::Init,
            Op::RunMediaKey(KEY_PLAY_PAUSE),
            Op::RunMediaKey("Not A Media Key"),
        ],
        ..base("run_media_key_direct_unmapped_action_none_noop")
    });

    specs
}

/// Build the fake player context from a scenario spec.
fn build_context(spec: &ScenarioSpec) -> (ContextData, Rc<Cell<bool>>) {
    let unpaused = Rc::new(Cell::new(spec.unpaused));
    let data = ContextData {
        cells: cells_of(&spec.videos),
        any_unpaused: spec.unpaused,
        media_key_map: MediaKeyActionMap::from_pairs(
            spec.keymap
                .iter()
                .map(|(key, action)| (*key, Some(*action))),
        ),
        is_window_away: spec.window_away,
        saved_playlist_path: spec.playlist.clone(),
        unavailable_actions: spec
            .available
            .iter()
            .filter(|(_, available)| !available)
            .map(|(action, _)| (*action).to_owned())
            .collect::<BTreeSet<_>>(),
        ..ContextData::default()
    };
    (data, unpaused)
}

/// Cells for videos: ids are stable per index, which is what Single Mode's "is
/// the big one still open" check compares.
fn cells_of(videos: &[Video]) -> Vec<CellMediaInfo> {
    videos
        .iter()
        .enumerate()
        .map(|(index, video)| CellMediaInfo {
            id: format!("cell-{index}"),
            title: video.title.clone(),
            uri_name: video.uri_name.clone(),
            is_loaded: true,
            is_seekable: true,
            ..CellMediaInfo::default()
        })
        .collect()
}

fn apply_patch(patch: &Patch, ctx: &mut SharedContext) {
    match patch {
        Patch::Videos(videos) => ctx.data_mut().cells = cells_of(videos),
        Patch::Unpaused(unpaused) => {
            ctx.unpaused_flag().set(*unpaused);
            ctx.data_mut().any_unpaused = *unpaused;
        }
        Patch::Keymap(keymap) => {
            ctx.data_mut().media_key_map =
                MediaKeyActionMap::from_pairs(keymap.iter().map(|(key, action)| (*key, Some(*action))));
        }
        Patch::Available(available) => {
            ctx.data_mut().unavailable_actions = available
                .iter()
                .filter(|(_, is_available)| !is_available)
                .map(|(action, _)| (*action).to_owned())
                .collect();
        }
        Patch::WindowAway(away) => ctx.data_mut().is_window_away = *away,
        Patch::Playlist(path) => ctx.data_mut().saved_playlist_path = path.clone(),
        Patch::SingleMode { on, big_index } => {
            ctx.data_mut().is_single_mode = *on;
            ctx.data_mut().big_cell_id = big_index
                .and_then(|index| ctx.data().cells.get(index))
                .map(|cell| cell.id.clone());
        }
        Patch::OnTrigger => {
            // The S6 rebinding: Play plays, Pause pauses. The runner installs
            // it before this step runs (behaviour is looked up by action id).
        }
    }
}

/// The oracle's per-step snapshot, from the core and the recording host.
fn snapshot(core: &MediaSessionCore, host: &RecordingHost) -> Value {
    let session_active = core.is_session_active();
    let enabled_keys: BTreeSet<String> = COMMAND_TARGETS
        .iter()
        .filter(|(command, _)| host.enabled(command).unwrap_or(false))
        .map(|(_, key)| (*key).to_owned())
        .collect();

    let now_playing_info = if session_active {
        host.system
            .last_info
            .as_ref()
            .map_or(Value::Null, |info| info.parity_value())
    } else {
        Value::Null
    };

    let playback_state = if session_active {
        host.system
            .last_playback_state
            .map_or(Value::Null, |state| json!(state))
    } else {
        Value::Null
    };

    json!({
        "sessionActive": session_active,
        "timerActive": host.system.timer_active,
        "timerIntervalMs": core.timer_interval_ms(),
        "enabledKeys": enabled_keys,
        "nowPlayingInfo": now_playing_info,
        "playbackState": playback_state,
        "scenarioSessionsActiveTargets": host.system.active_target_count(),
        "unusedCommandsEnabled": host
            .system
            .enabled_unused_count(core.config().unused_commands()),
    })
}

/// What the core would tell the system right now (`expectedMediaState` in the
/// oracle): `null` with no session.
fn expected_media_state(core: &MediaSessionCore, ctx: &SharedContext) -> Value {
    if !core.is_session_active() {
        return Value::Null;
    }
    match core.media_state(ctx) {
        None => Value::Null,
        Some(state) => json!({
            "status": state.status.name(),
            "title": state.title,
            "keys": state.keys,
        }),
    }
}

/// Strip the oracle's random token strings from `addTarget`/`removeTarget`
/// events (the recording host pairs its own tokens, see the module docs).
fn normalize_oracle_events(events: &[Value]) -> Vec<Value> {
    events
        .iter()
        .map(|event| {
            let mut event = event.clone();
            if let Some(object) = event.as_object_mut() {
                object.remove("token");
            }
            event
        })
        .collect()
}

/// A trigger-behaviour map for the fake player.
fn trigger_behaviour(
    pairs: &[(&'static str, TriggerBehaviour)],
) -> BTreeMap<String, TriggerBehaviour> {
    pairs
        .iter()
        .map(|(action, behaviour)| ((*action).to_owned(), *behaviour))
        .collect()
}

fn command_for_key(key: &str) -> &'static str {
    COMMAND_TARGETS
        .iter()
        .find(|(_, media_key)| *media_key == key)
        .map(|(command, _)| *command)
        .unwrap_or_else(|| panic!("{key} is not one of the six media keys"))
}

/// Run one scenario's steps against a fresh core and host, comparing every
/// step's events and snapshot with the oracle.
fn replay_scenario(spec: &ScenarioSpec, steps: &[Value]) -> usize {
    let config = MediaSessionConfig::upstream_parity();
    let mut core = MediaSessionCore::new(config);
    let mut host = RecordingHost::default();
    host.session_available = spec.session_available;

    let (data, unpaused) = build_context(spec);
    let mut ctx = SharedContext::new(data, unpaused);
    host.set_player(ctx.unpaused_flag(), trigger_behaviour(&spec.on_trigger));

    assert_eq!(
        core.timer_interval_ms(),
        REFRESH_MS,
        "{}: a fresh manager has upstream's one second interval",
        spec.name
    );

    let mut executed = 0;
    // S6 rebinds Play and Pause to their own actions partway through.
    let dedicated = trigger_behaviour(&[
        ("Play / Pause", TriggerBehaviour::TogglePause),
        ("Dedicated Play", TriggerBehaviour::Play),
        ("Dedicated Pause", TriggerBehaviour::Pause),
    ]);

    for (index, oracle_step) in steps.iter().enumerate() {
        let before = host.events.len();

        if let Op::SetCtx(patches) = &spec.steps[index] {
            for patch in patches {
                apply_patch(patch, &mut ctx);
                if matches!(patch, Patch::OnTrigger) {
                    host.set_player(ctx.unpaused_flag(), dedicated.clone());
                }
            }
        }

        let handler_return = match &spec.steps[index] {
            Op::Init => {
                core.init(spec.initial_setting, &ctx, &mut host);
                None
            }
            Op::SetEnabled(enabled) => {
                core.set_enabled(*enabled, &ctx, &mut host);
                None
            }
            Op::Refresh => {
                core.refresh(&ctx, &mut host);
                None
            }
            Op::TimerFire => {
                host.record_timer_fire();
                core.refresh(&ctx, &mut host);
                None
            }
            Op::SetCtx(_) => None,
            Op::MediaKey(key) => {
                let command = command_for_key(key);
                assert_eq!(
                    host.enabled(command),
                    Some(true),
                    "{}: {key} pressed while its command is disabled",
                    spec.name
                );
                let status = core.handle_remote_event(
                    player_core::media_session::IncomingRemoteEvent {
                        command: player_core::media_session::RemoteCommand::from_method_name(command)
                            .expect("a media command"),
                        position_time_seconds: None,
                    },
                    &ctx,
                    &mut host,
                );
                Some(status)
            }
            Op::RunMediaKey(key) => {
                core.run_media_key(key, &ctx, &mut host);
                None
            }
            Op::RaiseWindow => {
                core.raise_window(&mut host);
                None
            }
            Op::ActionForKey(key) => {
                let answer = core.action_for(key, &ctx);
                assert_eq!(
                    answer.map_or(Value::Null, |action| json!(action)),
                    oracle_step["actionForKeyResult"],
                    "{} step {} ({}): the key lookup",
                    spec.name,
                    index,
                    oracle_step["step"]
                );
                None
            }
        };

        let events = host.events_json()[before..].to_vec();
        assert_eq!(
            events,
            normalize_oracle_events(oracle_step["events"].as_array().expect("events")),
            "{} step {} ({}): the event trace",
            spec.name,
            index,
            oracle_step["step"]
        );

        assert_eq!(
            snapshot(&core, &host),
            oracle_step["stateAfter"],
            "{} step {} ({}): the state after",
            spec.name,
            index,
            oracle_step["step"]
        );

        assert_eq!(
            expected_media_state(&core, &ctx),
            oracle_step["expectedMediaState"],
            "{} step {} ({}): the media state",
            spec.name,
            index,
            oracle_step["step"]
        );

        if let Some(expected) = oracle_step.get("handlerReturn") {
            assert_eq!(
                json!(handler_return.expect("a handler ran")),
                *expected,
                "{} step {} ({}): the handler's status",
                spec.name,
                index,
                oracle_step["step"]
            );
        }

        executed += 1;
    }

    executed
}

// ---------------------------------------------------------------------------
// The tests
// ---------------------------------------------------------------------------

/// 13 scenarios, 72 steps, event for event and field for field.
#[test]
fn every_scenario_step_matches_the_upstream_trace() {
    let oracle = oracle();
    let counts = &oracle["counts"];
    let specs = scenarios();

    let oracle_scenarios = oracle["scenarios"].as_array().expect("scenarios");
    assert_eq!(
        oracle_scenarios.len(),
        counts["scenario_count"].as_u64().unwrap() as usize
    );
    assert_eq!(specs.len(), oracle_scenarios.len(), "every scenario is replayed");

    let mut executed_steps = 0;
    for (spec, oracle_scenario) in specs.iter().zip(oracle_scenarios) {
        assert_eq!(
            oracle_scenario["name"].as_str(),
            Some(spec.name),
            "the scenarios are replayed in the oracle's order"
        );
        let steps = oracle_scenario["steps"].as_array().expect("steps");
        assert_eq!(
            spec.steps.len(),
            steps.len(),
            "{}: every step is replayed",
            spec.name
        );
        executed_steps += replay_scenario(spec, steps);
    }

    assert_eq!(
        executed_steps,
        counts["scenario_step_count"].as_u64().unwrap() as usize
    );
    assert_eq!(executed_steps, 72);
}

/// The two direct session cases, all seven operations, including `STOPPED` and
/// a double `close()`.
#[test]
fn every_direct_session_case_matches_the_upstream_trace() {
    let oracle = oracle();
    let counts = &oracle["counts"];
    let config = MediaSessionConfig::upstream_parity();
    let ctx = SharedContext::new(
        ContextData::empty(),
        Rc::new(Cell::new(false)),
    );

    let cases = oracle["direct_session_cases"].as_array().expect("cases");
    assert_eq!(
        cases.len(),
        counts["direct_session_case_count"].as_u64().unwrap() as usize
    );

    let mut executed_ops = 0;
    for case in cases {
        let name = case["name"].as_str().expect("a case name");
        let mut host = RecordingHost::default();
        let mut session =
            NowPlayingSession::open(&config, &mut host).expect("a session for the case");
        // The oracle resets its event log after constructing the session, so the
        // construction's own calls are not part of the first operation.
        host.events.clear();

        for op in case["ops"].as_array().expect("ops") {
            let before = host.events.len();
            match op["op"].as_str().expect("an op") {
                "update" => {
                    let arg = &op["arg"];
                    let state = if arg.is_null() {
                        None
                    } else {
                        let status = match arg["status"].as_str().expect("a status") {
                            "PLAYING" => PlaybackStatus::Playing,
                            "PAUSED" => PlaybackStatus::Paused,
                            "STOPPED" => PlaybackStatus::Stopped,
                            other => panic!("{name}: unknown status {other}"),
                        };
                        let keys: BTreeSet<String> = arg["keys"]
                            .as_array()
                            .expect("keys")
                            .iter()
                            .map(|key| key.as_str().expect("a key").to_owned())
                            .collect();
                        Some(MediaState {
                            status,
                            title: arg["title"].as_str().expect("a title").to_owned(),
                            keys,
                        })
                    };
                    session.update(state.as_ref(), &config, &ctx, &mut host);
                }
                "close" => session.close(&config, &mut host),
                other => panic!("{name}: unknown op {other}"),
            }

            let events = host.events_json()[before..].to_vec();
            assert_eq!(
                events,
                normalize_oracle_events(op["events"].as_array().expect("events")),
                "{name}: the event trace of a {}",
                op["op"]
            );

            let enabled_keys: BTreeSet<String> = COMMAND_TARGETS
                .iter()
                .filter(|(command, _)| host.enabled(command).unwrap_or(false))
                .map(|(_, key)| (*key).to_owned())
                .collect();
            let now_playing_info = host
                .system
                .last_info
                .as_ref()
                .map_or(Value::Null, |info| info.parity_value());
            assert_eq!(
                json!(enabled_keys),
                op["enabledKeysAfter"],
                "{name}: enabled keys after a {}",
                op["op"]
            );
            assert_eq!(
                json!(host.system.active_target_count()),
                op["activeTargetsAfter"],
                "{name}: targets after a {}",
                op["op"]
            );
            assert_eq!(
                now_playing_info, op["nowPlayingInfoAfter"],
                "{name}: the dictionary after a {}",
                op["op"]
            );
            assert_eq!(
                json!(host.system.last_playback_state),
                op["playbackStateAfter"],
                "{name}: the playback state after a {}",
                op["op"]
            );

            executed_ops += 1;
        }

        // A closed session holds nothing, and never enabled an unused command.
        assert!(
            host.system.active_target_count() == 0 || session.targets().len() > 0,
            "{name}: targets are only live while the session is"
        );
        assert!(
            host.system
                .enabled_unused_count(&config.unused_commands())
                == 0,
            "{name}: an unused command was enabled"
        );
    }

    assert_eq!(
        executed_ops,
        counts["direct_session_op_count"].as_u64().unwrap() as usize
    );
    assert_eq!(executed_ops, 7);
}

/// The oracle's constants block is what the code holds: the six keys, the six
/// command methods, the eight unused commands and the numeric values.
#[test]
fn the_committed_constants_are_the_code_s_constants() {
    let oracle = oracle();
    let constants = &oracle["constants"];

    let keys: Vec<&str> = constants["MEDIA_KEYS"]
        .as_array()
        .expect("keys")
        .iter()
        .map(|key| key.as_str().expect("a key"))
        .collect();
    assert_eq!(keys, MEDIA_KEYS);
    assert_eq!(constants["_MEDIA_TYPE_VIDEO"].as_i64(), Some(2));
    assert_eq!(constants["_STATE_PLAYING"].as_i64(), Some(1));
    assert_eq!(constants["_STATE_PAUSED"].as_i64(), Some(2));
    assert_eq!(constants["_STATE_STOPPED"].as_i64(), Some(3));
    assert_eq!(constants["_HANDLED"].as_i64(), Some(0));
    assert_eq!(
        constants["REFRESH_MS"].as_u64(),
        Some(player_core::media_session::REFRESH_MS)
    );

    let unused: Vec<&str> = constants["_UNUSED_COMMANDS"]
        .as_array()
        .expect("unused commands")
        .iter()
        .map(|command| command.as_str().expect("a command"))
        .collect();
    assert_eq!(
        unused,
        player_core::media_session::model::UNUSED_COMMANDS
    );

    let mapping = oracle["commandMethodToMediaKey"]
        .as_object()
        .expect("the command mapping");
    assert_eq!(mapping.len(), 6);
    for (command, key) in mapping {
        assert_eq!(
            player_core::media_session::model::media_key_for_command(command),
            key.as_str(),
            "{command}"
        );
    }
}

/// The fixture is byte for byte the reviewed oracle.
#[test]
fn the_fixture_is_the_reviewed_golden_oracle() {
    assert_eq!(sha256_hex(ORACLE.as_bytes()), ORACLE_SHA256);
    let readme =
        include_str!("fixtures/media_session/now_playing_oracle.README.md");
    assert!(
        readme.contains("03a52ef2df2cbd5307cb337d9203d98f98a42d6fe50da697538ec4dfc33c471f")
    );
    assert!(readme.contains("13"));
    assert!(readme.contains("72"));
}

/// SHA-256, so the fixture's integrity is checked without a new dependency.
fn sha256_hex(input: &[u8]) -> String {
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

    let mut message = input.to_vec();
    let bit_length = (input.len() as u64) * 8;
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_length.to_be_bytes());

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

        for (slot, value) in state.iter_mut().zip(working) {
            *slot = slot.wrapping_add(value);
        }
    }

    state.iter().map(|word| format!("{word:08x}")).collect()
}
