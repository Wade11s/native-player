//! The loop/seek runtime over a session's seam, without libmpv (issue #16).
//!
//! [`player_core::looping::SessionLoop`] is the layer between the pure
//! scheduler/planners and a [`PlayerSession`]: it reads the session's snapshot,
//! decides (jump, aim, step, seek) and sends the command through the session's
//! single command lock. These tests drive it over [`FakeMpvBackend`], so the
//! exact command ordering, the pause-first rule, the burst queue's serialization
//! and the real timer's jump are all proved deterministically — no media, no
//! window, no sound, no `--target`.
//!
//! The one place real time is involved is the loop timer (the runtime's own
//! worker thread, which is what `condvar` cancellation is for); the waits are
//! short and bounded, and the assertion polls with a deadline instead of
//! sleeping a fixed guess.

use std::sync::Arc;
use std::time::{Duration, Instant};

use player_core::engine::{
    BackendCall, BackendEventKind, FakeMpvBackend, MpvBackend, PlaybackState, PlayerSession,
    SessionStatus,
};
use player_core::engine::VideoEndAction;
use player_core::looping::{SeekAim, SeekPrecision, SessionLoop, FLAGS_RELATIVE_EXACT};

/// How long a polled expectation may take before the test fails.
const DEADLINE: Duration = Duration::from_secs(5);

/// A loaded, playing fake session at `position_ms` with a 10 s file.
fn playing_session(position_ms: i64) -> (Arc<PlayerSession>, Arc<FakeMpvBackend>) {
    let backend = FakeMpvBackend::new();
    let session = PlayerSession::open(
        "loop-session".to_owned(),
        player_core::engine::MediaSource::local("/tmp/np-loop-test.mp4").expect("a local source"),
        Arc::clone(&backend) as Arc<dyn MpvBackend>,
        Arc::new(|| {}),
        false,
    )
    .expect("open the session");

    backend.emit_current(BackendEventKind::FileLoaded);
    backend.emit_current(BackendEventKind::DurationMs(10_000));
    backend.emit_current(BackendEventKind::Paused(false));
    backend.emit_current(BackendEventKind::PositionMs(position_ms));
    assert_eq!(session.snapshot().status, SessionStatus::Ready);
    assert_eq!(session.snapshot().playback, PlaybackState::Playing);
    (session, backend)
}

