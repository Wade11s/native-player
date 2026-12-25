//! The session state machine, driven by a fake backend and an injected clock.
//!
//! Every test here runs without libmpv, a video file or a GPU: [`FakeMpvBackend`]
//! records the commands a session issues and lets the test inject backend
//! events with explicit generations and timestamps. That is what makes the
//! rules of SPEC §7.3 — command ordering, the closing guard, stale-generation
//! discards, the 200 ms position throttle, concurrent close — provable in
//! milliseconds on CI.
//!
//! Time is always an argument, never `Instant::now()`: each test picks a base
//! instant and steps it, so the throttle is exact rather than timing-dependent.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use super::*;
use crate::engine::backend::{BackendCall, BackendEvent, BackendEventKind, EndFileEvent, EndFileReason, FakeMpvBackend};
use crate::engine::model::{
    BackendError, MediaSource, PlaybackState, SessionStatus, VideoEndAction, DEFAULT_RATE, MAX_RATE,
    MIN_RATE,
};

/// A session on a fake backend plus the recording handle of that fake.
struct Fixture {
    session: Arc<PlayerSession>,
    backend: Arc<FakeMpvBackend>,
    base: Instant,
    dirty: Arc<AtomicUsize>,
}

impl Fixture {
    fn new(autoplay: bool) -> Self {
        Self::with_source("/tmp/nativeplayer-test.mp4", autoplay)
    }

    fn with_source(uri: &str, autoplay: bool) -> Self {
        let backend = FakeMpvBackend::new();
        let dirty = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&dirty);
        let notifier: DirtyNotifier = Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        let source = MediaSource::local(uri).expect("a local source");
        let session = PlayerSession::open(
            "session-1".to_owned(),
            source,
            Arc::clone(&backend) as Arc<dyn MpvBackend>,
            notifier,
            autoplay,
        )
        .expect("open the session");
        Self {
            session,
            backend,
            base: Instant::now(),
            dirty,
        }
    }

    fn at(&self, milliseconds: u64) -> Instant {
        self.base + Duration::from_millis(milliseconds)
    }

    /// A backend event stamped with the session's current generation.
    fn emit(&self, kind: BackendEventKind) {
        let generation = self.session.generation();
        self.session
            .handle_backend_event_at(BackendEvent::new(generation, kind), self.at(0));
    }

    fn emit_at(&self, milliseconds: u64, kind: BackendEventKind) {
        let generation = self.session.generation();
        self.session.handle_backend_event_at(
            BackendEvent::new(generation, kind),
            self.at(milliseconds),
        );
    }

    fn snapshot(&self) -> crate::engine::model::SessionSnapshot {
        self.session.snapshot()
    }

    fn dirty_count(&self) -> usize {
        self.dirty.load(Ordering::SeqCst)
    }
}

#[test]
fn opening_loads_the_source_and_autoplay_issues_exactly_one_play() {
    let playing = Fixture::new(true);
    assert_eq!(
        playing.backend.calls(),
        vec![
            BackendCall::Load {
                uri: "/tmp/nativeplayer-test.mp4".into(),
                options: Vec::new(),
            },
            BackendCall::Play,
        ]
    );
    let snapshot = playing.snapshot();
    assert_eq!(snapshot.status, SessionStatus::Loading);
    assert_eq!(snapshot.playback, PlaybackState::Playing);

    let paused = Fixture::new(false);
    assert_eq!(
        paused.backend.calls(),
        vec![BackendCall::Load {
            uri: "/tmp/nativeplayer-test.mp4".into(),
            options: Vec::new(),
        }]
    );
    assert_eq!(paused.snapshot().playback, PlaybackState::Stopped);
}

#[test]
fn a_failed_load_reports_the_error_and_shuts_the_backend_down() {
    let backend = FakeMpvBackend::new();
    backend.fail_next(BackendError::new(-13, "mpv: out of memory"));
    let error = PlayerSession::open(
        "session-x".to_owned(),
        MediaSource::local("/tmp/a.mp4").expect("source"),
        Arc::clone(&backend) as Arc<dyn MpvBackend>,
        Arc::new(|| {}),
        true,
    )
    .expect_err("the load fails");
    assert!(error.to_string().contains("out of memory"), "{error}");
    assert_eq!(backend.shutdown_count(), 1, "a half open session is undone");
    assert!(!backend.is_alive());
}

