//! Issue #22's own profile, end to end against the production core and a
//! recording host: the two deliberate extensions over upstream (`changePlaybackPositionCommand`
//! and the progress dictionary), the change-only rule at 1 Hz, the two
//! media-key target policies, and the handler-leak acceptance test.
//!
//! The upstream profile is replayed separately, byte for byte, in
//! `media_session_oracle.rs`; here the default profile
//! ([`MediaSessionConfig::native_player`]) is the one under test, with no
//! Objective-C object anywhere (ADR 0018 explains why that is not optional on a
//! working Mac).

use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;

use player_core::media_session::core::{MediaSessionCore, scrub_target};
use player_core::media_session::model::{
    CHANGE_POSITION_COMMAND, CellMediaInfo, COMMAND_FAILED, ContextData, HANDLED, KEY_NEXT,
    KEY_PAUSE, KEY_PLAY, KEY_PLAY_PAUSE, KEY_PREVIOUS, KEY_STOP, MEDIA_TYPE_VIDEO,
    NO_SUCH_CONTENT, PRODUCTION_UNUSED_COMMANDS, REFRESH_MS, MediaKeyActionMap,
    MediaKeyTargetPolicy, MediaSessionConfig, MediaSessionContext,
};
use player_core::media_session::ports::{IncomingRemoteEvent, MediaEffect, RemoteCommand};
use player_core::media_session::testing::{RecordingHost, SharedContext, TriggerBehaviour};

fn cell(id: &str, title: &str, uri_name: &str) -> CellMediaInfo {
    CellMediaInfo {
        id: id.to_owned(),
        title: title.to_owned(),
        uri_name: uri_name.to_owned(),
        is_loaded: true,
        is_seekable: true,
        ..CellMediaInfo::default()
    }
}

fn context(cells: Vec<CellMediaInfo>, unpaused: bool) -> ContextData {
    ContextData {
        cells,
        any_unpaused: unpaused,
        media_key_map: MediaKeyActionMap::with_defaults(MediaKeyTargetPolicy::Active),
        ..ContextData::default()
    }
}

/// A playing 60-second cell with a one-second position, active and seekable.
fn playing_context() -> ContextData {
    let mut playing = cell("a", "My Vacation", "a.mp4");
    playing.duration_ms = Some(60_000);
    playing.position_ms = 1_000;
    ContextData {
        active_cell_id: Some("a".to_owned()),
        ..context(vec![playing], true)
    }
}

fn open_session(
    config: MediaSessionConfig,
    ctx: &dyn MediaSessionContext,
) -> (MediaSessionCore, RecordingHost) {
    let mut host = RecordingHost::default();
    let mut core = MediaSessionCore::new(config);
    core.set_enabled(true, ctx, &mut host);
    (core, host)
}

#[test]
fn the_production_session_disables_only_the_other_seven_commands() {
    let ctx = playing_context();
    let (_core, host) = open_session(MediaSessionConfig::native_player(), &ctx);

    assert_eq!(PRODUCTION_UNUSED_COMMANDS.len(), 7);
    assert!(!PRODUCTION_UNUSED_COMMANDS.contains(&CHANGE_POSITION_COMMAND));
    for command in PRODUCTION_UNUSED_COMMANDS {
        assert_eq!(host.enabled(command), Some(false), "{command}");
    }
    assert_eq!(
        host.system.enabled_unused_count(&PRODUCTION_UNUSED_COMMANDS),
        0
    );

    // The six media commands are enabled for the bound keys, and the scrub
    // command is enabled because the active cell can seek.
    for (command, _) in player_core::media_session::model::COMMAND_TARGETS {
        assert_eq!(host.enabled(command), Some(true), "{command}");
    }
    assert_eq!(host.enabled(CHANGE_POSITION_COMMAND), Some(true));
    assert_eq!(host.system.active_target_count(), 6);
}