/// Poll `predicate` until it holds, or fail with `what`.
fn wait_until(what: &str, mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + DEADLINE;
    while Instant::now() < deadline {
        if predicate() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out waiting for {what}");
}

#[test]
fn the_loop_set_points_follow_upstream_and_reach_the_session() {
    let (session, _backend) = playing_session(500);
    let runtime = SessionLoop::attach(Arc::clone(&session)).expect("attach");

    // `loop.set_start` at the current position, then `loop.set_end` later.
    let start_event = runtime.set_start_here();
    assert_eq!(start_event.loop_start, Some(500));
    assert_eq!(start_event.share_start, Some(0.05));
    runtime.commit_to_session().expect("commit the start");
    assert_eq!(session.snapshot().loop_start_ms, Some(500));

    let end_event = runtime.set_end_time(Some(1_000));
    assert_eq!(end_event.loop_end, Some(1_000));
    assert_eq!(end_event.share_end, Some(0.1));
    runtime.commit_to_session().expect("commit the end");
    assert_eq!(session.snapshot().loop_start_ms, Some(500));
    assert_eq!(session.snapshot().loop_end_ms, Some(1_000));

    // An invalid start is ignored at this layer, so the session never sees an
    // error (its own setter would answer `InvalidLoopRange`).
    let ignored = runtime.set_start_time(Some(1_500));
    assert_eq!(ignored.share_start, None, "an invalid order emits nothing");
    assert_eq!(runtime.control().loop_start, Some(500));
    runtime.commit_to_session().expect("still a valid range");
    assert_eq!(session.snapshot().loop_start_ms, Some(500));

    // The highlight is the segment over the file's length.
    let state = runtime.state();
    assert_eq!(state.duration_ms, 10_000);
    assert_eq!(state.effective_start_ms, 500);
    assert_eq!(state.effective_end_ms, 1_000);
    assert!((state.start_fraction - 0.05).abs() < 1e-12);
    assert!((state.width_fraction - 0.05).abs() < 1e-12);
    assert!(state.is_end_a_loop);

    // `loop.reset` clears both sides here and in the engine.
    let reset = runtime.reset();
    assert_eq!(reset.loop_start, None);
    assert_eq!(reset.loop_end, None);
    assert_eq!(reset.share_start, Some(0.0));
    assert_eq!(reset.share_end, Some(100.0));
    runtime.commit_to_session().expect("commit the reset");
    assert_eq!(session.snapshot().loop_start_ms, None);
    assert_eq!(session.snapshot().loop_end_ms, None);
}

#[test]
fn a_frame_step_pauses_first_then_steps_one_frame_at_a_time() {
    let (session, backend) = playing_session(500);
    let runtime = SessionLoop::attach(Arc::clone(&session)).expect("attach");

    // While playing, the first press only pauses (upstream `step_frame`).
    let first = runtime.frame_step(1).expect("the first press");
    assert!(first.paused, "the first press only pauses");
    assert!(!first.sent);
    assert_eq!(session.snapshot().playback, PlaybackState::Paused);
    assert!(
        backend.calls().contains(&BackendCall::Pause),
        "the pause reached the backend: {:?}",
        backend.calls(),
    );

    // Paused presses step by the player's own frames: `seek 0.006
    // relative+exact`, never mpv's `frame-step`.
    let second = runtime.frame_step(1).expect("the second press");
    assert!(second.sent);
    assert_eq!(
        backend.seek_seconds_calls(),
        vec![(0.006, FLAGS_RELATIVE_EXACT.to_owned())]
    );

    // Three more presses queue behind the one in flight.
    for _ in 0..3 {
        let queued = runtime.frame_step(1).expect("a queued press");
        assert!(!queued.sent);
        assert!(queued.queued >= 1);
    }
    assert_eq!(
        backend.seek_seconds_calls().len(),
        1,
        "nothing is sent while a step is landing"
    );

    // The landing sends the next queued step, and the one after it.
    let landed = runtime.step_landed().expect("the first landing");
    assert!(landed.sent);
    assert_eq!(backend.seek_seconds_calls().len(), 2);
    let landed = runtime.step_landed().expect("the second landing");
    assert!(landed.sent);
    assert_eq!(backend.seek_seconds_calls().len(), 3);

    // A backward step is mpv's own `frame-back-step`, not a seek.
    runtime.drop_steps();
    let back = runtime.frame_step(-1).expect("a backward step");
    assert!(back.sent);
    assert_eq!(backend.frame_back_step_count(), 1);
    assert_eq!(
        backend.seek_seconds_calls().len(),
        3,
        "a back-step adds no seek"
    );
}

#[test]
fn a_precision_aware_seek_uses_the_half_frame_offset_and_the_aim_table() {
    let (session, backend) = playing_session(500);
    let runtime = SessionLoop::attach(Arc::clone(&session)).expect("attach");

    // `exact` (the default): even the viewer's own seek is exact, half a frame
    // back (fps 25 → 20 ms).
    runtime.seek_absolute_for(1_000, SeekAim::Hand, Some(25.0)).expect("the exact seek");
    assert_eq!(
        backend.seek_seconds_calls(),
        vec![(0.98, "absolute+exact".to_owned())]
    );

    // `fast`: the viewer's seek may land on a key frame, at its own time.
    runtime.set_precision(SeekPrecision::Fast);
    runtime.seek_absolute_for(1_000, SeekAim::Hand, Some(25.0)).expect("the fast seek");
    assert_eq!(
        backend.seek_seconds_calls(),
        vec![
            (0.98, "absolute+exact".to_owned()),
            (1.0, "absolute+keyframes".to_owned())
        ]
    );

    // Under `fast` a loop's own seek (the `EXACT` aim) still lands exactly.
    runtime.set_precision(SeekPrecision::Fast);
    runtime.seek_absolute_for(400, SeekAim::Exact, Some(25.0)).expect("the loop seek");
    assert_eq!(
        backend.seek_seconds_calls().last(),
        Some(&(0.38, "absolute+exact".to_owned()))
    );
}

#[test]
fn a_seek_shift_goes_round_the_loop_segment() {
    let (session, backend) = playing_session(900);
    let runtime = SessionLoop::attach(Arc::clone(&session)).expect("attach");
    runtime.set_start_time(Some(400));
    runtime.set_end_time(Some(1_000));
    runtime.commit_to_session().expect("commit");

    // 900 + 200 passes the end at 1000: 100 ms of the segment plays out and the
    // other 100 ms goes into the next pass from 400.
    let (target, end_action) = runtime.seek_shift(200, SeekAim::Hand).expect("the shift");
    assert_eq!(target, 500);
    assert!(!end_action);
    let calls = backend.seek_seconds_calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0].1, "absolute+exact");

    // A shift that leaves the loop's start wraps backwards through the segment.
    let (back, end_action) = runtime.seek_shift(-600, SeekAim::Hand).expect("the backward shift");
    assert!(!end_action);
    assert!((400..=1_000).contains(&back), "landed inside the segment: {back}");
}

