//! Upstream's own sync-offset cases, ported case for case (P2.4, issue #19).
//!
//! Where `tests/sync_oracle.rs` replays the generated corpus, this file takes
//! the concrete expectations upstream's `tests/test_sync_offset.py` asserts
//! (commit `0d39520`) and proves each one against this port:
//!
//! - `TestShared` — the sign convention, including the issue's own examples
//!   (#321's camera 3 s late, #284's A 1:00 = B 2:00, and a leader with an
//!   offset of its own);
//! - `TestHeld` — first-frame and last-frame holds, holding twice, playing
//!   along with others while held, reloads, a cell looping a part of its own,
//!   and another file starting at no offset;
//! - `TestViewer` — a viewer play/pause and a seek let a held cell go; a frame
//!   step leaves it paused;
//! - `TestWaiting` / `TestEnded` — the labels, and the hold staying until the
//!   shared time comes back;
//! - the manager rules — `seek_others_timecode`, percent seeks leaving offsets
//!   out, `line_up_offsets`, `has_offsets`, `clear_offsets`, the frame step;
//! - the offset arithmetic — `MAX_OFFSET_MS` clamp, half-to-even frame steps,
//!   `offset_txt`'s exact strings, and `seek_step_ms`'s seconds→ms.
//!
//! No session, no timer and no movie: every rule here is a pure state machine.

use player_core::sync::{
    offset_txt, round_half_even, CellDescriptor, CommandOrigin, SeekSlot, SeekSteps, SeekSyncMode,
    SyncAction, SyncCell, SyncConfig, SyncCoordinator, SyncEffect, SyncModel,
};

/// A cell with an offset and a length, as upstream's fixture makes one.
fn cell(offset_ms: i64, length_ms: i64) -> SyncCell {
    SyncCell::new("cell", offset_ms, length_ms)
}

/// A named cell.
fn named(id: &str, offset_ms: i64, length_ms: i64) -> SyncCell {
    SyncCell::new(id, offset_ms, length_ms)
}

/// The seeks a cell was made to make, after draining its effects.
fn seeks(cell: &mut SyncCell) -> Vec<i64> {
    cell.take_effects()
        .into_iter()
        .filter_map(|effect| match effect {
            SyncEffect::Seek { position_ms, .. } => Some(position_ms),
            _ => None,
        })
        .collect()
}

/// The fractional seeks a cell was made to make.
fn percent_seeks(cell: &mut SyncCell) -> Vec<f64> {
    cell.take_effects()
        .into_iter()
        .filter_map(|effect| match effect {
            SyncEffect::SeekPercent { fraction, .. } => Some(fraction),
            _ => None,
        })
        .collect()
}

/// A model with timecode seeks over `cells`.
fn timecode_model(cells: Vec<SyncCell>) -> SyncModel {
    SyncModel::new(
        cells,
        SyncConfig {
            seek_sync_mode: SeekSyncMode::Timecode,
            ..SyncConfig::default()
        },
    )
}

#[test]
fn the_shared_moment_follows_the_offsets_sign_convention() {
    // The five cases of `TestShared.test_the_others_go_to_the_same_moment`.
    for (leader_offset, follower_offset, expected) in [
        (0, 0, 10_000),
        (0, -3_000, 7_000),   // #321: a camera started 3 s late
        (0, 60_000, 70_000),  // #284: A at 1:00 is B at 2:00
        (5_000, 0, 5_000),    // the leader with an offset of its own
        (5_000, -3_000, 2_000),
    ] {
        let leader = cell(leader_offset, 200_000);
        let follower = cell(follower_offset, 200_000);
        let mut model = timecode_model(vec![leader, follower]);

        model.seek_sync_timecode(0, 10_000);

        assert_eq!(
            seeks(&mut model.cells[1]),
            vec![expected],
            "leader offset {leader_offset}, follower offset {follower_offset}"
        );
        assert!(
            seeks(&mut model.cells[0]).is_empty(),
            "the leader is never re-seeked (#164)"
        );
    }
}

#[test]
fn seek_others_by_timecode_and_a_frame_step_go_to_the_same_moment() {
    // `test_seek_others_by_timecode_too`.
    let mut model = timecode_model(vec![cell(0, 60_000), cell(-3_000, 60_000)]);
    model.seek_others_timecode(0, 10_000);
    assert_eq!(seeks(&mut model.cells[1]), vec![7_000]);

    // `test_a_frame_step_too`.
    let mut leader = cell(0, 60_000);
    leader.time_ms = 10_000;
    let mut model = timecode_model(vec![leader, cell(-3_000, 60_000)]);
    model.sync_frame_step(0, 10_000.0);
    assert_eq!(seeks(&mut model.cells[1]), vec![7_000]);
}