#[test]
fn the_dictionary_carries_title_type_duration_elapsed_and_rate() {
    let ctx = playing_context();
    let (_core, host) = open_session(MediaSessionConfig::native_player(), &ctx);

    let info = host
        .system
        .last_info
        .as_ref()
        .expect("the dictionary was set");
    assert_eq!(info.title, "My Vacation");
    assert_eq!(info.media_type, MEDIA_TYPE_VIDEO);
    assert_eq!(info.duration_seconds, Some(60.0));
    assert_eq!(info.elapsed_seconds, Some(1.0));
    assert_eq!(info.playback_rate, Some(1.0));
    assert_eq!(host.system.last_playback_state, Some(1));
}

#[test]
fn one_hertz_ticks_advance_elapsed_while_unchanged_inputs_write_nothing() {
    let ctx = playing_context();
    let (mut core, mut host) = open_session(MediaSessionConfig::native_player(), &ctx);
    assert_eq!(core.timer_interval_ms(), REFRESH_MS);

    // Three ticks, each with the position the engine reports one second later.
    let mut data = ctx.clone();
    let mut writes = Vec::new();
    for second in 2..=4u64 {
        data.cells[0].position_ms = second * 1_000;
        let before = host.events.len();
        core.refresh(&data, &mut host);
        writes.push(host.events[before..].to_vec());
        // A second refresh in the same tick (a signal and the timer together)
        // must write nothing: the state, dictionary and scrub flag are equal.
        let before = host.events.len();
        core.refresh(&data, &mut host);
        assert!(host.events[before..].is_empty(), "tick {second} wrote twice");
    }

    for events in &writes {
        let info_events: Vec<_> = events.iter().filter(|event| event.ev == "info").collect();
        assert_eq!(info_events.len(), 1, "one dictionary write per tick");
        assert!(
            info_events[0].value.is_some(),
            "the written event carries the dictionary"
        );
    }

    let elapsed = host
        .system
        .last_info
        .as_ref()
        .and_then(|info| info.elapsed_seconds);
    assert_eq!(elapsed, Some(4.0));
}

#[test]
fn pausing_reports_rate_zero_and_a_paused_state() {
    let ctx = playing_context();
    let (mut core, mut host) = open_session(MediaSessionConfig::native_player(), &ctx);

    let mut paused = ctx.clone();
    paused.any_unpaused = false;
    paused.cells[0].is_paused = true;
    core.refresh(&paused, &mut host);

    assert_eq!(host.system.last_playback_state, Some(2));
    let info = host.system.last_info.as_ref().expect("the dictionary");
    assert_eq!(info.playback_rate, Some(0.0));
    assert_eq!(info.elapsed_seconds, Some(1.0));
}

#[test]
fn clearing_every_cell_releases_the_dictionary_and_disables_the_scrubber() {
    let ctx = playing_context();
    let (mut core, mut host) = open_session(MediaSessionConfig::native_player(), &ctx);

    let empty = ContextData {
        media_key_map: MediaKeyActionMap::with_defaults(MediaKeyTargetPolicy::Active),
        ..ContextData::default()
    };
    core.refresh(&empty, &mut host);

    assert_eq!(host.system.last_info, None);
    assert_eq!(host.system.last_playback_state, Some(3));
    assert_eq!(host.enabled(CHANGE_POSITION_COMMAND), Some(false));
    for (command, _) in player_core::media_session::model::COMMAND_TARGETS {
        assert_eq!(host.enabled(command), Some(false), "{command}");
    }
}

#[test]
fn the_scrub_command_seeks_the_active_cell_in_milliseconds() {
    let ctx = playing_context();
    let (mut core, mut host) = open_session(MediaSessionConfig::native_player(), &ctx);
    let before = host.events.len();

    let status = core.handle_remote_event(
        IncomingRemoteEvent::scrub(12.345),
        &ctx,
        &mut host,
    );

    assert_eq!(status, HANDLED);
    assert_eq!(
        host.effects.last(),
        Some(&MediaEffect::SeekAbsolute {
            cell_id: "a".to_owned(),
            position_ms: 12_345,
        })
    );
    assert_eq!(
        host.events[before].ev, "seekAbsolute",
        "the seek is the only effect and nothing is re-pushed"
    );
    assert_eq!(host.events.len(), before + 1);
}

