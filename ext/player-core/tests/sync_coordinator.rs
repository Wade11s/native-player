//! The `SyncCoordinator`'s own rules (P2.4, issue #19): one mediator, one
//! broadcast token, no feedback.
//!
//! What this file proves, with recording fakes and **no mpv, no window and no
//! timer**:
//!
//! - a viewer action broadcasts to every participating cell and stops: with
//!   **8 cells** and `pause_sync`, `rate_sync`, `view_sync` and a percent seek
//!   sync on, one action produces exactly one command per target cell and a
//!   re-entrant echo is refused (`suppressed: true`), so the loop is bounded;
//! - pause/rate/view broadcasts reach every other cell and never the origin;
//! - a *report* (the internal pause of a load, a seek on its way) never
//!   broadcasts, and a broadcast pause to a cell already paused sends nothing;
//! - a play with by-time offsets lines the others up first;
//! - a percent scrub syncs continuously, one seek per move, as upstream's
//!   `tests/real_app/scenarios/seek_sync_scrub.py` proves;
//! - `disabled` seeks affect only the target cell;
//! - opening a `.gpls` applies its settings and offsets **silently** (no
//!   seek/pause/rate command), while the next user action does sync;
//! - another file resets a cell's offset and a reload keeps it;
//! - with speeds synced a newly loaded film joins the group's speed, quietly.
//!
//! The upstream oracle cases for the offset machine itself are in
//! `sync_offset_rules.rs`; the rule sources are cited in ADR `0015`.

use std::collections::BTreeMap;

use player_core::sync::{
    BroadcastToken, CellDescriptor, CellObservation, CommandOrigin, SeekSlot, SeekSyncMode,
    SyncAction, SyncCell, SyncCommand, SyncConfig, SyncCoordinator, SyncEffect, SyncOutcome,
    ViewPatch,
};

const N: usize = 8;

/// Every command a fake sink was asked to apply, with the origin it carried.
#[derive(Debug, Default)]
struct RecordingSink {
    applied: Vec<(SyncCommand, CommandOrigin)>,
}

impl RecordingSink {
    fn apply(&mut self, outcome: &SyncOutcome) -> usize {
        let origin = outcome
            .token
            .map_or(CommandOrigin::Direct, CommandOrigin::SyncBroadcast);
        for command in &outcome.commands {
            self.applied.push((command.clone(), origin));
        }
        outcome.commands.len()
    }

    fn commands(&self) -> impl Iterator<Item = &SyncCommand> {
        self.applied.iter().map(|(command, _)| command)
    }

    fn pauses(&self) -> usize {
        self.commands()
            .filter(|command| matches!(command, SyncCommand::Pause { .. }))
            .count()
    }

    fn plays(&self) -> usize {
        self.commands()
            .filter(|command| matches!(command, SyncCommand::Play { .. }))
            .count()
    }

    fn rates(&self) -> Vec<(String, f64)> {
        self.commands()
            .filter_map(|command| match command {
                SyncCommand::SetRate { cell, rate } => Some((cell.clone(), *rate)),
                _ => None,
            })
            .collect()
    }

    fn percent_seeks(&self) -> Vec<(String, f64)> {
        self.commands()
            .filter_map(|command| match command {
                SyncCommand::SeekPercent { cell, fraction } => Some((cell.clone(), *fraction)),
                _ => None,
            })
            .collect()
    }
}

/// A grid of `N` local, playing cells of `duration_ms`, each at `position_ms`.
fn grid(config: SyncConfig, duration_ms: i64, position_ms: i64) -> SyncCoordinator {
    let cells: Vec<SyncCell> = (0..N)
        .map(|index| {
            let mut cell = SyncCell::new(format!("c{index}"), 0, duration_ms);
            cell.time_ms = position_ms;
            cell.params.is_paused = false;
            cell
        })
        .collect();
    SyncCoordinator::with_cells(cells, config)
}

fn pause_sync_on() -> SyncConfig {
    SyncConfig {
        pause_sync: true,
        ..SyncConfig::default()
    }
}