#[test]
fn play_and_pause_flip_the_state_and_reach_the_backend() {
    let fixture = Fixture::new(false);
    fixture.backend.take_calls();

    fixture.session.play().expect("play");
    assert_eq!(fixture.snapshot().playback, PlaybackState::Playing);
    fixture.session.pause().expect("pause");
    assert_eq!(fixture.snapshot().playback, PlaybackState::Paused);
    fixture.session.play().expect("play again");
    assert_eq!(
        fixture.backend.take_calls(),
        vec![BackendCall::Play, BackendCall::Pause, BackendCall::Play]
    );
}

#[test]
fn toggle_pause_alternates_and_starts_a_stopped_session() {
    let fixture = Fixture::new(false);
    fixture.backend.take_calls();
    fixture.session.toggle_pause().expect("toggle on");
    assert_eq!(fixture.snapshot().playback, PlaybackState::Playing);
    fixture.session.toggle_pause().expect("toggle off");
    assert_eq!(fixture.snapshot().playback, PlaybackState::Paused);
    fixture.session.toggle_pause().expect("toggle on again");
    assert_eq!(fixture.backend.take_calls(), vec![
        BackendCall::Play,
        BackendCall::Pause,
        BackendCall::Play
    ]);
}

#[test]
fn stop_keeps_the_file_and_plays_nothing() {
    let fixture = Fixture::new(true);
    fixture.backend.take_calls();
    fixture.emit_at(100, BackendEventKind::DurationMs(30_000));
    fixture.session.seek_absolute_ms(10_000, true).expect("seek");
    fixture.session.stop().expect("stop");
    let snapshot = fixture.snapshot();
    assert_eq!(snapshot.playback, PlaybackState::Stopped);
    assert_eq!(snapshot.position_ms, 0);
    assert!(fixture.backend.calls().contains(&BackendCall::Stop));
    // The source is untouched: stopping never unloads (SPEC §7.7).
    assert!(
        !fixture
            .backend
            .calls()
            .iter()
            .any(|call| matches!(call, BackendCall::Load { .. })),
        "stop must not reload"
    );
}

#[test]
fn a_command_after_close_is_refused_and_never_reaches_the_backend() {
    let fixture = Fixture::new(true);
    fixture.session.close();
    fixture.backend.take_calls();
    for result in [
        fixture.session.play(),
        fixture.session.pause(),
        fixture.session.stop(),
        fixture.session.seek_absolute_ms(1000, true),
        fixture.session.set_rate(2.0),
    ] {
        let error = result.expect_err("a closed session refuses commands");
        assert!(matches!(error, SessionError::Closed { .. }), "{error}");
    }
    assert!(
        fixture.backend.calls().is_empty(),
        "no post-close command touched the handle: {:?}",
        fixture.backend.calls()
    );
    assert!(fixture.session.is_closing());
}

#[test]
fn closing_twice_shuts_the_backend_down_once() {
    let fixture = Fixture::new(true);
    fixture.session.close();
    fixture.session.close();
    assert_eq!(fixture.backend.shutdown_count(), 1);
    assert!(fixture.session.wants_close());
}

#[test]
fn a_backend_shutdown_event_marks_the_session_closed_for_good() {
    let fixture = Fixture::new(true);
    fixture.emit(BackendEventKind::Shutdown);
    assert!(fixture.session.is_closing());
    assert!(fixture.session.wants_close());
    assert_eq!(fixture.snapshot().status, SessionStatus::Closed);
    assert!(fixture.session.play().is_err());
}

#[test]
fn stale_generation_events_are_discarded_and_counted() {
    let fixture = Fixture::new(true);
    fixture.emit(BackendEventKind::FileLoaded);
    fixture.emit(BackendEventKind::DurationMs(30_000));
    fixture.session.reload().expect("reload");
    let generation = fixture.session.generation();
    assert_eq!(generation, 2, "reload bumps the generation");
    fixture.emit(BackendEventKind::FileLoaded);

    // A late event from the replaced file (generation 1) must not move the
    // new file's state.
    fixture.session.handle_backend_event_at(
        BackendEvent::new(generation - 1, BackendEventKind::PositionMs(12_345)),
        fixture.at(100),
    );
    assert_eq!(fixture.session.live_position_ms(), 0);
    assert_eq!(fixture.session.stale_event_count(), 1);

    // The current generation is applied.
    fixture.session.handle_backend_event_at(
        BackendEvent::new(generation, BackendEventKind::PositionMs(4_000)),
        fixture.at(200),
    );
    assert_eq!(fixture.session.live_position_ms(), 4_000);
    assert_eq!(fixture.session.stale_event_count(), 1);
}