#[test]
fn the_loop_timer_jumps_to_the_start_between_reports() {
    let (session, backend) = playing_session(900);
    let runtime = SessionLoop::attach(Arc::clone(&session)).expect("attach");
    runtime.set_start_time(Some(400));
    runtime.set_end_time(Some(1_100));
    runtime.commit_to_session().expect("commit");

    // Two reports a realistic cadence apart: the first only records the
    // cadence (a first report never aims), the second aims at the mark.
    let first = runtime.observe();
    assert_eq!(first.action, player_core::looping::ObserveAction::Idle);
    std::thread::sleep(Duration::from_millis(120));

    backend.emit_current(BackendEventKind::PositionMs(1_000));
    let second = runtime.observe();
    assert_eq!(second.action, player_core::looping::ObserveAction::Armed);
    assert_eq!(second.due_ms, Some(1_101));

    // The worker fires about 101 ms later and jumps exactly to the loop's start.
    wait_until("the loop timer's jump", || runtime.loop_jumps() >= 1);
    let calls = backend.calls();
    let jumped = calls.iter().rev().find_map(|call| match call {
        BackendCall::SeekAbsolute { position_ms, exact } => Some((*position_ms, *exact)),
        _ => None,
    });
    assert_eq!(
        jumped,
        Some((400, true)),
        "the loop jump is an exact seek to the loop's start: {calls:?}",
    );

    // The next report is the landing (the session published the target at
    // once), so it decides in that very report instead of losing one: with the
    // mark 700 ms away there is nothing to aim at yet.
    let after_jump = runtime.observe();
    assert_eq!(after_jump.action, player_core::looping::ObserveAction::Idle);
    assert_eq!(after_jump.position_ms, 400);

    // A paused session never arms the timer: a report while paused cancels and
    // nothing jumps afterwards.
    session.pause().expect("pause");
    let paused = runtime.observe();
    assert_eq!(paused.action, player_core::looping::ObserveAction::Paused);
    let jumps = runtime.loop_jumps();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        runtime.loop_jumps(),
        jumps,
        "a paused loop timer must not fire",
    );

    // Dropping the runtime stops the worker: `SessionLoop`'s `Drop` joins it,
    // and the fake backend sees no further commands.
    drop(runtime);
    assert!(!session.is_closing(), "detaching never closes the session");
    session.close();
}

#[test]
fn the_end_action_rule_matches_a_single_sided_loop() {
    let (session, _backend) = playing_session(500);
    let runtime = SessionLoop::attach(Arc::clone(&session)).expect("attach");
    // Only a start: the segment runs to the file's end, and is still a loop.
    runtime.set_start_time(Some(400));
    runtime.commit_to_session().expect("commit");
    let state = runtime.state();
    assert_eq!(state.effective_start_ms, 400);
    assert_eq!(state.effective_end_ms, 10_000);
    assert!(state.is_end_a_loop, "a single-sided loop is a segment");

    // With neither side and an end action that does not loop, reaching the end
    // leaves the video alone.
    runtime.reset();
    runtime.commit_to_session().expect("commit");
    session
        .set_end_action(VideoEndAction::Pause)
        .expect("the end action");
    let state = runtime.state();
    assert!(!state.is_end_a_loop, "no segment and no loop action");
}