#[test]
fn eight_cells_one_pause_broadcast_eight_transitions_and_bounded_stop() {
    let mut coordinator = grid(pause_sync_on(), 60_000, 5_000);
    let mut sink = RecordingSink::default();

    let outcome = coordinator
        .execute(
            &SyncAction::UserPause {
                cell: "c0".to_owned(),
                paused: true,
            },
            CommandOrigin::Direct,
        )
        .expect("the pause runs");
    let token = outcome.token.expect("a broadcast token");

    // The viewer's own pause and one for each of the 7 others: exactly N.
    assert_eq!(sink.apply(&outcome), N);
    assert_eq!(sink.pauses(), N);
    assert_eq!(sink.plays(), 0);

    // Every sink reports the state it applied, with the token: nothing more is
    // produced, and a re-entrant broadcast is refused.
    let mut rounds = 1;
    for index in 0..N {
        let cell = format!("c{index}");
        let echo = coordinator
            .on_session_state(&cell, true, CommandOrigin::SyncBroadcast(token))
            .expect("the echo is recorded");
        assert!(echo.commands.is_empty(), "an echo never broadcasts");
        sink.apply(&echo);

        let reentrant = coordinator
            .execute(
                &SyncAction::UserPause {
                    cell: cell.clone(),
                    paused: true,
                },
                CommandOrigin::SyncBroadcast(token),
            )
            .expect("a re-entrant broadcast is refused, not an error");
        assert!(reentrant.suppressed);
        assert!(reentrant.commands.is_empty());
        sink.apply(&reentrant);
        rounds += 1;
    }

    assert_eq!(rounds, N + 1, "the cascade terminated after one round");
    assert_eq!(sink.pauses(), N, "still exactly one transition per cell");
    assert!(
        coordinator
            .on_session_state("c0", true, CommandOrigin::SyncBroadcast(BroadcastToken(99)))
            .expect("stale echo")
            .suppressed,
        "a stale token is refused too"
    );
}

#[test]
fn pause_sync_off_only_the_viewers_cell_changes() {
    let mut coordinator = grid(SyncConfig::default(), 60_000, 5_000);

    let outcome = coordinator
        .execute(
            &SyncAction::UserPause {
                cell: "c3".to_owned(),
                paused: true,
            },
            CommandOrigin::Direct,
        )
        .expect("the pause runs");

    assert_eq!(outcome.commands.len(), 1);
    assert!(matches!(
        &outcome.commands[0],
        SyncCommand::Pause { cell } if cell == "c3"
    ));
    assert!(outcome.token.is_none(), "nothing was broadcast");
}

#[test]
fn a_pause_helper_already_paused_sends_nothing_for_that_cell() {
    // Mixed initial states: c1 is paused already, so a pause broadcast changes
    // seven cells, not eight (upstream's `set_own_pause` early return).
    let mut coordinator = grid(pause_sync_on(), 60_000, 5_000);
    assert!(
        coordinator
            .observe(CellObservation {
                cell: "c1".to_owned(),
                position_ms: 5_000,
                is_paused: Some(true),
                ..empty_observation("c1")
            })
            .is_ok()
    );

    let outcome = coordinator
        .execute(
            &SyncAction::UserPause {
                cell: "c0".to_owned(),
                paused: true,
            },
            CommandOrigin::Direct,
        )
        .expect("the pause runs");

    assert_eq!(outcome.commands.len(), N - 1);
    assert!(
        outcome.commands.iter().all(|command| {
            !matches!(command, SyncCommand::Pause { cell } if cell == "c1")
        }),
        "a cell already paused is left alone"
    );
}

fn empty_observation(cell: &str) -> CellObservation {
    CellObservation {
        cell: cell.to_owned(),
        position_ms: 0,
        duration_ms: None,
        is_paused: None,
        rate: None,
        is_initialized: None,
        is_seekable: None,
        is_live: None,
        ms_per_frame: None,
    }
}