#[test]
fn a_hundred_position_events_publish_at_five_hertz() {
    let fixture = Fixture::new(true);
    fixture.emit(BackendEventKind::FileLoaded);

    // 100 reports over 2 s while playing: at most one publish per 200 ms.
    let mut publishes = 0;
    let mut published: Vec<i64> = Vec::new();
    for step in 0..100_u64 {
        let milliseconds = step * 20;
        let before = fixture.session.published_position_ms();
        fixture.emit_at(milliseconds, BackendEventKind::PositionMs((milliseconds * 10) as i64));
        if fixture.session.published_position_ms() != before {
            publishes += 1;
            published.push(fixture.session.published_position_ms());
        }
    }
    // 2 s at 5 Hz is 11 reports at most (the first report publishes at once).
    assert!(
        publishes <= 11,
        "the throttle let {publishes} reports through in 2 s: {published:?}"
    );
    assert!(publishes >= 9, "the throttle dropped too much: {publishes}");
    // The live position still tracks every report: loop and sync logic reads
    // it, not the throttled value (SPEC §7.5).
    assert_eq!(fixture.session.live_position_ms(), 99 * 20 * 10);
}

#[test]
fn pausing_flushes_the_position_immediately() {
    let fixture = Fixture::new(true);
    fixture.emit(BackendEventKind::FileLoaded);
    fixture.emit_at(0, BackendEventKind::PositionMs(1_000));
    fixture.emit_at(50, BackendEventKind::PositionMs(1_050));
    // Inside the 200 ms window: not published.
    assert_eq!(fixture.session.published_position_ms(), 1_000);

    fixture.emit_at(60, BackendEventKind::Paused(true));
    assert_eq!(
        fixture.session.published_position_ms(),
        1_050,
        "a pause publishes the current position at once"
    );
    assert_eq!(fixture.snapshot().playback, PlaybackState::Paused);
}

#[test]
fn a_seek_and_a_rate_change_flush_the_position_immediately() {
    let fixture = Fixture::new(true);
    fixture.emit(BackendEventKind::FileLoaded);
    fixture.emit(BackendEventKind::DurationMs(60_000));
    fixture.emit_at(0, BackendEventKind::PositionMs(1_000));
    fixture.emit_at(10, BackendEventKind::PositionMs(1_010));
    assert_eq!(fixture.session.published_position_ms(), 1_000);

    fixture.session.seek_absolute_ms(30_000, true).expect("seek");
    assert_eq!(fixture.session.published_position_ms(), 30_000);
    assert!(
        fixture.backend.calls().contains(&BackendCall::SeekAbsolute {
            position_ms: 30_000,
            exact: true,
        })
    );

    fixture.emit_at(20, BackendEventKind::PositionMs(30_100));
    assert_eq!(fixture.session.published_position_ms(), 30_000);
    fixture.emit_at(30, BackendEventKind::Rate(2.0));
    assert_eq!(fixture.session.published_position_ms(), 30_100);
    assert!((fixture.snapshot().rate - 2.0).abs() < f64::EPSILON);
}

#[test]
fn a_paused_position_never_waits_for_the_throttle() {
    let fixture = Fixture::new(false);
    fixture.emit(BackendEventKind::FileLoaded);
    assert_eq!(fixture.snapshot().playback, PlaybackState::Stopped);
    for step in 0..10_u64 {
        fixture.emit_at(step, BackendEventKind::PositionMs(step as i64));
    }
    assert_eq!(
        fixture.session.published_position_ms(),
        9,
        "a non-playing session publishes every report"
    );
}