#[test]
fn a_percent_seek_leaves_the_offsets_out() {
    // `test_by_percent_offsets_are_left_out`.
    let mut model = SyncModel::new(
        vec![cell(0, 60_000), cell(-3_000, 90_000)],
        SyncConfig {
            seek_sync_mode: SeekSyncMode::Percent,
            ..SyncConfig::default()
        },
    );

    model.seek_sync_percent(0, 0.25);

    assert_eq!(percent_seeks(&mut model.cells[1]), vec![0.25]);
    assert!(seeks(&mut model.cells[1]).is_empty());
    // The fraction resolves against the target's own duration: 25 % of 90 s.
    assert_eq!(model.cells[1].time_ms, 22_500);
}

#[test]
fn a_percent_seek_moves_a_20_s_clip_to_10_s_and_a_40_s_clip_to_20_s() {
    let mut model = SyncModel::new(
        vec![cell(0, 20_000), cell(0, 40_000)],
        SyncConfig {
            seek_sync_mode: SeekSyncMode::Percent,
            ..SyncConfig::default()
        },
    );

    model.seek_sync_percent(0, 0.5);

    assert_eq!(model.cells[1].time_ms, 20_000, "50 % of the 40 s clip");
    assert_eq!(model.cells[0].time_ms, 0, "the leader is not re-seeked");
    // The issue's acceptance line, read the other way: a 20 s clip at 50 %.
    model.seek_sync_percent(1, 0.5);
    assert_eq!(model.cells[0].time_ms, 10_000, "50 % of the 20 s clip");
}

#[test]
fn before_its_start_a_video_waits_on_its_first_frame() {
    // `test_before_its_start_it_waits_on_its_first_frame`.
    let mut follower = cell(-3_000, 60_000);

    follower.go_to(1_000);

    assert_eq!(
        follower.hold,
        Some(player_core::sync::SyncHold::Waiting),
        "held before its start"
    );
    assert_eq!(seeks(&mut follower), vec![0], "on its first frame");
    assert!(follower.params.is_paused, "and paused");
}

#[test]
fn past_its_end_a_video_stays_on_its_last_frame() {
    // `test_past_its_end_it_stays_on_its_last_frame`.
    let mut follower = cell(0, 5_000);

    follower.go_to(9_000);

    assert_eq!(
        follower.hold,
        Some(player_core::sync::SyncHold::Ended),
        "held at its end"
    );
    assert_eq!(
        seeks(&mut follower),
        vec![5_000 - player_core::sync::END_HOLD_MS]
    );
    assert!(follower.params.is_paused);
}

#[test]
fn back_in_its_file_it_plays_as_it_did() {
    // `test_back_in_it_it_plays_as_it_did`, both starting states.
    for was_paused in [false, true] {
        let mut follower = cell(0, 5_000).paused(was_paused);

        follower.go_to(9_000);
        follower.go_to(2_000);

        assert!(!follower.is_held(), "let go");
        assert_eq!(seeks(&mut follower).last(), Some(&2_000));
        assert_eq!(
            follower.params.is_paused, was_paused,
            "it plays again if it was playing"
        );
    }
}

#[test]
fn held_as_a_play_is_on_its_way_it_plays_once_back() {
    // `test_held_as_a_play_is_on_its_way_it_plays_once_back`.
    let mut follower = cell(0, 5_000).paused(true).with_pause_on_its_way(Some(false));

    follower.go_to(9_000);
    follower.pause_on_its_way = None;
    follower.go_to(2_000);

    assert!(!follower.params.is_paused);
}

#[test]
fn held_twice_it_remembers_how_it_was_before() {
    // `test_held_twice_it_remembers_how_it_was_before`.
    let mut follower = cell(0, 5_000);

    follower.go_to(9_000);
    follower.go_to(-1_000);
    follower.go_to(2_000);

    assert!(!follower.params.is_paused);
}

#[test]
fn played_along_with_others_while_held_it_plays_once_back() {
    // `test_played_along_with_others_while_held_it_plays_once_back`.
    let mut follower = cell(0, 5_000).paused(true);

    follower.go_to(9_000);
    follower.set_pause(false);

    assert!(follower.params.is_paused, "still held, still paused");

    follower.go_to(2_000);

    assert!(!follower.params.is_paused);
}