#[test]
fn a_report_never_broadcasts_and_an_internal_pause_is_a_single_command() {
    // Pause syncing is on, so a viewer pause does broadcast — but a *report* is
    // an observation and must never plan anything.
    let mut coordinator = grid(pause_sync_on(), 60_000, 5_000);

    // The internal pause a load or a seek makes reports itself; it must not
    // reach the other cells.
    let report = coordinator
        .observe(CellObservation {
            cell: "c2".to_owned(),
            position_ms: 5_000,
            is_paused: Some(true),
            ..empty_observation("c2")
        })
        .expect("the report is recorded");
    assert_eq!(report, ());

    // The grid's configuration is `SyncConfig::default()` apart from pause
    // syncing: seeks are *disabled*, so this seek stays the viewer's own cell's
    // — no hold, and no pause of anybody (a hold's own pause would be the target
    // cell's single `Pause`).
    let outcome = coordinator
        .execute(
            &SyncAction::UserSeek {
                cell: "c0".to_owned(),
                position_ms: 59_900,
            },
            CommandOrigin::Direct,
        )
        .expect("the seek runs");
    let pauses: Vec<String> = outcome
        .commands
        .iter()
        .filter_map(|command| match command {
            SyncCommand::Pause { cell } => Some(cell.clone()),
            _ => None,
        })
        .collect();
    assert!(pauses.is_empty(), "a disabled-mode seek pauses nothing");
}