#[test]
fn a_relative_seek_updates_the_position_only_once_the_duration_is_known() {
    let fixture = Fixture::new(true);
    fixture.emit(BackendEventKind::FileLoaded);
    fixture.backend.take_calls();

    // No duration yet: the command reaches mpv, the position stays honest.
    fixture.session.seek_relative_ms(5_000, false).expect("seek");
    assert_eq!(fixture.session.live_position_ms(), 0);
    assert_eq!(
        fixture.backend.take_calls(),
        vec![BackendCall::SeekRelative {
            delta_ms: 5_000,
            exact: false,
        }]
    );

    fixture.emit(BackendEventKind::DurationMs(30_000));
    fixture.session.seek_relative_ms(5_000, true).expect("seek");
    assert_eq!(fixture.session.live_position_ms(), 5_000);
    // And a backward seek never goes below zero, nor past the end.
    fixture.session.seek_relative_ms(-60_000, false).expect("seek");
    assert_eq!(fixture.session.live_position_ms(), 0);
    fixture.session.seek_relative_ms(600_000, false).expect("seek");
    assert_eq!(fixture.session.live_position_ms(), 30_000);
}

#[test]
fn volume_respects_the_cap_without_destroying_the_request() {
    let fixture = Fixture::new(true);
    fixture.backend.take_calls();

    fixture.session.set_volume_percent(80.0).expect("volume");
    fixture.session.set_volume_max(100).expect("cap");
    assert_eq!(
        fixture.backend.take_calls(),
        vec![BackendCall::VolumePercent(80.0), BackendCall::VolumePercent(80.0)]
    );

    // Asking above the cap plays the cap but keeps the request.
    fixture.session.set_volume_percent(180.0).expect("volume");
    assert_eq!(
        fixture.backend.take_calls(),
        vec![BackendCall::VolumePercent(100.0)]
    );
    let snapshot = fixture.snapshot();
    assert!((snapshot.volume_percent - 180.0).abs() < f64::EPSILON);
    assert_eq!(snapshot.played_volume_percent(), 100.0);

    // Raising the cap restores the request; lowering it quiets the output.
    fixture.session.set_volume_max(200).expect("raise the cap");
    assert_eq!(
        fixture.backend.take_calls(),
        vec![BackendCall::VolumePercent(180.0)]
    );
    fixture.session.set_volume_max(150).expect("lower the cap");
    assert_eq!(
        fixture.backend.take_calls(),
        vec![BackendCall::VolumePercent(150.0)]
    );
    assert_eq!(fixture.snapshot().volume_max_percent, 150);
    assert!((fixture.snapshot().volume_percent - 180.0).abs() < f64::EPSILON);
}

#[test]
fn a_volume_the_default_mpv_ceiling_would_reject_reaches_the_backend() {
    // H-1's session half: with the 200 % cap the request must be sent as-is
    // (the handle raises mpv's own 130 default `volume-max`, see
    // `engine::real`), and the matching property report must not be mistaken
    // for a user change.
    let fixture = Fixture::new(true);
    fixture.backend.take_calls();

    fixture.session.set_volume_max(150).expect("cap 150");
    fixture
        .session
        .set_volume_percent(150.0)
        .expect("volume 150");
    assert_eq!(
        fixture.backend.take_calls(),
        vec![
            BackendCall::VolumePercent(100.0),
            BackendCall::VolumePercent(150.0),
        ]
    );

    // mpv echoing the played 150 % is not a change: the request stays.
    fixture.emit(BackendEventKind::VolumePercent(150.0));
    assert!((fixture.snapshot().volume_percent - 150.0).abs() < f64::EPSILON);

    // Raising the cap keeps it, and a real external change (an mpv-side 130)
    // is adopted because it differs from what this session plays.
    fixture.session.set_volume_max(200).expect("cap 200");
    assert_eq!(
        fixture.backend.take_calls(),
        vec![BackendCall::VolumePercent(150.0)]
    );
    fixture.emit(BackendEventKind::VolumePercent(130.0));
    assert!((fixture.snapshot().volume_percent - 130.0).abs() < f64::EPSILON);
}