#[test]
fn reloaded_held_and_paused_it_stays_held() {
    // `test_reloaded_held_and_paused_it_stays_held` and
    // `test_reloaded_playing_it_is_paused_again`.
    let mut follower = cell(0, 5_000);
    follower.go_to(9_000);

    follower.reloaded();

    assert_eq!(follower.hold, Some(player_core::sync::SyncHold::Ended));

    // Loaded again as the hold's pause was on its way.
    let mut follower = cell(0, 5_000);
    follower.go_to(9_000);
    follower.params.is_paused = false;

    follower.reloaded();

    assert_eq!(follower.hold, Some(player_core::sync::SyncHold::Ended));
    assert!(follower.params.is_paused);
}

#[test]
fn loading_again_it_follows_no_clock() {
    // `test_loading_again_it_follows_no_clock`.
    let mut follower = cell(0, 5_000);
    follower.go_to(9_000);
    follower.is_video_initialized = false;

    let clock = cell(0, 5_000);
    follower.follow_clock(&clock, 1_000);

    assert_eq!(follower.hold, Some(player_core::sync::SyncHold::Ended));
}

#[test]
fn one_looping_a_part_of_its_own_is_left_to_its_loop() {
    // `test_one_looping_a_part_of_its_own_is_left_to_its_loop`.
    let mut follower = cell(0, 5_000);
    follower.params.loop_end = Some(4_000);

    follower.go_to(9_000);

    assert!(!follower.is_held());
    assert_eq!(seeks(&mut follower), vec![9_000], "no clamp, no hold");
}

#[test]
fn another_file_starts_at_no_offset() {
    // `test_another_file_starts_at_no_offset`.
    let mut follower = cell(-3_000, 5_000);
    follower.go_to(9_000);

    follower.forget_offset();

    assert_eq!(follower.offset(), 0);
    assert!(!follower.is_held(), "let go of the hold");
}

#[test]
fn the_viewers_play_pause_and_seek_let_a_held_cell_go() {
    // `TestViewer`: a viewer seek drops the hold and lets it go
    // (`manual_seek`, `video_block.py:1081-1086`).
    let mut follower = cell(0, 5_000);
    follower.go_to(9_000);
    assert!(follower.is_held());

    follower.drop();
    follower.let_go();

    assert!(!follower.is_held());

    // A frame step drops the hold and leaves it paused
    // (`video_block.py:1083-1084`: `sync.drop()` and the step's own pause).
    let mut stepped = cell(0, 5_000);
    stepped.go_to(9_000);
    stepped.drop();
    stepped.set_own_pause(true);
    assert!(!stepped.is_held());
    assert!(stepped.params.is_paused);
}

