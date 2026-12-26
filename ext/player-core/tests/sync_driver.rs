//! The continuous-clock drivers of P2.4 (issue #19): `follow_clock`, `tick` and
//! `note_end_reached` at the coordinator.
//!
//! The rules themselves are ports (`src/sync/control.rs` =
//! `widgets/video_block_sync.py`, `src/sync/manager.rs` =
//! `VideoBlocksManager`); what is proved here is that upstream's **continuous**
//! half is actually **driven**, deterministically, with `now_ms` injected:
//!
//! - `VideoBlocksManager.follow_clock` (`player/managers/video_blocks.py:781-810`)
//!   runs upstream's pass in upstream's order — `clock.sync.note_own_time` first
//!   and unconditionally, then the early returns, then held cells
//!   (`vb.sync.follow_clock`) and the catch-up measurement (`vb.sync.note_clock`);
//! - the three `QTimer`s of `SyncControl` (`_start_timer`, `_hold_timer`, and the
//!   catch-up's 0 ms single shot) fire from `SyncCoordinator::tick`, which is the
//!   shell's timer with the clock handed in;
//! - `hold_at_end` (`video_block_sync.py:288-330`) is reached from the loop-wrap /
//!   end-of-file seam (`video_block.py:1956,2013`).
//!
//! Every number below is derived from upstream's own formulas, cited inline. No
//! session, no mpv, no wall clock, no timer: `cargo test` alone proves it.

use player_core::sync::{
    CellObservation, CommandOrigin, SeekSyncMode, SyncAction, SyncCell, SyncCommand, SyncConfig,
    SyncCoordinator, SyncEffect, SyncHold, SyncOutcome,
};

/// Two cells: `c0` a 60 s clock at offset 0, `c1` the follower at `offset_ms` in
/// a `follower_length_ms` file, both playing, seeks synced by `mode`.
fn grid(follower_offset_ms: i64, follower_length_ms: i64, mode: SeekSyncMode) -> SyncCoordinator {
    SyncCoordinator::with_cells(
        vec![
            SyncCell::new("c0", 0, 60_000),
            SyncCell::new("c1", follower_offset_ms, follower_length_ms),
        ],
        SyncConfig {
            seek_sync_mode: mode,
            ..SyncConfig::default()
        },
    )
}

fn seeks(outcome: &SyncOutcome) -> Vec<(String, i64)> {
    outcome
        .commands
        .iter()
        .filter_map(|command| match command {
            SyncCommand::Seek { cell, position_ms } => Some((cell.clone(), *position_ms)),
            _ => None,
        })
        .collect()
}

fn plays(outcome: &SyncOutcome) -> Vec<(String, bool)> {
    outcome
        .commands
        .iter()
        .filter_map(|command| match command {
            SyncCommand::Play { cell } => Some((cell.clone(), false)),
            SyncCommand::Pause { cell } => Some((cell.clone(), true)),
            _ => None,
        })
        .collect()
}