#[test]
fn an_unsupported_volume_cap_is_refused_without_touching_the_backend() {
    let fixture = Fixture::new(true);
    fixture.backend.take_calls();
    let error = fixture
        .session
        .set_volume_max(175)
        .expect_err("175 is not offered");
    assert!(matches!(error, SessionError::InvalidVolumeMax(175)));
    assert!(fixture.backend.calls().is_empty());
    assert_eq!(fixture.snapshot().volume_max_percent, 100);
}

#[test]
fn the_volume_multiplier_matches_the_percent_property() {
    let fixture = Fixture::new(true);
    fixture.backend.take_calls();
    fixture.session.set_volume_multiplier(1.5).expect("multiplier");
    assert_eq!(
        fixture.backend.take_calls(),
        vec![BackendCall::VolumePercent(100.0)],
        "1.5x is 150 %, capped at the default 100 %"
    );
    assert!((fixture.snapshot().volume_multiplier() - 1.5).abs() < f64::EPSILON);
}

#[test]
fn mute_starts_on_and_toggles() {
    let fixture = Fixture::new(true);
    // Upstream `video_defaults/muted = true`: a new video is silent.
    assert!(fixture.snapshot().muted);
    fixture.backend.take_calls();
    fixture.session.toggle_mute().expect("unmute");
    assert!(!fixture.snapshot().muted);
    assert_eq!(fixture.backend.take_calls(), vec![BackendCall::Muted(false)]);
    fixture.session.set_muted(true).expect("mute");
    assert!(fixture.snapshot().muted);
}

#[test]
fn rate_is_clamped_to_the_upstream_bounds() {
    let fixture = Fixture::new(true);
    fixture.backend.take_calls();
    fixture.session.set_rate(100.0).expect("rate");
    fixture.session.set_rate(0.0).expect("rate");
    fixture.session.set_rate(f64::NAN).expect("rate");
    assert_eq!(
        fixture.backend.take_calls(),
        vec![
            BackendCall::Rate(MAX_RATE),
            BackendCall::Rate(MIN_RATE),
            BackendCall::Rate(DEFAULT_RATE),
        ]
    );
}

#[test]
fn tracks_are_selected_and_disabled_through_the_backend() {
    let fixture = Fixture::new(true);
    fixture.backend.take_calls();
    fixture
        .session
        .select_track(crate::engine::model::TrackKind::Audio, Some(2))
        .expect("audio");
    fixture
        .session
        .select_track(crate::engine::model::TrackKind::Subtitle, None)
        .expect("no subtitles");
    assert_eq!(
        fixture.backend.take_calls(),
        vec![
            BackendCall::Track {
                kind: crate::engine::model::TrackKind::Audio,
                id: Some(2),
            },
            BackendCall::Track {
                kind: crate::engine::model::TrackKind::Subtitle,
                id: None,
            },
        ]
    );
    let snapshot = fixture.snapshot();
    assert_eq!(snapshot.audio_track, Some(2));
    assert_eq!(snapshot.subtitle_track, None);
}

#[test]
fn a_loop_range_is_stored_and_an_inverted_one_is_refused() {
    let fixture = Fixture::new(true);
    fixture.session.set_loop_range(Some(1_000), Some(5_000)).expect("range");
    let snapshot = fixture.snapshot();
    assert_eq!(snapshot.loop_start_ms, Some(1_000));
    assert_eq!(snapshot.loop_end_ms, Some(5_000));
    let error = fixture
        .session
        .set_loop_range(Some(5_000), Some(1_000))
        .expect_err("an inverted range");
    assert!(matches!(error, SessionError::InvalidLoopRange { .. }), "{error}");
    // Refused, not partially applied.
    assert_eq!(fixture.snapshot().loop_start_ms, Some(1_000));
    fixture.session.clear_loop().expect("clear");
    assert_eq!(fixture.snapshot().loop_start_ms, None);
}

#[test]
fn end_of_file_loop_file_seeks_to_the_loop_start_and_keeps_playing() {
    let fixture = Fixture::new(true);
    fixture.emit(BackendEventKind::FileLoaded);
    fixture.emit(BackendEventKind::DurationMs(10_000));
    fixture.session.set_loop_range(Some(2_000), Some(6_000)).expect("range");
    fixture.backend.take_calls();

    fixture.emit_at(500, BackendEventKind::EndFile(EndFileEvent {
        reason: EndFileReason::Eof,
        error: None,
    }));
    let snapshot = fixture.snapshot();
    assert_eq!(snapshot.status, SessionStatus::Ready, "the loop restarts the file");
    assert_eq!(snapshot.position_ms, 2_000);
    assert_eq!(snapshot.playback, PlaybackState::Playing);
    assert_eq!(
        fixture.backend.calls(),
        vec![
            BackendCall::SeekAbsolute {
                position_ms: 2_000,
                exact: true,
            },
            BackendCall::Play,
        ]
    );
    assert!(!fixture.session.wants_close());
}