#[test]
fn waiting_says_when_it_starts_and_ended_says_it_ended() {
    // `TestWaiting.test_it_says_how_long_until_it_starts` and `TestEnded`.
    let mut waiting = cell(-3_000, 5_000);
    waiting.go_to(1_000);

    let notes: Vec<String> = waiting
        .take_effects()
        .into_iter()
        .filter_map(|effect| match effect {
            SyncEffect::Info { text, .. } => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(notes, vec!["Starts in 0:02".to_owned()]);

    let mut ended = cell(0, 5_000);
    ended.go_to(9_000);
    let notes: Vec<String> = ended
        .take_effects()
        .into_iter()
        .filter_map(|effect| match effect {
            SyncEffect::Info { text, .. } => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(notes, vec!["Ended".to_owned()]);
}

#[test]
fn the_shared_time_returning_to_the_file_takes_it_back() {
    // `TestEnded.test_the_time_back_in_its_file_takes_it_back`.
    let mut follower = cell(0, 5_000);
    follower.go_to(9_000);
    assert_eq!(follower.hold, Some(player_core::sync::SyncHold::Ended));

    follower.go_to(1_000);

    assert!(!follower.is_held());
    assert_eq!(follower.time_ms, 1_000);
    assert!(!follower.params.is_paused, "playing again");
}

#[test]
fn an_offset_is_clamped_to_the_maximum_both_ways() {
    let mut follower = cell(0, 60_000).paused(true);

    follower.set_offset(99_999_999);
    assert_eq!(follower.offset(), player_core::sync::MAX_OFFSET_MS);

    follower.set_offset(-99_999_999);
    assert_eq!(follower.offset(), -player_core::sync::MAX_OFFSET_MS);

    // Upstream's `take_offset` writes the clamped value; a frame step from the
    // clamp cannot go past it either.
    follower.set_offset(player_core::sync::MAX_OFFSET_MS);
    follower.shift_offset_frames(1);
    assert_eq!(follower.offset(), player_core::sync::MAX_OFFSET_MS);
}

#[test]
fn a_frame_step_rounds_half_to_even() {
    // `shift_offset_frames`: `round(frames * ms_per_frame)`, Python's rounding.
    for (ms_per_frame, frames, expected) in [
        (1000.0 / 60.0, 1, 17), // 16.666… → 17
        (40.0, 2, 80),
        (40.0, -1, -40),
        // A half exactly: 0.5 → 0 (even), 1.5 → 2, 2.5 → 2, 3.5 → 4.
        (0.5, 1, 0),
        (0.5, 3, 2),
        (0.5, 7, 4),
    ] {
        assert_eq!(
            round_half_even(frames as f64 * ms_per_frame),
            expected,
            "{frames} frames of {ms_per_frame} ms"
        );
    }

    let mut follower = cell(0, 60_000).paused(true).with_ms_per_frame(1000.0 / 50.0);
    follower.shift_offset_frames(2);
    assert_eq!(follower.offset(), 40);
}

#[test]
fn setting_an_offset_while_playing_moves_the_cell_at_once() {
    // `set_offset`'s `is_moved` path: by the time, initialized, seekable, not
    // held — the cell goes to `shared + new offset` immediately.
    let mut follower = cell(0, 60_000);
    follower.time_ms = 10_000;

    follower.set_offset(3_000);

    assert_eq!(follower.offset(), 3_000);
    assert_eq!(
        seeks(&mut follower),
        vec![13_000],
        "the same shared moment, its own offset later"
    );

    // Paused is still moved while not held (only by-time gates it): upstream
    // moves it, so the offset step is seen.
    let mut paused = cell(0, 60_000).paused(true);
    paused.time_ms = 10_000;
    paused.set_offset(-2_000);
    assert_eq!(seeks(&mut paused), vec![8_000]);

    // A cell in percent mode only takes the offset: no move.
    let mut percent = cell(0, 60_000);
    percent.seek_sync_mode = SeekSyncMode::Percent;
    percent.time_ms = 10_000;
    percent.set_offset(3_000);
    assert!(seeks(&mut percent).is_empty());
}

#[test]
fn the_offset_text_is_upstream_s_exact_format() {
    for (offset_ms, text) in [
        (0, "0:00"),
        (3_000, "+0:03"),
        (-3_000, "-0:03"),
        (60_000, "+1:00"),
        (-60_000, "-1:00"),
        (100, "+0:00.100"),
        (-100, "-0:00.100"),
        (250, "+0:00.250"),
        (86_399_999, "+23:59:59.999"),
    ] {
        assert_eq!(offset_txt(offset_ms), text, "offset {offset_ms}");
    }
}

#[test]
fn the_offset_note_is_shown_only_by_time_and_only_with_an_offset() {
    let mut by_time = cell(-3_000, 60_000);
    by_time.seek_sync_mode = SeekSyncMode::Timecode;
    by_time.show_offset();
    let notes: Vec<String> = by_time
        .take_effects()
        .into_iter()
        .filter_map(|effect| match effect {
            SyncEffect::OffsetNote { text, .. } => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(notes, vec!["-0:03".to_owned()]);

    let mut no_offset = cell(0, 60_000);
    no_offset.seek_sync_mode = SeekSyncMode::Timecode;
    no_offset.show_offset();
    let notes: Vec<String> = no_offset
        .take_effects()
        .into_iter()
        .filter_map(|effect| match effect {
            SyncEffect::OffsetNote { text, .. } => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(notes, vec![String::new()], "an empty note clears the tag");

    let mut percent = cell(-3_000, 60_000);
    percent.seek_sync_mode = SeekSyncMode::Percent;
    percent.show_offset();
    let notes: Vec<String> = percent
        .take_effects()
        .into_iter()
        .filter_map(|effect| match effect {
            SyncEffect::OffsetNote { text, .. } => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(notes, vec![String::new()], "offsets are not shown by percent");
}

#[test]
fn line_up_here_makes_what_every_video_shows_now_the_same_moment() {
    // The `line_up_offsets_and_has_offsets` scenario's rules: three cells at
    // 12 s, 15 s and 18 s line up as 0 / +3000 / +6000, and seeks are then by
    // the time.
    let cells = vec![
        SyncCell::with_time(named("a", 0, 60_000), 12_000),
        SyncCell::with_time(named("b", 0, 60_000), 15_000),
        SyncCell::with_time(named("c", 0, 60_000), 18_000),
    ];
    let mut model = SyncModel::new(
        cells,
        SyncConfig {
            seek_sync_mode: SeekSyncMode::Disabled,
            ..SyncConfig::default()
        },
    );

    model.line_up_offsets();

    assert_eq!(model.cells[0].offset(), 0);
    assert_eq!(model.cells[1].offset(), 3_000);
    assert_eq!(model.cells[2].offset(), 6_000);
    assert_eq!(
        model.seek_sync_mode,
        SeekSyncMode::Timecode,
        "line-up turns on by-time seeks"
    );
    assert!(model.has_offsets());

    // The playlist write is recorded once.
    let writes: Vec<(String, serde_json::Value)> = model
        .take_effects()
        .into_iter()
        .filter_map(|effect| match effect {
            SyncEffect::PlaylistSet { key, value } => Some((key, value)),
            _ => None,
        })
        .collect();
    assert_eq!(
        writes,
        vec![(
            "playlist/seek_sync_mode".to_owned(),
            serde_json::json!("timecode")
        )]
    );

    // And a timecode seek now aligns all three.
    model.seek_sync_timecode(0, 20_000);
    assert_eq!(seeks(&mut model.cells[1]), vec![23_000]);
    assert_eq!(seeks(&mut model.cells[2]), vec![26_000]);
}

#[test]
fn clear_offsets_takes_them_away_and_leaves_every_cell_where_it_is() {
    let cells = vec![
        named("a", -3_000, 60_000),
        named("b", 0, 60_000),
        named("c", 6_000, 60_000),
    ];
    let mut coordinator = SyncCoordinator::with_cells(
        cells,
        SyncConfig {
            seek_sync_mode: SeekSyncMode::Timecode,
            ..SyncConfig::default()
        },
    );

    let outcome = coordinator
        .execute(&SyncAction::ResetAllOffsets, CommandOrigin::Direct)
        .expect("reset all runs");

    assert!(
        outcome.commands.iter().all(|command| !matches!(
            command,
            player_core::sync::SyncCommand::Seek { .. }
        )),
        "clear_offsets never seeks"
    );
    assert_eq!(
        coordinator.model().offsets(),
        vec![
            ("a".to_owned(), 0),
            ("b".to_owned(), 0),
            ("c".to_owned(), 0),
        ]
    );
    // `has_offsets` is false again.
    assert!(!coordinator.model().has_offsets());
}

#[test]
fn the_seek_steps_are_seconds_turned_into_milliseconds() {
    let steps = SeekSteps::default();
    assert_eq!(steps.step_ms(SeekSlot::Short), 5_000);
    assert_eq!(steps.step_ms(SeekSlot::Medium), 15_000);
    assert_eq!(steps.step_ms(SeekSlot::Long), 30_000);

    let custom = SeekSteps {
        short_s: 1.5,
        medium_s: 0.25,
        long_s: 90.0,
    };
    assert_eq!(custom.step_ms(SeekSlot::Short), 1_500);
    assert_eq!(custom.step_ms(SeekSlot::Medium), 250);
    assert_eq!(custom.step_ms(SeekSlot::Long), 90_000);

    // The keys the settings come from, and the slots' wire names.
    assert_eq!(
        SeekSlot::Short.setting_key(),
        "playlist/seek_step_short"
    );
    assert_eq!(SeekSlot::parse("long"), Some(SeekSlot::Long));
}

#[test]
fn a_relative_seek_step_lands_and_the_others_follow_its_moment() {
    let cells = vec![
        SyncCell::with_time(named("leader", 0, 60_000), 10_000),
        SyncCell::with_time(named("follower", -3_000, 60_000), 7_000),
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
            &SyncAction::UserSeekStep {
                cell: "leader".to_owned(),
                slot: SeekSlot::Short,
                direction: 1,
            },
            CommandOrigin::Direct,
        )
        .expect("the step runs");

    let seeks: Vec<i64> = outcome
        .commands
        .iter()
        .filter_map(|command| match command {
            player_core::sync::SyncCommand::Seek { position_ms, .. } => Some(*position_ms),
            _ => None,
        })
        .collect();
    assert_eq!(seeks, vec![15_000, 12_000], "+5 s at the leader, +5 s at -3 s");
}

#[test]
fn a_cell_registered_by_descriptor_keeps_the_fields_the_rules_read() {
    let mut coordinator = SyncCoordinator::new();
    let mut descriptor = CellDescriptor::new("a", 60_000);
    descriptor.sync_offset_ms = -3_000;
    descriptor.position_ms = 7_000;
    descriptor.ms_per_frame = 1000.0 / 60.0;
    descriptor.loop_start_ms = Some(1_000);

    coordinator.register_cell(descriptor).expect("registered");

    let cell = coordinator.model().cell("a").expect("the cell");
    assert_eq!(cell.offset(), -3_000);
    assert_eq!(cell.time_ms, 7_000);
    assert_eq!(cell.params.loop_start, Some(1_000));
    assert!(cell.is_own_loop());
}