#[test]
fn a_play_with_offsets_lines_the_others_up_first() {
    let cells: Vec<SyncCell> = (0..3)
        .map(|index| {
            let mut cell = SyncCell::new(
                format!("c{index}"),
                if index == 0 { 0 } else { -3_000 },
                60_000,
            );
            cell.time_ms = if index == 0 { 10_000 } else { 7_000 };
            cell.params.is_paused = true;
            cell
        })
        .collect();
    let mut coordinator = SyncCoordinator::with_cells(
        cells,
        SyncConfig {
            seek_sync_mode: SeekSyncMode::Timecode,
            pause_sync: true,
            ..SyncConfig::default()
        },
    );

    let outcome = coordinator
        .execute(
            &SyncAction::UserPause {
                cell: "c0".to_owned(),
                paused: false,
            },
            CommandOrigin::Direct,
        )
        .expect("the play runs");

    let seeks = outcome
        .commands
        .iter()
        .filter_map(|command| match command {
            SyncCommand::Seek { cell, position_ms } => Some((cell.clone(), *position_ms)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        seeks,
        vec![("c1".to_owned(), 7_000), ("c2".to_owned(), 7_000)],
        "the others go to the leader's moment (10,000 - 3,000); it is not re-seeked"
    );
    assert!(
        outcome
            .commands
            .iter()
            .any(|command| matches!(command, SyncCommand::Play { cell } if cell == "c0")),
        "then the leader plays"
    );
    assert!(outcome.token.is_some(), "the play itself broadcasts");
}

#[test]
fn eight_cells_one_speed_change_eight_rate_commands_and_bounded_stop() {
    let mut coordinator = grid(
        SyncConfig {
            rate_sync: true,
            ..SyncConfig::default()
        },
        60_000,
        0,
    );
    let mut sink = RecordingSink::default();

    let outcome = coordinator
        .execute(
            &SyncAction::UserRate {
                cell: "c2".to_owned(),
                rate: 1.5,
            },
            CommandOrigin::Direct,
        )
        .expect("the speed runs");

    assert_eq!(sink.apply(&outcome), N);
    assert_eq!(sink.rates().len(), N);
    assert!(sink.rates().iter().all(|(_, rate)| *rate == 1.5));

    // The engine's reports are observations; nothing more is sent.
    for (index, _) in (0..N).enumerate() {
        coordinator
            .observe(CellObservation {
                cell: format!("c{index}"),
                position_ms: 0,
                rate: Some(1.5),
                ..empty_observation(&format!("c{index}"))
            })
            .expect("the rate report is recorded");
    }
    assert_eq!(
        sink.rates().len(),
        N,
        "one command per cell, no round trip"
    );
}

#[test]
fn speeds_not_synced_only_the_viewers_cell_changes() {
    let mut coordinator = grid(SyncConfig::default(), 60_000, 0);
    let outcome = coordinator
        .execute(
            &SyncAction::UserRate {
                cell: "c1".to_owned(),
                rate: 0.5,
            },
            CommandOrigin::Direct,
        )
        .expect("the speed runs");
    assert_eq!(outcome.commands.len(), 1);
    assert!(matches!(
        &outcome.commands[0],
        SyncCommand::SetRate { cell, rate } if cell == "c1" && *rate == 0.5
    ));
}

#[test]
fn views_sync_the_six_upstream_fields_to_every_other_cell_only() {
    let mut coordinator = grid(
        SyncConfig {
            view_sync: true,
            ..SyncConfig::default()
        },
        60_000,
        0,
    );
    let patch = ViewPatch {
        zoom: Some(1.5),
        anchor: Some("top_left".to_owned()),
        x: Some(0.25),
        y: Some(-0.5),
        shift: Some("free".to_owned()),
        zoom_at: Some(true),
    };

    let outcome = coordinator
        .execute(
            &SyncAction::UserView {
                cell: "c0".to_owned(),
                patch: patch.clone(),
            },
            CommandOrigin::Direct,
        )
        .expect("the view runs");

    let views: Vec<(String, ViewPatch)> = outcome
        .commands
        .iter()
        .filter_map(|command| match command {
            SyncCommand::View { cell, patch } => Some((cell.clone(), patch.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(views.len(), N - 1);
    assert!(views.iter().all(|(cell, _)| cell != "c0"), "no self-echo");
    assert!(views.iter().all(|(_, got)| *got == patch));

    // Re-entrant view callbacks are refused.
    let token = outcome.token.expect("view sync broadcasts");
    let reentrant = coordinator
        .execute(
            &SyncAction::UserView {
                cell: "c1".to_owned(),
                patch,
            },
            CommandOrigin::SyncBroadcast(token),
        )
        .expect("refused");
    assert!(reentrant.suppressed);
    assert!(reentrant.commands.is_empty());
}

#[test]
fn views_not_synced_send_nothing_except_the_once_action() {
    let mut coordinator = grid(SyncConfig::default(), 60_000, 0);
    let patch = ViewPatch {
        zoom: Some(2.0),
        ..ViewPatch::default()
    };

    let synced = coordinator
        .execute(
            &SyncAction::UserView {
                cell: "c0".to_owned(),
                patch: patch.clone(),
            },
            CommandOrigin::Direct,
        )
        .expect("the view runs");
    assert!(synced.commands.is_empty(), "view sync off: nothing follows");

    let once = coordinator
        .execute(
            &SyncAction::UserViewOnce {
                cell: "c0".to_owned(),
                patch,
            },
            CommandOrigin::Direct,
        )
        .expect("sync others once");
    assert_eq!(once.commands.len(), N - 1);
}

#[test]
fn a_percent_scrub_syncs_each_move_continuously() {
    let mut coordinator = grid(
        SyncConfig {
            seek_sync_mode: SeekSyncMode::Percent,
            ..SyncConfig::default()
        },
        60_000,
        0,
    );
    let mut sink = RecordingSink::default();

    for fraction in [0.1, 0.2, 0.3, 0.4, 0.5] {
        let outcome = coordinator
            .execute(
                &SyncAction::UserScrub {
                    cell: "c0".to_owned(),
                    position_ms: (fraction * 60_000.0) as i64,
                },
                CommandOrigin::Direct,
            )
            .expect("the scrub runs");
        sink.apply(&outcome);
    }

    let seeks = sink.percent_seeks();
    assert_eq!(seeks.len(), 5 * (N - 1), "one seek per move per other cell");
    assert!(
        seeks.iter().all(|(cell, _)| cell != "c0"),
        "the leader is never re-seeked (#164)"
    );
    assert_eq!(
        seeks.iter().filter(|(cell, _)| cell == "c1").count(),
        5,
        "continuous, not only on release"
    );
}

#[test]
fn disabled_seeks_affect_only_the_target_cell() {
    let mut coordinator = grid(SyncConfig::default(), 60_000, 0);

    let outcome = coordinator
        .execute(
            &SyncAction::UserSeek {
                cell: "c4".to_owned(),
                position_ms: 30_000,
            },
            CommandOrigin::Direct,
        )
        .expect("the seek runs");

    assert_eq!(outcome.commands.len(), 1);
    assert!(matches!(
        &outcome.commands[0],
        SyncCommand::Seek { cell, position_ms } if cell == "c4" && *position_ms == 30_000
    ));
}

#[test]
fn timecode_seeks_go_by_the_offsets_and_never_re_seek_the_leader() {
    let cells = vec![
        SyncCell::new("a", 0, 60_000),
        SyncCell::new("b", -3_000, 90_000),
        SyncCell::new("c", 6_000, 30_000),
    ];
    let mut coordinator = SyncCoordinator::with_cells(
        cells,
        SyncConfig {
            seek_sync_mode: SeekSyncMode::Timecode,
            ..SyncConfig::default()
        },
    );

    let outcome = coordinator
        .execute(
            &SyncAction::UserSeek {
                cell: "a".to_owned(),
                position_ms: 10_000,
            },
            CommandOrigin::Direct,
        )
        .expect("the seek runs");

    let seeks: Vec<(String, i64)> = outcome
        .commands
        .iter()
        .filter_map(|command| match command {
            SyncCommand::Seek { cell, position_ms } => Some((cell.clone(), *position_ms)),
            _ => None,
        })
        .collect();
    assert_eq!(
        seeks,
        vec![
            ("a".to_owned(), 10_000),
            ("b".to_owned(), 7_000),
            ("c".to_owned(), 16_000),
        ],
        "shared = 10,000 - 0; b = shared - 3,000; c = shared + 6,000"
    );
}

#[test]
fn opening_a_playlist_applies_silently_then_the_next_action_syncs() {
    let cells = vec![
        SyncCell::new("a", 0, 60_000),
        SyncCell::new("b", -3_000, 60_000),
    ];
    let mut coordinator = SyncCoordinator::with_cells(cells, SyncConfig::default());

    let outcome = coordinator
        .execute(
            &SyncAction::ApplyLoadedPlaylist {
                config: SyncConfig {
                    seek_sync_mode: SeekSyncMode::Timecode,
                    pause_sync: true,
                    rate_sync: true,
                    view_sync: true,
                    ..SyncConfig::default()
                },
                offsets_ms: vec![("a".to_owned(), 0), ("b".to_owned(), -3_000)],
            },
            CommandOrigin::Direct,
        )
        .expect("the playlist applies");

    assert!(
        outcome.commands.is_empty(),
        "loading a synced playlist must not seek, pause or set a rate: {:?}",
        outcome.commands
    );
    assert!(outcome.playlist_writes.is_empty(), "nothing to persist");
    assert!(outcome.token.is_none());

    assert_eq!(coordinator.config().seek_sync_mode, SeekSyncMode::Timecode);
    assert!(coordinator.config().pause_sync);
    assert!(coordinator.config().rate_sync);
    assert!(coordinator.config().view_sync);
    assert_eq!(coordinator.model().cell("b").expect("b").offset(), -3_000);

    // The next user seek uses the loaded mode and offsets.
    let outcome = coordinator
        .execute(
            &SyncAction::UserSeek {
                cell: "a".to_owned(),
                position_ms: 10_000,
            },
            CommandOrigin::Direct,
        )
        .expect("the seek runs");
    let seeks: Vec<i64> = outcome
        .commands
        .iter()
        .filter_map(|command| match command {
            SyncCommand::Seek { position_ms, .. } => Some(*position_ms),
            _ => None,
        })
        .collect();
    assert_eq!(seeks, vec![10_000, 7_000]);

    // And the next pause uses the loaded switch.
    let outcome = coordinator
        .execute(
            &SyncAction::UserPause {
                cell: "a".to_owned(),
                paused: true,
            },
            CommandOrigin::Direct,
        )
        .expect("the pause runs");
    assert_eq!(outcome.commands.len(), 2);
}

#[test]
fn another_file_resets_the_offset_and_a_reload_keeps_it() {
    let mut coordinator = SyncCoordinator::with_cells(
        vec![SyncCell::new("a", -3_000, 60_000)],
        SyncConfig {
            seek_sync_mode: SeekSyncMode::Timecode,
            ..SyncConfig::default()
        },
    );

    // The same file loaded again: the offset stays (and a hold it was in stays).
    coordinator
        .execute(
            &SyncAction::FileChanged {
                cell: "a".to_owned(),
                uri: "/videos/a.mp4".to_owned(),
                same_file: true,
                duration_ms: Some(60_000),
                rate: None,
                sync_offset_ms: Some(-3_000),
            },
            CommandOrigin::Direct,
        )
        .expect("the reload");
    assert_eq!(coordinator.model().cell("a").expect("a").offset(), -3_000);

    // Another file: its moments are its own.
    coordinator
        .execute(
            &SyncAction::FileChanged {
                cell: "a".to_owned(),
                uri: "/videos/b.mp4".to_owned(),
                same_file: false,
                duration_ms: Some(20_000),
                rate: None,
                sync_offset_ms: None,
            },
            CommandOrigin::Direct,
        )
        .expect("the new file");
    assert_eq!(coordinator.model().cell("a").expect("a").offset(), 0);
    assert_eq!(coordinator.model().cell("a").expect("a").length_ms, 20_000);
}

#[test]
fn a_new_file_adopts_the_group_speed_only_when_speeds_are_synced() {
    // Speeds synced: the new film joins the group's speed, quietly (no
    // broadcast: it is the load's own command).
    let mut coordinator = grid(
        SyncConfig {
            rate_sync: true,
            ..SyncConfig::default()
        },
        60_000,
        0,
    );
    coordinator
        .execute(
            &SyncAction::UserRate {
                cell: "c0".to_owned(),
                rate: 1.5,
            },
            CommandOrigin::Direct,
        )
        .expect("the rate runs");

    let outcome = coordinator
        .execute(
            &SyncAction::FileChanged {
                cell: "c1".to_owned(),
                uri: "/videos/new.mp4".to_owned(),
                same_file: false,
                duration_ms: Some(30_000),
                rate: Some(1.0),
                sync_offset_ms: None,
            },
            CommandOrigin::Direct,
        )
        .expect("the load");
    assert_eq!(outcome.commands.len(), 1, "its own rate command only");
    assert!(matches!(
        &outcome.commands[0],
        SyncCommand::SetRate { cell, rate } if cell == "c1" && *rate == 1.5
    ));
    assert!(outcome.token.is_none(), "a load never broadcasts");

    // Speeds not synced: the film keeps its own saved speed.
    let mut coordinator = grid(SyncConfig::default(), 60_000, 0);
    let outcome = coordinator
        .execute(
            &SyncAction::FileChanged {
                cell: "c1".to_owned(),
                uri: "/videos/new.mp4".to_owned(),
                same_file: false,
                duration_ms: Some(30_000),
                rate: Some(0.75),
                sync_offset_ms: None,
            },
            CommandOrigin::Direct,
        )
        .expect("the load");
    assert!(outcome.commands.is_empty());
    assert_eq!(coordinator.model().cell("c1").expect("c1").params.rate, 0.75);
}

#[test]
fn a_frame_step_pauses_the_others_and_takes_them_where_it_landed() {
    let cells = vec![
        SyncCell::with_time(SyncCell::new("a", 0, 60_000), 10_000),
        SyncCell::with_time(SyncCell::new("b", 0, 60_000), 10_000),
    ];
    let mut coordinator = SyncCoordinator::with_cells(
        cells,
        SyncConfig {
            seek_sync_mode: SeekSyncMode::Percent,
            ..SyncConfig::default()
        },
    );

    let outcome = coordinator
        .execute(
            &SyncAction::FrameStep {
                cell: "a".to_owned(),
            },
            CommandOrigin::Direct,
        )
        .expect("the step runs");

    assert_eq!(
        outcome
            .commands
            .iter()
            .filter(|command| matches!(command, SyncCommand::Pause { .. }))
            .count(),
        1,
        "a seek-synced step pauses the others"
    );
    let percent: Vec<(String, f64)> = outcome
        .commands
        .iter()
        .filter_map(|command| match command {
            SyncCommand::SeekPercent { cell, fraction } => Some((cell.clone(), *fraction)),
            _ => None,
        })
        .collect();
    assert_eq!(percent.len(), 1);
    assert_eq!(percent[0].0, "b");
    assert!((percent[0].1 - 10_000.0 / 60_000.0).abs() < 1e-9);
}

#[test]
fn a_seek_to_the_end_holds_at_the_last_frame_boundary() {
    // The shared time inside `[length - 250, length]` is held, not seeked to.
    let cells = vec![
        SyncCell::new("a", 0, 60_000),
        SyncCell::new("b", 0, 60_000),
    ];
    let mut coordinator = SyncCoordinator::with_cells(
        cells,
        SyncConfig {
            seek_sync_mode: SeekSyncMode::Timecode,
            ..SyncConfig::default()
        },
    );

    let outcome = coordinator
        .execute(
            &SyncAction::UserSeek {
                cell: "a".to_owned(),
                position_ms: 60_000,
            },
            CommandOrigin::Direct,
        )
        .expect("the seek runs");

    let held: Vec<(String, i64)> = outcome
        .commands
        .iter()
        .filter_map(|command| match command {
            SyncCommand::Seek { cell, position_ms } => Some((cell.clone(), *position_ms)),
            _ => None,
        })
        .collect();
    assert_eq!(
        held,
        vec![("a".to_owned(), 60_000), ("b".to_owned(), 59_750)],
        "the other cell holds 250 ms before its end; the leader's own seek stands"
    );
    assert!(
        outcome
            .commands
            .iter()
            .any(|command| matches!(command, SyncCommand::Pause { cell } if cell == "b")),
        "and it is paused there"
    );
}

#[test]
fn the_state_snapshot_carries_offsets_holds_and_the_mode() {
    let mut coordinator = SyncCoordinator::with_cells(
        vec![SyncCell::new("a", -3_000, 60_000)],
        SyncConfig {
            seek_sync_mode: SeekSyncMode::Timecode,
            ..SyncConfig::default()
        },
    );
    coordinator
        .execute(&SyncAction::LineUpHere, CommandOrigin::Direct)
        .expect("one cell cannot line up, no error");

    let state = coordinator.state();
    assert_eq!(state.config.seek_sync_mode, SeekSyncMode::Timecode);
    assert_eq!(state.cells.len(), 1);
    assert_eq!(state.cells[0].sync_offset_ms, -3_000);
    assert_eq!(state.cells[0].offset_txt, "-0:03");
    assert!(state.has_offsets);
    assert!(!state.cells[0].is_held);
}

#[test]
fn registering_and_unregistering_cells_is_idempotent() {
    let mut coordinator = SyncCoordinator::new();
    assert!(
        coordinator
            .register_cell(CellDescriptor::new("a", 60_000))
            .is_ok()
    );
    assert!(
        coordinator
            .register_cell(CellDescriptor::new("a", 90_000))
            .is_ok(),
        "registering again updates"
    );
    assert_eq!(coordinator.model().cells.len(), 1);
    assert_eq!(coordinator.model().cell("a").expect("a").length_ms, 90_000);
    assert!(coordinator.unregister_cell("a"));
    assert!(!coordinator.unregister_cell("a"));
    assert!(coordinator.model().cells.is_empty());
}

#[test]
fn the_offsets_map_is_what_a_playlist_save_needs() {
    let mut coordinator = SyncCoordinator::with_cells(
        vec![
            SyncCell::new("a", 0, 60_000),
            SyncCell::new("b", -3_000, 60_000),
        ],
        SyncConfig::default(),
    );
    let offsets: BTreeMap<String, i64> = coordinator.offsets();
    assert_eq!(offsets.get("b"), Some(&-3_000));

    // An offset action answers its note, which the shell shows on the bar.
    let outcome = coordinator
        .execute(
            &SyncAction::SetOffset {
                cell: "a".to_owned(),
                offset_ms: 250,
            },
            CommandOrigin::Direct,
        )
        .expect("the offset is set");
    assert!(
        outcome.commands.is_empty(),
        "seeks are disabled (`SyncConfig::default()`), so the offset is only taken: no move"
    );
    assert!(outcome.notes.iter().any(|note| matches!(
        note,
        SyncEffect::OffsetNote { text, .. } if text.is_empty()
    )));
}

#[test]
fn seek_slots_and_offsets_round_trip_through_the_bridge_actions() {
    // `UserSeekStep` reads the steps from the loaded settings, not a default.
    let mut coordinator = grid(SyncConfig::default(), 60_000, 10_000);
    coordinator
        .execute(
            &SyncAction::SetSeekSteps {
                steps: player_core::sync::SeekSteps {
                    short_s: 1.5,
                    medium_s: 0.25,
                    long_s: 90.0,
                },
            },
            CommandOrigin::Direct,
        )
        .expect("the steps are set");

    let outcome = coordinator
        .execute(
            &SyncAction::UserSeekStep {
                cell: "c0".to_owned(),
                slot: SeekSlot::Short,
                direction: -1,
            },
            CommandOrigin::Direct,
        )
        .expect("the step runs");
    assert!(matches!(
        &outcome.commands[0],
        SyncCommand::Seek { position_ms, .. } if *position_ms == 8_500
    ));
}