fn infos(outcome: &SyncOutcome) -> Vec<String> {
    outcome
        .notes
        .iter()
        .filter_map(|note| match note {
            SyncEffect::Info { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn observe(coordinator: &mut SyncCoordinator, cell: &str, position_ms: i64) {
    coordinator
        .observe(CellObservation {
            cell: cell.to_owned(),
            position_ms,
            duration_ms: None,
            is_paused: None,
            rate: None,
            is_initialized: None,
            is_seekable: None,
            is_live: None,
            ms_per_frame: None,
        })
        .expect("the cell is registered");
}

/// One clock report and two of the follower's, which is `CATCH_UP_REPORTS = 2`
/// reports out of step by 950 and 1900 ms in every round: the arithmetic below
/// is upstream's, round after round.
fn run_catch_up_round(coordinator: &mut SyncCoordinator, samples: [(&str, i64, i64); 4]) {
    for (cell, time_ms, now_ms) in samples {
        coordinator
            .follow_clock(cell, time_ms, now_ms)
            .expect("the pass runs");
    }
}

#[test]
fn a_held_cell_waiting_before_its_start_goes_back_in_when_the_clock_reaches_it() {
    let mut coordinator = grid(-3_000, 60_000, SeekSyncMode::Timecode);

    // The leader's seek to 1000 puts `c1` at shared 1000 + (-3000) = -2000: out
    // of its file, so it waits on its first frame (`go_to`'s WAITING branch).
    let held = coordinator
        .execute(
            &SyncAction::UserSeek {
                cell: "c0".to_owned(),
                position_ms: 1_000,
            },
            CommandOrigin::Direct,
        )
        .expect("the seek runs");

    let follower = coordinator.model().cell("c1").expect("c1 is registered");
    assert_eq!(follower.hold, Some(SyncHold::Waiting));
    assert_eq!(follower.time_ms, 0, "on its first frame");
    assert!(follower.params.is_paused, "held means paused");
    assert!(!follower.is_paused_after(), "it was playing when held");
    assert_eq!(infos(&held), vec!["Starts in 0:02".to_owned()]);
    assert_eq!(
        seeks(&held),
        vec![("c0".to_owned(), 1_000), ("c1".to_owned(), 0)]
    );

    // Now the leader reports 5000 of its own time: the shared time is in `c1`'s
    // file (5000 - 3000 = 2000), so it goes back in — playing again, because it
    // was playing when it was held (`let_go`).
    let followed = coordinator
        .follow_clock("c0", 5_000, 1_000)
        .expect("the pass runs");

    let follower = coordinator.model().cell("c1").expect("c1 is registered");
    assert_eq!(follower.hold, None, "let go of the hold");
    assert!(!follower.params.is_paused, "playing again");
    assert_eq!(
        follower.time_ms, 2_000,
        "5000 shared less its own 3000 offset"
    );
    assert_eq!(plays(&followed), vec![("c1".to_owned(), false)]);
    assert_eq!(seeks(&followed), vec![("c1".to_owned(), 2_000)]);
    assert!(
        follower.is_catching_up(),
        "just put into the shared time: measured for a catch-up"
    );
}

#[test]
fn a_held_cell_at_its_end_stays_held_while_the_clock_is_still_past_it() {
    let mut coordinator = grid(0, 10_000, SeekSyncMode::Timecode);

    // `c1` is a 10 s cell, so a shared 20 s is past its end: held on its last
    // frame, `END_HOLD_MS = 250` before the end.
    let held = coordinator
        .execute(
            &SyncAction::UserSeek {
                cell: "c0".to_owned(),
                position_ms: 20_000,
            },
            CommandOrigin::Direct,
        )
        .expect("the seek runs");

    let follower = coordinator.model().cell("c1").expect("c1 is registered");
    assert_eq!(follower.hold, Some(SyncHold::Ended));
    assert_eq!(follower.time_ms, 9_750);
    assert_eq!(infos(&held), vec!["Ended".to_owned()]);
    assert_eq!(
        seeks(&held),
        vec![("c0".to_owned(), 20_000), ("c1".to_owned(), 9_750)]
    );

    // A clock still past its end: it says "Ended" again and stays held
    // (`follow_clock`'s ENDED branch's else).
    let followed = coordinator
        .follow_clock("c0", 30_000, 1_000)
        .expect("the pass runs");
    let follower = coordinator.model().cell("c1").expect("c1 is registered");
    assert_eq!(follower.hold, Some(SyncHold::Ended), "still held");
    assert!(
        seeks(&followed).is_empty(),
        "no seek: it is still past its end"
    );
    assert_eq!(infos(&followed), vec!["Ended".to_owned()]);
}

#[test]
fn a_held_cell_at_its_end_goes_back_in_when_a_looping_leader_wraps() {
    let mut coordinator = grid(0, 10_000, SeekSyncMode::Timecode);

    coordinator
        .execute(
            &SyncAction::UserSeek {
                cell: "c0".to_owned(),
                position_ms: 20_000,
            },
            CommandOrigin::Direct,
        )
        .expect("the seek runs");
    assert_eq!(
        coordinator.model().cell("c1").expect("c1").hold,
        Some(SyncHold::Ended)
    );

    // The leader's loop (issue #16) wraps it back to 1000: the shared time is in
    // `c1`'s file again, so it goes back in rather than staying at its end.
    let followed = coordinator
        .follow_clock("c0", 1_000, 2_000)
        .expect("the pass runs");

    let follower = coordinator.model().cell("c1").expect("c1 is registered");
    assert_eq!(follower.hold, None);
    assert_eq!(follower.time_ms, 1_000);
    assert_eq!(seeks(&followed), vec![("c1".to_owned(), 1_000)]);
    assert_eq!(plays(&followed), vec![("c1".to_owned(), false)]);
}

#[test]
fn the_timed_start_counts_down_and_fires_at_its_exact_millisecond() {
    let mut coordinator = grid(-3_000, 60_000, SeekSyncMode::Timecode);

    coordinator
        .execute(
            &SyncAction::UserSeek {
                cell: "c0".to_owned(),
                position_ms: 1_000,
            },
            CommandOrigin::Direct,
        )
        .expect("the seek runs");

    // Shared 2500 + (-3000) = -500: half a second before its start, which is
    // inside `START_REACH_MS = 600`, so the start is **timed**:
    // `_start_timer.start(math.ceil(left_ms / rate))` = ceil(500 / 1) = 500 ms.
    let counted = coordinator
        .follow_clock("c0", 2_500, 1_000)
        .expect("the pass runs");
    assert_eq!(infos(&counted), vec!["Starts in 0:01".to_owned()]);

    let follower = coordinator.model().cell("c1").expect("c1 is registered");
    assert_eq!(follower.hold, Some(SyncHold::Waiting));
    assert_eq!(
        follower.start_timer_due_ms,
        Some(1_500),
        "1000 ms now, plus ceil(500 / 1)"
    );
    assert_eq!(follower.clock.as_deref(), Some("c0"));

    // A tick before the boundary does nothing at all.
    let early = coordinator.tick(1_499);
    assert!(early.commands.is_empty(), "not due yet");
    assert!(early.notes.is_empty());
    assert_eq!(
        coordinator.model().cell("c1").expect("c1").hold,
        Some(SyncHold::Waiting)
    );

    // At the boundary `_start_on_time` runs `go_to(-offset)`: shared 3000, so
    // its own 3000 + (-3000) = 0.
    let fired = coordinator.tick(1_500);
    let follower = coordinator.model().cell("c1").expect("c1 is registered");
    assert_eq!(follower.hold, None, "started");
    assert_eq!(follower.time_ms, 0);
    assert_eq!(follower.start_timer_due_ms, None, "a single shot");
    assert_eq!(plays(&fired), vec![("c1".to_owned(), false)]);
    assert_eq!(seeks(&fired), vec![("c1".to_owned(), 0)]);
}

#[test]
fn the_reporting_cells_own_time_is_noted_before_the_pass_returns() {
    // `VideoBlocksManager.follow_clock`'s first line is
    // `clock.sync.note_own_time(time_ms)`, **before** the early return: the
    // reporting cell's own catch-up is measured even when nothing else is
    // followed. Proving it means a catch-up must happen in `disabled` mode.
    let mut coordinator = grid(0, 60_000, SeekSyncMode::Timecode);

    // A timecode seek puts `c0` into the shared time, which starts its
    // catch-up window (`go_to` → `_catch_up_from_here`).
    coordinator
        .execute(
            &SyncAction::UserSeek {
                cell: "c1".to_owned(),
                position_ms: 1_000,
            },
            CommandOrigin::Direct,
        )
        .expect("the seek runs");
    assert!(coordinator.model().cell("c0").expect("c0").is_catching_up());

    // The clock says where the shared time is, for `c0` to be measured against
    // (`vb.sync.note_clock`).
    coordinator
        .follow_clock("c1", 1_000, 0)
        .expect("the pass runs");

    // Seeks are no longer synced by the time: the pass still notes `c0`'s own
    // time, and so still measures it.
    coordinator
        .execute(
            &SyncAction::SetSeekSyncMode {
                mode: SeekSyncMode::Disabled,
            },
            CommandOrigin::Direct,
        )
        .expect("the mode is set");

    coordinator
        .follow_clock("c0", 2_000, 100)
        .expect("the pass runs");
    coordinator
        .follow_clock("c0", 3_000, 200)
        .expect("the pass runs");

    // Shared now = 1000 + (200 - 0) ms, so the reports are 1800 and 2700 ms out
    // of step; their median 2250 ms is the gap. Nothing has been learned about a
    // seek yet, so the aim is `min(-2250, CATCH_UP_GUESS_MAX_MS = 500)` raised to
    // `CATCH_UP_MS = 150`, and the target is the shared time then (1300) + 150.
    let caught = coordinator
        .follow_clock("c0", 4_000, 300)
        .expect("the pass runs");
    assert!(
        caught.commands.is_empty(),
        "the catch-up's seek waits for the report to be done with"
    );
    let c0 = coordinator.model().cell("c0").expect("c0");
    assert_eq!(c0.catch_up_timer_due_ms, Some(300));
    assert_eq!(c0.catch_up_target_ms(), Some(1_450));

    let seeked = coordinator.tick(300);
    assert_eq!(seeks(&seeked), vec![("c0".to_owned(), 1_450)]);
    assert_eq!(
        coordinator.config().seek_sync_mode,
        SeekSyncMode::Disabled,
        "disabled mode: the pass followed nobody, but the reporter was measured"
    );
}

#[test]
fn a_late_follower_is_caught_up_where_the_time_is_by_the_time_it_lands() {
    // From upstream's `note_own_time`: the last two reports are out of step by
    // 950 and 1900 ms, so their median 1425 ms is the gap; nothing has been
    // learned about a seek yet, so the aim is `min(-1425, 500)` raised to 150,
    // and the target is the shared time then (10 150) plus that 150.
    let mut coordinator = grid(0, 60_000, SeekSyncMode::Timecode);
    coordinator
        .execute(
            &SyncAction::UserSeek {
                cell: "c1".to_owned(),
                position_ms: 10_000,
            },
            CommandOrigin::Direct,
        )
        .expect("the seek runs");

    run_catch_up_round(
        &mut coordinator,
        [
            ("c1", 10_000, 2_000),
            ("c0", 10_050, 2_050),
            ("c0", 11_050, 2_100),
            ("c0", 12_050, 2_150),
        ],
    );

    assert_eq!(
        seeks(&coordinator.tick(2_200)),
        vec![("c0".to_owned(), 10_300)]
    );
    let c0 = coordinator.model().cell("c0").expect("c0");
    assert!(!c0.is_left_out_of_step());
    assert!(
        c0.is_catching_up(),
        "still watched for the rest of CATCH_UP_WITHIN_MS"
    );
}

#[test]
fn a_follower_left_out_of_step_after_two_catches_is_given_up_on() {
    // `CATCH_UP_TRIES = 2`: the third measurement finds no tries left, so
    // `_give_up_catching_up` marks it, and it becomes no clock for the others.
    let mut coordinator = grid(0, 60_000, SeekSyncMode::Timecode);
    coordinator
        .execute(
            &SyncAction::UserSeek {
                cell: "c1".to_owned(),
                position_ms: 10_000,
            },
            CommandOrigin::Direct,
        )
        .expect("the seek runs");

    // Round 1: the guess — 150 ms ahead of the shared time, so 10 300.
    run_catch_up_round(
        &mut coordinator,
        [
            ("c1", 10_000, 2_000),
            ("c0", 10_050, 2_050),
            ("c0", 11_050, 2_100),
            ("c0", 12_050, 2_150),
        ],
    );
    assert_eq!(
        seeks(&coordinator.tick(2_200)),
        vec![("c0".to_owned(), 10_300)]
    );

    // Round 2: the seek learned from that try takes 0 ms (`150 - 1425`,
    // clamped to 0), so the aim is the shared time itself, 20 150.
    run_catch_up_round(
        &mut coordinator,
        [
            ("c1", 20_000, 5_000),
            ("c0", 20_050, 5_050),
            ("c0", 21_050, 5_100),
            ("c0", 22_050, 5_150),
        ],
    );
    assert_eq!(
        seeks(&coordinator.tick(5_200)),
        vec![("c0".to_owned(), 20_150)]
    );

    // Round 3: no tries left — left out of step, and no seek at all.
    run_catch_up_round(
        &mut coordinator,
        [
            ("c1", 30_000, 8_000),
            ("c0", 30_050, 8_050),
            ("c0", 31_050, 8_100),
            ("c0", 32_050, 8_150),
        ],
    );

    let c0 = coordinator.model().cell("c0").expect("c0");
    assert!(c0.is_left_out_of_step(), "given up on after two tries");
    assert!(
        !c0.is_clock_to_catch_up_to(),
        "a cell left out of step is no clock for others"
    );
    assert!(
        coordinator.tick(8_200).commands.is_empty(),
        "no third seek"
    );
}

#[test]
fn the_disabled_mode_makes_the_pass_follow_nobody() {
    let mut coordinator = grid(-3_000, 60_000, SeekSyncMode::Disabled);

    // Held anywhere it likes: seeks are not synced by the time, so the pass has
    // nothing to follow and must not let it go.
    coordinator
        .model_mut()
        .cell_mut("c1")
        .expect("c1")
        .go_to(1_000);
    assert_eq!(
        coordinator.model().cell("c1").expect("c1").hold,
        Some(SyncHold::Waiting)
    );
    // The hold's own effects, drained so the pass's answer is only its own.
    let held = coordinator.model_mut().take_effects();
    assert!(
        held.iter()
            .any(|effect| matches!(effect, SyncEffect::Info { text, .. } if text == "Starts in 0:02")),
        "the cell waits before its start"
    );

    let followed = coordinator
        .follow_clock("c0", 5_000, 1_000)
        .expect("the pass runs");
    assert!(followed.commands.is_empty());
    assert!(followed.notes.is_empty());
    assert_eq!(
        coordinator.model().cell("c1").expect("c1").hold,
        Some(SyncHold::Waiting),
        "still held: nothing follows a time no longer shared"
    );
}

#[test]
fn a_paused_leader_makes_the_pass_follow_nobody() {
    let mut coordinator = grid(-3_000, 60_000, SeekSyncMode::Timecode);

    coordinator
        .execute(
            &SyncAction::UserSeek {
                cell: "c0".to_owned(),
                position_ms: 1_000,
            },
            CommandOrigin::Direct,
        )
        .expect("the seek runs");
    assert_eq!(
        coordinator.model().cell("c1").expect("c1").hold,
        Some(SyncHold::Waiting)
    );

    // The leader is paused: upstream returns before following anybody, so a
    // paused cell's report says where it was, never where the others go.
    coordinator
        .execute(
            &SyncAction::UserPause {
                cell: "c0".to_owned(),
                paused: true,
            },
            CommandOrigin::Direct,
        )
        .expect("the pause runs");

    let followed = coordinator
        .follow_clock("c0", 5_000, 1_000)
        .expect("the pass runs");
    assert!(followed.commands.is_empty());
    assert_eq!(
        coordinator.model().cell("c1").expect("c1").hold,
        Some(SyncHold::Waiting),
        "still waiting"
    );
}

#[test]
fn the_hold_watcher_pauses_it_again_and_sends_it_back_where_it_was_held() {
    // `_check_hold`: held, seen not paused, it is paused again; off by more than
    // `HOLD_OFF_MS = 500` from where it was held, it is sent there again
    // (`HOLD_SEEKS = 2` left), every `HOLD_CHECK_MS = 400`.
    let mut coordinator = grid(-3_000, 60_000, SeekSyncMode::Timecode);
    coordinator
        .execute(
            &SyncAction::UserSeek {
                cell: "c0".to_owned(),
                position_ms: 1_000,
            },
            CommandOrigin::Direct,
        )
        .expect("the seek runs");

    let follower = coordinator.model().cell("c1").expect("c1");
    assert_eq!(
        follower.hold_timer_due_ms,
        Some(400),
        "HOLD_CHECK_MS after the hold"
    );
    assert_eq!(follower.hold_seeks_left(), 2);

    // The pause and the seek were lost, as upstream's own comment has them be.
    {
        let follower = coordinator.model_mut().cell_mut("c1").expect("c1");
        follower.params.is_paused = false;
        follower.time_ms = 900;
    }

    let checked = coordinator.tick(400);
    assert_eq!(plays(&checked), vec![("c1".to_owned(), true)]);
    assert_eq!(
        seeks(&checked),
        vec![("c1".to_owned(), 0)],
        "back to its first frame"
    );
    let follower = coordinator.model().cell("c1").expect("c1");
    assert_eq!(follower.hold_timer_due_ms, Some(800), "every 400 ms");
    assert_eq!(follower.hold_seeks_left(), 1, "one of HOLD_SEEKS used");
}

#[test]
fn a_cell_played_to_its_end_is_held_there_in_place_of_starting_over() {
    // `hold_at_end` (`video_block_sync.py:288-330`), reachable from the loop
    // wrap (`video_block.py:1956`) and the `LOOP_FILE` end action (`:2013`).
    let mut coordinator = grid(0, 10_000, SeekSyncMode::Timecode);
    observe(&mut coordinator, "c1", 9_990);

    let held = coordinator
        .note_end_reached("c1", 3_000)
        .expect("the end is handled");

    let follower = coordinator.model().cell("c1").expect("c1");
    assert_eq!(
        follower.hold,
        Some(SyncHold::Ended),
        "held on its last frame"
    );
    assert_eq!(follower.time_ms, 9_750, "length - END_HOLD_MS");
    assert!(follower.params.is_paused);
    assert_eq!(plays(&held), vec![("c1".to_owned(), true)]);
    assert_eq!(seeks(&held), vec![("c1".to_owned(), 9_750)]);
    assert_eq!(infos(&held), vec!["Ended".to_owned()]);

    // Once more: it is held already, so nothing is sought again.
    let again = coordinator
        .note_end_reached("c1", 3_400)
        .expect("the end is handled");
    assert!(again.commands.is_empty());
    assert!(again.notes.is_empty());
}

#[test]
fn hold_at_end_leaves_a_cell_whose_own_loop_or_no_clock_releases_it() {
    // `_is_own_loop`: looping a part of its own, its loop has it.
    let mut own_loop = grid(0, 10_000, SeekSyncMode::Timecode);
    own_loop
        .model_mut()
        .cell_mut("c1")
        .expect("c1")
        .params
        .loop_end = Some(9_000);
    let outcome = own_loop.note_end_reached("c1", 0).expect("handled");
    assert!(outcome.commands.is_empty(), "its own loop has it");
    assert_eq!(own_loop.model().cell("c1").expect("c1").hold, None);

    // No other cell is a clock (`any(map(is_clock, self._others()))`): a paused
    // grid holds nobody at the end.
    let mut no_clock = grid(0, 10_000, SeekSyncMode::Timecode);
    no_clock
        .model_mut()
        .cell_mut("c0")
        .expect("c0")
        .params
        .is_paused = true;
    let outcome = no_clock.note_end_reached("c1", 0).expect("handled");
    assert!(
        outcome.commands.is_empty(),
        "no clock to stay in step with"
    );
    assert_eq!(no_clock.model().cell("c1").expect("c1").hold, None);

    // A live stream is never held: its time is the stream's.
    let mut live = grid(0, 10_000, SeekSyncMode::Timecode);
    live.model_mut().cell_mut("c1").expect("c1").is_live = true;
    assert!(live
        .note_end_reached("c1", 0)
        .expect("handled")
        .commands
        .is_empty());
}

#[test]
fn an_unknown_cell_is_a_clean_error_from_every_driver() {
    let mut coordinator = grid(0, 60_000, SeekSyncMode::Timecode);

    assert!(coordinator.follow_clock("missing", 1_000, 0).is_err());
    assert!(coordinator.note_end_reached("missing", 0).is_err());
    // Nothing panicked and nothing changed: a tick on the grid is empty.
    assert!(coordinator.tick(0).commands.is_empty());
    assert_eq!(coordinator.model().cells.len(), 2);
}