#[test]
fn a_scrub_beyond_the_duration_is_clamped_and_a_bad_timestamp_is_refused() {
    let ctx = playing_context();
    let (mut core, mut host) = open_session(MediaSessionConfig::native_player(), &ctx);

    assert_eq!(
        core.handle_remote_event(IncomingRemoteEvent::scrub(99.0), &ctx, &mut host),
        HANDLED
    );
    assert_eq!(
        host.effects.last(),
        Some(&MediaEffect::SeekAbsolute {
            cell_id: "a".to_owned(),
            position_ms: 60_000,
        })
    );

    assert_eq!(
        core.handle_remote_event(IncomingRemoteEvent::scrub(f64::NAN), &ctx, &mut host),
        COMMAND_FAILED
    );
    let without_payload = IncomingRemoteEvent {
        command: RemoteCommand::ChangePlaybackPosition,
        position_time_seconds: None,
    };
    assert_eq!(
        core.handle_remote_event(without_payload, &ctx, &mut host),
        NO_SUCH_CONTENT
    );
}

#[test]
fn the_scrub_target_is_the_active_cell_else_the_first_seekable_one() {
    let mut active = cell("a", "A", "a.mp4");
    active.is_seekable = false;
    let mut first = cell("b", "B", "b.mp4");
    first.is_seekable = false;
    let third = cell("c", "C", "c.mp4");
    let ctx = ContextData {
        cells: vec![active, first, third],
        active_cell_id: Some("a".to_owned()),
        ..ContextData::default()
    };
    assert_eq!(scrub_target(&ctx).map(|cell| cell.id.as_str()), Some("c"));

    let ctx = ContextData {
        cells: vec![
            {
                let mut seekable = cell("a", "A", "a.mp4");
                seekable.duration_ms = Some(1_000);
                seekable
            },
            cell("b", "B", "b.mp4"),
        ],
        active_cell_id: Some("a".to_owned()),
        ..ContextData::default()
    };
    assert_eq!(scrub_target(&ctx).map(|cell| cell.id.as_str()), Some("a"));
}

#[test]
fn the_active_policy_maps_the_six_keys_to_the_active_cell_actions() {
    let ctx = playing_context();
    let mut host = RecordingHost::default();
    let unpaused = Rc::new(Cell::new(true));
    host.set_player(
        unpaused.clone(),
        [
            ("playback.playPause".to_owned(), TriggerBehaviour::TogglePause),
            ("playback.play".to_owned(), TriggerBehaviour::Play),
            ("playback.pause".to_owned(), TriggerBehaviour::Pause),
            ("playback.stop".to_owned(), TriggerBehaviour::Pause),
            ("playback.nextFile".to_owned(), TriggerBehaviour::Play),
            ("playback.previousFile".to_owned(), TriggerBehaviour::Play),
        ]
        .into_iter()
        .collect(),
    );
    let ctx = SharedContext::new(ctx, unpaused);
    let mut core = MediaSessionCore::new(MediaSessionConfig::native_player());
    core.set_enabled(true, &ctx, &mut host);

    for (key, action) in [
        (KEY_PLAY_PAUSE, "playback.playPause"),
        (KEY_PLAY, "playback.play"),
        (KEY_PAUSE, "playback.pause"),
        (KEY_STOP, "playback.stop"),
        (KEY_NEXT, "playback.nextFile"),
        (KEY_PREVIOUS, "playback.previousFile"),
    ] {
        let command = player_core::media_session::model::COMMAND_TARGETS
            .iter()
            .find(|(_, media_key)| *media_key == key)
            .map(|(command, _)| *command)
            .expect("a media command");
        assert_eq!(host.enabled(command), Some(true), "{key}");
        core.run_media_key(key, &ctx, &mut host);
        assert_eq!(
            host.effects.last(),
            Some(&MediaEffect::TriggerAction {
                action_id: action.to_owned(),
            }),
            "{key}"
        );
    }
}