#[test]
fn end_of_file_pause_holds_the_last_frame() {
    let fixture = Fixture::new(true);
    fixture.emit(BackendEventKind::FileLoaded);
    fixture.emit(BackendEventKind::DurationMs(10_000));
    fixture.session.set_end_action(VideoEndAction::Pause).expect("action");
    fixture.backend.take_calls();

    fixture.emit_at(500, BackendEventKind::EndFile(EndFileEvent {
        reason: EndFileReason::Eof,
        error: None,
    }));
    let snapshot = fixture.snapshot();
    assert_eq!(snapshot.status, SessionStatus::Ended);
    assert_eq!(snapshot.playback, PlaybackState::Paused);
    assert_eq!(snapshot.position_ms, 10_000);
    assert_eq!(fixture.backend.calls(), vec![BackendCall::Pause]);
}

#[test]
fn end_of_file_stop_stops_without_unloading() {
    let fixture = Fixture::new(true);
    fixture.emit(BackendEventKind::FileLoaded);
    fixture.session.set_end_action(VideoEndAction::Stop).expect("action");
    fixture.backend.take_calls();

    fixture.emit_at(500, BackendEventKind::EndFile(EndFileEvent {
        reason: EndFileReason::Eof,
        error: None,
    }));
    let snapshot = fixture.snapshot();
    assert_eq!(snapshot.playback, PlaybackState::Stopped);
    assert_eq!(fixture.backend.calls(), vec![BackendCall::Stop]);
    assert!(!fixture.session.wants_close());
}

#[test]
fn end_of_file_close_asks_the_engine_to_reap_the_session() {
    let fixture = Fixture::new(true);
    fixture.emit(BackendEventKind::FileLoaded);
    fixture.session.set_end_action(VideoEndAction::Close).expect("action");
    fixture.backend.take_calls();

    fixture.emit_at(500, BackendEventKind::EndFile(EndFileEvent {
        reason: EndFileReason::Eof,
        error: None,
    }));
    assert!(fixture.session.wants_close());
    assert!(
        fixture.backend.calls().is_empty(),
        "closing is the engine's job, not another command on a dead handle"
    );
}

#[test]
fn end_of_file_navigation_values_are_carried_but_not_run_yet() {
    // `next_file`/`previous_file`/`shuffle_file` need the cell's list, which
    // is issue #9. P1.1 must not pretend to navigate: it ends the file and
    // leaves the session loaded.
    for action in [
        VideoEndAction::NextFile,
        VideoEndAction::PreviousFile,
        VideoEndAction::ShuffleFile,
    ] {
        let fixture = Fixture::new(true);
        fixture.emit(BackendEventKind::FileLoaded);
        fixture.session.set_end_action(action).expect("action");
        fixture.backend.take_calls();
        fixture.emit_at(500, BackendEventKind::EndFile(EndFileEvent {
            reason: EndFileReason::Eof,
            error: None,
        }));
        let snapshot = fixture.snapshot();
        assert_eq!(snapshot.status, SessionStatus::Ended);
        assert_eq!(snapshot.end_action, action);
        assert!(fixture.backend.calls().is_empty());
        assert!(!fixture.session.wants_close());
    }
}

#[test]
fn a_failed_file_transitions_to_error_with_a_friendly_message() {
    let fixture = Fixture::new(true);
    fixture.emit_at(10, BackendEventKind::EndFile(EndFileEvent {
        reason: EndFileReason::Error,
        error: Some("mpv: failed to open the file".into()),
    }));
    let snapshot = fixture.snapshot();
    assert_eq!(snapshot.status, SessionStatus::Error);
    assert_eq!(snapshot.playback, PlaybackState::Stopped);
    assert_eq!(
        snapshot.error.as_deref(),
        Some("mpv: failed to open the file")
    );
}

