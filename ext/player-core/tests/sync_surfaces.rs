//! The surface rules of P2.4 (issue #19) that the round-1 review called out:
//! the two "Seek Others" one-shot actions (upstream `params/actions.py:1479,1486`),
//! the unclamped viewer seek, the seek-on-its-way lifecycle, the session id, the
//! sink seam, the frame step's video-tracks gate, and the speed of a cell that is
//! not playing yet.
//!
//! Each test cites the upstream line it ports. No session, no mpv, no timer.

use player_core::sync::{
    dispatch, CellDescriptor, CellObservation, CommandOrigin, SeekSyncMode, SessionSink,
    SyncAction, SyncCell, SyncCommand, SyncConfig, SyncCoordinator, SyncEffect, SyncOutcome,
    ViewPatch, ViewSyncSink,
};

fn timecode() -> SyncConfig {
    SyncConfig {
        seek_sync_mode: SeekSyncMode::Timecode,
        ..SyncConfig::default()
    }
}

fn two_cells(config: SyncConfig) -> SyncCoordinator {
    SyncCoordinator::with_cells(
        vec![
            SyncCell::new("c0", 0, 60_000).with_time(10_000),
            SyncCell::new("c1", -3_000, 60_000).with_time(7_000),
        ],
        config,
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

fn percent_seeks(outcome: &SyncOutcome) -> Vec<(String, f64)> {
    outcome
        .commands
        .iter()
        .filter_map(|command| match command {
            SyncCommand::SeekPercent { cell, fraction } => Some((cell.clone(), *fraction)),
            _ => None,
        })
        .collect()
}

fn pauses(outcome: &SyncOutcome) -> Vec<String> {
    outcome
        .commands
        .iter()
        .filter_map(|command| match command {
            SyncCommand::Pause { cell } => Some(cell.clone()),
            _ => None,
        })
        .collect()
}

fn rates(outcome: &SyncOutcome) -> Vec<(String, f64)> {
    outcome
        .commands
        .iter()
        .filter_map(|command| match command {
            SyncCommand::SetRate { cell, rate } => Some((cell.clone(), *rate)),
            _ => None,
        })
        .collect()
}

// "Seek Others (Percent)" / "Seek Others (Timecode)" ------------------------

#[test]
fn seek_others_percent_sends_every_cell_including_the_one_the_viewer_is_on() {
    // `sync_others_percent` (`video_block.py:1110-1113`) emits `self.position`,
    // which `video_blocks.py:1105` connects to `all_seek_percent`, and
    // `:1119` connects that to **every** block's `seek_percent` — the leader's
    // too. It is not `Seek Sync (Percent)`, which skips the leader.
    let mut coordinator = SyncCoordinator::with_cells(
        vec![
            SyncCell::new("c0", 0, 60_000).with_time(30_000),
            SyncCell::new("c1", 0, 20_000).with_time(10_000),
            SyncCell::new("c2", 0, 10_000).with_time(5_000),
        ],
        SyncConfig::default(),
    );

    let outcome = coordinator
        .execute(
            &SyncAction::UserSeekOthersPercent {
                cell: "c0".to_owned(),
                fraction: Some(0.5),
            },
            CommandOrigin::Direct,
        )
        .expect("the action runs");

    assert_eq!(
        percent_seeks(&outcome),
        vec![
            ("c0".to_owned(), 0.5),
            ("c1".to_owned(), 0.5),
            ("c2".to_owned(), 0.5),
        ],
        "every cell, the leader included, at the same share of its own duration"
    );
    assert!(
        seeks(&outcome).is_empty(),
        "a percent action makes no absolute seek"
    );
}

#[test]
fn seek_others_percent_without_a_share_reads_the_cells_own_and_needs_a_duration() {
    // With no share given, upstream's action uses the active cell's own
    // (`self.position`, a fraction of `video_driver.length`).
    let mut coordinator = two_cells(SyncConfig::default());
    let outcome = coordinator
        .execute(
            &SyncAction::UserSeekOthersPercent {
                cell: "c0".to_owned(),
                fraction: None,
            },
            CommandOrigin::Direct,
        )
        .expect("the action runs");
    assert_eq!(percent_seeks(&outcome)[0], ("c0".to_owned(), 10_000.0 / 60_000.0));

    // No duration to take a share of: nothing to send, and no panic.
    let mut unknown = SyncCoordinator::with_cells(
        vec![SyncCell::new("c0", 0, 0), SyncCell::new("c1", 0, 20_000)],
        SyncConfig::default(),
    );
    let outcome = unknown
        .execute(
            &SyncAction::UserSeekOthersPercent {
                cell: "c0".to_owned(),
                fraction: None,
            },
            CommandOrigin::Direct,
        )
        .expect("the action runs");
    assert!(outcome.commands.is_empty());
}

#[test]
fn seek_others_timecode_moves_the_others_only_and_never_the_leader() {
    // `sync_others_time` (`video_block.py:1115-1118`) emits
    // `int(length * position)`, and `video_blocks.py:1106` hands it to
    // `seek_others_timecode`, which skips the leader (`:601-609`).
    let mut coordinator = SyncCoordinator::with_cells(
        vec![
            SyncCell::new("c0", 0, 60_000).with_time(10_000),
            SyncCell::new("c1", -3_000, 60_000).with_time(7_000),
            SyncCell::new("c2", 5_000, 60_000).with_time(15_000),
        ],
        timecode(),
    );

    let outcome = coordinator
        .execute(
            &SyncAction::UserSeekOthersTimecode {
                cell: "c0".to_owned(),
                position_ms: None,
            },
            CommandOrigin::Direct,
        )
        .expect("the action runs");

    assert_eq!(
        seeks(&outcome),
        vec![("c1".to_owned(), 7_000), ("c2".to_owned(), 15_000)],
        "each other cell at the shared 10 000 plus its own offset; the leader untouched"
    );
}

#[test]
fn seek_others_timecode_is_a_raw_time_where_seeks_are_not_synced_by_the_time() {
    // `video_blocks.py:595-598`: where seeks do not go by the time, the others get
    // the same moment, offsets ignored.
    let mut coordinator = two_cells(SyncConfig::default());
    let outcome = coordinator
        .execute(
            &SyncAction::UserSeekOthersTimecode {
                cell: "c0".to_owned(),
                position_ms: Some(12_000),
            },
            CommandOrigin::Direct,
        )
        .expect("the action runs");

    assert_eq!(seeks(&outcome), vec![("c1".to_owned(), 12_000)]);
}

// The viewer's own seek ------------------------------------------------------

#[test]
fn a_viewer_seek_to_the_very_end_lands_exactly_where_it_was_asked() {
    // `manual_seek` → `seek` (`video_block.py:1065-1074, 2930`): the viewer's own
    // seek is not clamped; the `length - END_HOLD_MS` boundary belongs to a
    // **shared-time** seek (`SyncControl.go_to`), not to the cell's own.
    let mut coordinator = SyncCoordinator::with_cells(
        vec![
            SyncCell::new("c0", 0, 60_000).with_time(10_000),
            SyncCell::new("c1", -3_000, 60_000).with_time(7_000),
            SyncCell::new("c2", 0, 60_000).with_time(20_000),
        ],
        timecode(),
    );
    let outcome = coordinator
        .execute(
            &SyncAction::UserSeek {
                cell: "c0".to_owned(),
                position_ms: 60_000,
            },
            CommandOrigin::Direct,
        )
        .expect("the seek runs");

    assert_eq!(
        seeks(&outcome)[0],
        ("c0".to_owned(), 60_000),
        "the viewer's own seek is exact, unclamped"
    );
    assert_eq!(
        seeks(&outcome)[1],
        ("c1".to_owned(), 57_000),
        "the follower at -3000 goes to shared 60 000 less its 3000"
    );
    assert_eq!(
        seeks(&outcome)[2],
        ("c2".to_owned(), 59_750),
        "a follower at 0 is held at the boundary instead of seeking to its end"
    );
}

// The seek-on-its-way lifecycle ---------------------------------------------

#[test]
fn a_seek_on_its_way_is_not_dropped_by_an_intermediate_report() {
    // `_seek_target` is kept until the time is seen to have landed
    // (`video_block.py:1842-1908`), and `arriving_time` reads it while
    // `0 <= target - time <= SEEK_LANDING_MS` (`vlc_player/static.py:82-92`).
    let mut coordinator = SyncCoordinator::with_cells(
        vec![SyncCell::new("c0", 0, 60_000)],
        timecode(),
    );
    coordinator
        .execute(
            &SyncAction::UserSeek {
                cell: "c0".to_owned(),
                position_ms: 7_000,
            },
            CommandOrigin::Direct,
        )
        .expect("the seek runs");

    // A report from before the seek (a queued one on a slow machine) must not
    // take the target away.
    coordinator
        .observe(CellObservation {
            cell: "c0".to_owned(),
            position_ms: 5_000,
            ..CellObservation {
                cell: "c0".to_owned(),
                position_ms: 0,
                duration_ms: None,
                is_paused: None,
                rate: None,
                is_initialized: None,
                is_seekable: None,
                is_live: None,
                ms_per_frame: None,
            }
        })
        .expect("the report is recorded");
    assert_eq!(
        coordinator.model().cell("c0").expect("c0").arriving_time(),
        7_000,
        "still where the seek is going"
    );

    // So an offset change made now aligns against the target, not against the
    // stale report: shared 7000, offset 500, target 7500.
    let offset = coordinator
        .execute(
            &SyncAction::SetOffset {
                cell: "c0".to_owned(),
                offset_ms: 500,
            },
            CommandOrigin::Direct,
        )
        .expect("the offset is set");
    assert_eq!(seeks(&offset), vec![("c0".to_owned(), 7_500)]);

    // Seen at or past the aim, the seek is done with: no target is kept.
    coordinator
        .observe(CellObservation {
            cell: "c0".to_owned(),
            position_ms: 7_600,
            ..CellObservation {
                cell: "c0".to_owned(),
                position_ms: 0,
                duration_ms: None,
                is_paused: None,
                rate: None,
                is_initialized: None,
                is_seekable: None,
                is_live: None,
                ms_per_frame: None,
            }
        })
        .expect("the report is recorded");
    let cell = coordinator.model().cell("c0").expect("c0");
    assert_eq!(cell.going_to, None, "landed");
    assert_eq!(cell.arriving_time(), 7_600);
}

// The session id the commands go to -----------------------------------------

#[test]
fn a_cells_session_id_is_what_the_state_carries_when_it_differs() {
    let mut coordinator = SyncCoordinator::new();

    let mut descriptor = CellDescriptor::new("cell-a", 60_000);
    descriptor.session_id = Some("session-7".to_owned());
    coordinator.register_cell(descriptor).expect("registered");

    let state = coordinator.state();
    assert_eq!(state.cells[0].cell, "cell-a");
    assert_eq!(
        state.cells[0].session_id, "session-7",
        "the session the shell applies the commands by"
    );

    // With none given, the cell's own id is the session's.
    let mut plain = SyncCoordinator::new();
    plain
        .register_cell(CellDescriptor::new("cell-b", 60_000))
        .expect("registered");
    assert_eq!(plain.state().cells[0].session_id, "cell-b");
}

// The sink seam -------------------------------------------------------------

#[derive(Default)]
struct RecordingSessions {
    calls: Vec<(String, String, CommandOrigin)>,
}

impl SessionSink for RecordingSessions {
    fn play(&mut self, cell: &str, origin: CommandOrigin) {
        self.calls.push(("play".to_owned(), cell.to_owned(), origin));
    }
    fn pause(&mut self, cell: &str, origin: CommandOrigin) {
        self.calls.push(("pause".to_owned(), cell.to_owned(), origin));
    }
    fn set_rate(&mut self, cell: &str, rate: f64, origin: CommandOrigin) {
        self.calls
            .push((format!("rate {rate}"), cell.to_owned(), origin));
    }
    fn seek_absolute_ms(&mut self, cell: &str, position_ms: i64, origin: CommandOrigin) {
        self.calls
            .push((format!("seek {position_ms}"), cell.to_owned(), origin));
    }
    fn seek_percent(&mut self, cell: &str, fraction: f64, origin: CommandOrigin) {
        self.calls
            .push((format!("percent {fraction}"), cell.to_owned(), origin));
    }
}

#[derive(Default)]
struct RecordingViews {
    calls: Vec<(String, ViewPatch, CommandOrigin)>,
}

impl ViewSyncSink for RecordingViews {
    fn apply_view(&mut self, cell: &str, patch: &ViewPatch, origin: CommandOrigin) {
        self.calls
            .push((cell.to_owned(), patch.clone(), origin));
    }
}

#[test]
fn dispatch_applies_every_command_kind_to_its_sink_with_the_broadcast_origin() {
    // The seam the shell's adapter implements: `dispatch` is what turns a
    // `SyncOutcome` into sink calls, and every broadcast's command carries its
    // token so a report back can be proved to be an echo.
    let mut coordinator = two_cells(SyncConfig {
        pause_sync: true,
        view_sync: true,
        rate_sync: true,
        ..SyncConfig::default()
    });

    let paused = coordinator
        .execute(
            &SyncAction::UserPause {
                cell: "c0".to_owned(),
                paused: true,
            },
            CommandOrigin::Direct,
        )
        .expect("the pause runs");
    let token = paused.token.expect("a broadcast token");

    let mut sessions = RecordingSessions::default();
    let mut views = RecordingViews::default();
    dispatch(&paused, &mut sessions, &mut views);
    assert_eq!(
        sessions.calls,
        vec![
            ("pause".to_owned(), "c0".to_owned(), CommandOrigin::Direct),
            (
                "pause".to_owned(),
                "c1".to_owned(),
                CommandOrigin::SyncBroadcast(token)
            ),
        ],
        "the viewer's own cell direct, the broadcast's target stamped"
    );
    assert!(views.calls.is_empty());

    let viewed = coordinator
        .execute(
            &SyncAction::UserView {
                cell: "c0".to_owned(),
                patch: ViewPatch {
                    zoom: Some(1.5),
                    ..ViewPatch::default()
                },
            },
            CommandOrigin::Direct,
        )
        .expect("the view runs");
    dispatch(&viewed, &mut sessions, &mut views);
    assert_eq!(views.calls.len(), 1);
    assert_eq!(views.calls[0].0, "c1");
    assert_eq!(views.calls[0].1.zoom, Some(1.5));
    assert!(views.calls[0].2.is_broadcast());
}

// The frame step's video-tracks gate ----------------------------------------

#[test]
fn an_audio_only_cells_frame_step_pauses_nobody() {
    // `manual_seek` emits the step's pause **only `if self.video_tracks`**
    // (`video_block.py:1095`): an audio-only cell steps through nothing.
    let mut coordinator = SyncCoordinator::with_cells(
        vec![
            SyncCell::new("c0", 0, 60_000).with_time(10_000),
            SyncCell::new("c1", 0, 60_000).with_time(10_000),
            SyncCell::new("c2", 0, 60_000).with_time(10_000),
        ],
        SyncConfig {
            pause_sync: true,
            ..SyncConfig::default()
        },
    );
    coordinator
        .model_mut()
        .cell_mut("c2")
        .expect("c2")
        .has_video = false;

    let audio_step = coordinator
        .execute(
            &SyncAction::FrameStep {
                cell: "c2".to_owned(),
            },
            CommandOrigin::Direct,
        )
        .expect("the step runs");
    assert!(
        pauses(&audio_step).is_empty(),
        "no video tracks: nobody is paused"
    );

    let video_step = coordinator
        .execute(
            &SyncAction::FrameStep {
                cell: "c0".to_owned(),
            },
            CommandOrigin::Direct,
        )
        .expect("the step runs");
    assert_eq!(pauses(&video_step), vec!["c1".to_owned(), "c2".to_owned()]);
}

// The speed of a cell that is not playing yet ---------------------------------

#[test]
fn a_cell_not_playing_yet_still_follows_the_speed() {
    // `follow_rate` (`video_block.py:3163-3172`) applies the rate to any non-live
    // block — "one that is not playing yet plays at it once it is" — so a cell
    // still loading gets the command too.
    let mut coordinator = two_cells(SyncConfig {
        rate_sync: true,
        ..SyncConfig::default()
    });
    coordinator
        .model_mut()
        .cell_mut("c1")
        .expect("c1")
        .is_video_initialized = false;

    let outcome = coordinator
        .execute(
            &SyncAction::UserRate {
                cell: "c0".to_owned(),
                rate: 2.0,
            },
            CommandOrigin::Direct,
        )
        .expect("the rate runs");

    assert_eq!(
        rates(&outcome),
        vec![("c0".to_owned(), 2.0), ("c1".to_owned(), 2.0)],
        "the loading cell is told the speed it will play at"
    );
    assert_eq!(
        coordinator.model().cell("c1").expect("c1").params.rate,
        2.0,
        "and keeps it for when it plays"
    );
}

// A still that stays takes no play/pause --------------------------------------

#[test]
fn a_still_that_stays_takes_no_play_pause() {
    // `play_pause` (`video_block.py:3271-3288`):
    // `if self.is_still and not self.is_pausable: return`.
    let mut coordinator = two_cells(SyncConfig {
        pause_sync: true,
        ..SyncConfig::default()
    });
    {
        let still = coordinator.model_mut().cell_mut("c0").expect("c0");
        still.is_still = true;
        still.is_pausable = false;
    }

    let nothing = coordinator
        .execute(
            &SyncAction::UserPause {
                cell: "c0".to_owned(),
                paused: true,
            },
            CommandOrigin::Direct,
        )
        .expect("the click runs");
    assert!(nothing.commands.is_empty(), "nothing at all happens");
    assert!(
        !coordinator.model().cell("c0").expect("c0").params.is_paused,
        "not even its own pause"
    );

    // A still that is timed is pausable (`still.is_timed`), so it does pause.
    coordinator
        .model_mut()
        .cell_mut("c0")
        .expect("c0")
        .is_pausable = true;
    let paused = coordinator
        .execute(
            &SyncAction::UserPause {
                cell: "c0".to_owned(),
                paused: true,
            },
            CommandOrigin::Direct,
        )
        .expect("the click runs");
    assert_eq!(pauses(&paused), vec!["c0".to_owned(), "c1".to_owned()]);
}

#[test]
fn a_descriptor_carries_the_fields_the_surface_rules_read() {
    // The shell registers what it knows; the defaults keep an older payload
    // valid (`has_video` true, `is_still`/`is_pausable` unchanged).
    let descriptor: CellDescriptor = serde_json::from_str(
        r#"{
            "cell": "a",
            "durationMs": 60000,
            "positionMs": 0,
            "isPaused": true,
            "rate": 1.0,
            "syncOffsetMs": 0,
            "isInitialized": true,
            "isSeekable": true,
            "isLive": false,
            "isHidden": false,
            "msPerFrame": 40.0,
            "uri": ""
        }"#,
    )
    .expect("a descriptor without the new fields still loads");

    assert!(descriptor.has_video, "a cell with video tracks by default");
    assert!(!descriptor.is_still);
    assert!(descriptor.is_pausable);

    let mut coordinator = SyncCoordinator::new();
    coordinator.register_cell(descriptor).expect("registered");
    let cell = coordinator.model().cell("a").expect("a");
    assert!(cell.has_video);
    assert!(!cell.is_still);
    assert!(cell.is_pausable);
    assert_eq!(cell.session_id, None);
}

#[test]
fn a_refused_action_on_a_missing_cell_is_an_error_not_a_panic() {
    let mut coordinator = two_cells(timecode());
    for action in [
        SyncAction::UserSeekOthersPercent {
            cell: "missing".to_owned(),
            fraction: Some(0.5),
        },
        SyncAction::UserSeekOthersTimecode {
            cell: "missing".to_owned(),
            position_ms: None,
        },
    ] {
        assert!(coordinator.execute(&action, CommandOrigin::Direct).is_err());
    }
    assert_eq!(
        coordinator
            .execute(
                &SyncAction::UserSeekOthersTimecode {
                    cell: "c0".to_owned(),
                    position_ms: None,
                },
                CommandOrigin::Direct,
            )
            .expect("the action runs")
            .commands
            .len(),
        1,
        "the registered cells still answer"
    );
}

#[test]
fn a_note_is_never_lost_by_the_effect_drain() {
    // A held cell's notes reach the caller in the same outcome as its seek, so a
    // shell that applies only `commands` still sees "Starts in …" (`_tell`).
    let mut coordinator = two_cells(timecode());
    let outcome = coordinator
        .execute(
            &SyncAction::UserSeek {
                cell: "c0".to_owned(),
                position_ms: 1_000,
            },
            CommandOrigin::Direct,
        )
        .expect("the seek runs");

    assert!(outcome.notes.iter().any(|note| matches!(
        note,
        SyncEffect::Info { text, .. } if text == "Starts in 0:02"
    )));
}