#[test]
fn the_all_policy_leaves_toggle_unbound_and_uses_the_all_actions() {
    let unpaused = Rc::new(Cell::new(true));
    let ctx = SharedContext::new(
        ContextData {
            cells: vec![cell("a", "A", "a.mp4"), cell("b", "B", "b.mp4")],
            any_unpaused: true,
            media_key_map: MediaKeyActionMap::with_defaults(MediaKeyTargetPolicy::All),
            ..ContextData::default()
        },
        unpaused.clone(),
    );
    let mut host = RecordingHost::default();
    host.set_player(
        unpaused,
        [
            ("playback.playAll".to_owned(), TriggerBehaviour::Play),
            ("playback.pauseAll".to_owned(), TriggerBehaviour::Pause),
        ]
        .into_iter()
        .collect(),
    );
    let mut core = MediaSessionCore::new(MediaSessionConfig::native_player());
    core.set_enabled(true, &ctx, &mut host);

    // Toggle is unbound, so upstream's fallback picks pause-all while playing.
    core.run_media_key(KEY_PLAY_PAUSE, &ctx, &mut host);
    assert_eq!(
        host.effects.last(),
        Some(&MediaEffect::TriggerAction {
            action_id: "playback.pauseAll".to_owned(),
        })
    );

    // And play-all while everything is paused.
    core.run_media_key(KEY_PLAY_PAUSE, &ctx, &mut host);
    assert_eq!(
        host.effects.last(),
        Some(&MediaEffect::TriggerAction {
            action_id: "playback.playAll".to_owned(),
        })
    );
}

#[test]
fn a_user_override_rebinds_and_a_null_override_clears_a_key() {
    let overrides = [
        (KEY_NEXT.to_owned(), Some("playback.seekForwardShort".to_owned())),
        (KEY_STOP.to_owned(), None),
    ]
    .into_iter()
    .collect();
    let map = MediaKeyActionMap::with_defaults(MediaKeyTargetPolicy::Active)
        .with_overrides(&overrides);
    let ctx = SharedContext::new(
        ContextData {
            cells: vec![cell("a", "A", "a.mp4")],
            any_unpaused: true,
            media_key_map: map,
            ..ContextData::default()
        },
        Rc::new(Cell::new(true)),
    );
    let mut core = MediaSessionCore::new(MediaSessionConfig::native_player());
    let mut host = RecordingHost::default();
    core.set_enabled(true, &ctx, &mut host);

    let state = core.media_state(&ctx).expect("a state");
    assert!(state.keys.contains(KEY_NEXT));
    assert!(!state.keys.contains(KEY_STOP), "a cleared key does nothing");
    assert!(state.keys.contains(KEY_PLAY_PAUSE));
}

#[test]
fn twenty_open_and_close_cycles_then_one_pause_presses_once() {
    let ctx = playing_context();
    let mut host = RecordingHost::default();
    let mut core = MediaSessionCore::new(MediaSessionConfig::native_player());

    for cycle in 0..20 {
        core.set_enabled(true, &ctx, &mut host);
        assert_eq!(host.system.active_target_count(), 6, "cycle {cycle}");
        core.set_enabled(false, &ctx, &mut host);
        assert_eq!(host.system.active_target_count(), 0, "cycle {cycle}");
    }

    core.set_enabled(true, &ctx, &mut host);
    let before = host.events.len();
    core.handle_remote_event(
        IncomingRemoteEvent::press(RemoteCommand::Pause),
        &ctx,
        &mut host,
    );

    let triggers: Vec<&str> = host.events[before..]
        .iter()
        .filter(|event| event.ev == "trigger")
        .filter_map(|event| event.action.as_deref())
        .collect();
    assert_eq!(triggers, ["playback.pause"], "one press, one action");

    // And the six targets are still exactly the six: no handler stacked.
    let defaults: BTreeSet<&str> = player_core::media_session::model::COMMAND_TARGETS
        .iter()
        .map(|(command, _)| *command)
        .collect();
    let live: BTreeSet<&str> = host.system.active_targets.keys().map(String::as_str).collect();
    assert_eq!(live, defaults);
}

#[test]
fn a_session_is_not_created_when_the_setting_is_off() {
    let ctx = playing_context();
    let mut host = RecordingHost::default();
    let mut core = MediaSessionCore::new(MediaSessionConfig::native_player());
    core.init(false, &ctx, &mut host);
    assert!(!core.is_session_active());
    assert!(host.events.is_empty());
    assert_eq!(host.requests(), 0);
}