#[test]
fn file_loaded_clears_the_loading_state_and_the_error() {
    let fixture = Fixture::new(true);
    assert_eq!(fixture.snapshot().status, SessionStatus::Loading);
    fixture.emit(BackendEventKind::FileLoaded);
    let snapshot = fixture.snapshot();
    assert_eq!(snapshot.status, SessionStatus::Ready);
    assert!(snapshot.error.is_none());
}

#[test]
fn a_position_before_file_loaded_never_moves_the_scrubber() {
    let fixture = Fixture::new(true);
    // libmpv reports the outgoing file's position while the new one loads.
    fixture.emit_at(10, BackendEventKind::PositionMs(9_000));
    assert_eq!(fixture.session.published_position_ms(), 0);
    fixture.emit_at(20, BackendEventKind::FileLoaded);
    fixture.emit_at(30, BackendEventKind::PositionMs(500));
    assert_eq!(fixture.session.published_position_ms(), 500);
}

#[test]
fn duration_and_picture_size_reach_the_snapshot() {
    let fixture = Fixture::new(true);
    fixture.emit(BackendEventKind::DurationMs(125_000));
    fixture.emit(BackendEventKind::VideoWidth(1920));
    fixture.emit(BackendEventKind::VideoHeight(1080));
    let snapshot = fixture.snapshot();
    assert_eq!(snapshot.duration_ms, 125_000);
    assert_eq!(snapshot.video_width, 1920);
    assert_eq!(snapshot.video_height, 1080);
    // A negative duration is clamped, never negative in the UI.
    fixture.emit(BackendEventKind::DurationMs(-5));
    assert_eq!(fixture.snapshot().duration_ms, 0);
}

#[test]
fn a_closed_session_ignores_late_backend_events() {
    let fixture = Fixture::new(true);
    fixture.session.close();
    fixture.emit(BackendEventKind::PositionMs(5_000));
    assert_eq!(fixture.session.live_position_ms(), 0);
    assert_eq!(fixture.session.stale_event_count(), 0);
}

#[test]
fn concurrent_closes_are_idempotent_and_never_deadlock() {
    const THREADS: usize = 8;
    let fixture = Fixture::new(true);
    let barrier = Arc::new(Barrier::new(THREADS));
    let mut handles = Vec::new();
    for _ in 0..THREADS {
        let barrier = Arc::clone(&barrier);
        let session = Arc::clone(&fixture.session);
        handles.push(std::thread::spawn(move || {
            barrier.wait();
            session.close();
        }));
    }
    for handle in handles {
        handle.join().expect("no thread panicked");
    }
    assert_eq!(
        fixture.backend.shutdown_count(),
        1,
        "exactly one teardown for a session several threads closed"
    );
}

#[test]
fn the_nonblocking_close_marks_the_session_and_posts_a_shutdown() {
    let fixture = Fixture::new(true);
    assert!(fixture.session.begin_close_nonblocking());
    assert!(fixture.session.is_closing());
    assert_eq!(fixture.backend.nonblocking_shutdown_count(), 1);
    // A second call is a no-op: the quit path may race a close.
    assert!(!fixture.session.begin_close_nonblocking());
    assert_eq!(fixture.backend.nonblocking_shutdown_count(), 1);
    // And the blocking close afterwards still shuts the fake down once.
    fixture.session.close();
    assert_eq!(fixture.backend.shutdown_count(), 1);
}

#[test]
fn every_state_change_notifies_the_engine_exactly_once() {
    let fixture = Fixture::new(true);
    let before = fixture.dirty_count();
    fixture.emit(BackendEventKind::FileLoaded);
    assert_eq!(fixture.dirty_count(), before + 1);
    // An event that changes nothing does not wake the engine thread.
    let unchanged = fixture.dirty_count();
    fixture.emit(BackendEventKind::FileLoaded);
    assert_eq!(
        fixture.dirty_count(),
        unchanged + 1,
        "`file-loaded` always republishes the reset position"
    );
    let quiet = fixture.dirty_count();
    fixture.emit(BackendEventKind::AudioTrack(None));
    assert_eq!(fixture.dirty_count(), quiet, "an unchanged track is silent");
}
