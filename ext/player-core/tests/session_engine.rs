//! The engine as a whole, over the fake backend: session ownership, roster
//! publishing, reaping, and the non-blocking quit path.
//!
//! No libmpv, no video file, no GPU: [`FakeMpvBackend`] stands in for the real
//! adapter through [`Engine::with_factory`], which is what lets these rules be
//! proven on CI. The real adapter has its own test file
//! (`tests/real_session.rs`) that self-skips when no libmpv is installed.

use std::sync::{Arc, Barrier, Mutex};
use std::time::{Duration, Instant};

use player_core::engine::{
    BackendCall, BackendEvent, BackendEventKind, BackendFactory, EndFileEvent, EndFileReason, Engine,
    FakeMpvBackend, MediaSource, MpvBackend, POSITION_REPORT_INTERVAL, SessionStatus,
};

/// An engine whose every session gets a recording fake, so a test can inspect
/// the commands after driving the engine.
struct Harness {
    engine: Engine,
    backends: Arc<Mutex<Vec<Arc<FakeMpvBackend>>>>,
}

impl Harness {
    fn new() -> Self {
        let backends: Arc<Mutex<Vec<Arc<FakeMpvBackend>>>> = Arc::default();
        let factory: BackendFactory = {
            let backends = Arc::clone(&backends);
            Arc::new(move |_source: &MediaSource| {
                let backend = FakeMpvBackend::new();
                backends
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .push(Arc::clone(&backend));
                Ok(backend as Arc<dyn MpvBackend>)
            })
        };
        Self {
            engine: Engine::with_factory(factory),
            backends,
        }
    }

    fn backend(&self, index: usize) -> Arc<FakeMpvBackend> {
        self.backends
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(index)
            .cloned()
            .expect("a backend for that session")
    }

    fn backend_count(&self) -> usize {
        self.backends
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .len()
    }
}

fn source(uri: &str) -> MediaSource {
    MediaSource::local(uri).expect("a local source")
}

#[test]
fn opening_a_session_loads_the_file_and_lists_it_in_the_roster() {
    let harness = Harness::new();
    let id = harness
        .engine
        .open_session(source("/tmp/clip-a.mp4"), true)
        .expect("open");

    assert_eq!(harness.engine.session_count(), 1);
    let roster = harness.engine.roster();
    assert_eq!(roster.sessions.len(), 1);
    let session = &roster.sessions[0];
    assert_eq!(session.id, id);
    assert_eq!(session.uri, "/tmp/clip-a.mp4");
    assert_eq!(session.title, "clip-a.mp4");
    assert_eq!(session.status, SessionStatus::Loading);
    assert_eq!(session.playback.as_str(), "playing");
    // The upstream defaults: muted, 100 % volume, 1.0x, loop_file.
    assert!(session.muted, "new videos start muted");
    assert!((session.volume_percent - 100.0).abs() < f64::EPSILON);
    assert_eq!(session.volume_max_percent, 100);
    assert!((session.rate - 1.0).abs() < f64::EPSILON);
    assert_eq!(session.end_action.as_str(), "loop_file");

    assert_eq!(
        harness.backend(0).calls(),
        vec![
            BackendCall::Load {
                uri: "/tmp/clip-a.mp4".into(),
                options: Vec::new(),
            },
            BackendCall::Play,
        ]
    );
    // Two ids are UUIDs created in Rust, never by TSX: no clash between cells.
    let second = harness
        .engine
        .open_session(source("/tmp/clip-b.mp4"), false)
        .expect("open");
    assert_ne!(id, second);
    assert_eq!(harness.engine.session_count(), 2);
}

#[test]
fn a_paused_session_loads_and_plays_nothing() {
    let harness = Harness::new();
    let id = harness
        .engine
        .open_session(source("/tmp/clip.mp4"), false)
        .expect("open");
    let session = harness.engine.session(&id).expect("the session");
    assert_eq!(session.snapshot().playback.as_str(), "stopped");
    assert_eq!(
        harness.backend(0).calls(),
        vec![BackendCall::Load {
            uri: "/tmp/clip.mp4".into(),
            options: Vec::new(),
        }]
    );
}

#[test]
fn per_source_options_reach_the_backend() {
    let harness = Harness::new();
    let source = MediaSource::with_options(
        "/tmp/clip.mkv",
        vec![("hwdec".to_owned(), "auto".to_owned())],
    )
    .expect("source");
    harness.engine.open_session(source, false).expect("open");
    assert_eq!(
        harness.backend(0).calls(),
        vec![BackendCall::Load {
            uri: "/tmp/clip.mkv".into(),
            options: vec![("hwdec".to_owned(), "auto".to_owned())],
        }]
    );
}

#[test]
fn a_network_source_never_reaches_the_engine() {
    let harness = Harness::new();
    let error = MediaSource::local("https://example.com/stream.m3u8")
        .expect_err("refused at intake");
    assert!(error.to_string().contains("local files only"));
    assert_eq!(
        harness.backend_count(),
        0,
        "no backend is created for a refused source"
    );
    assert_eq!(harness.engine.session_count(), 0);
}

#[test]
fn closing_a_session_removes_it_and_shuts_the_backend_down_once() {
    let harness = Harness::new();
    let id = harness
        .engine
        .open_session(source("/tmp/clip.mp4"), true)
        .expect("open");
    harness.engine.close_session(&id).expect("close");
    assert_eq!(harness.engine.session_count(), 0);
    assert!(harness.engine.roster().sessions.is_empty());
    assert_eq!(harness.backend(0).shutdown_count(), 1);

    let error = harness.engine.close_session(&id).expect_err("already gone");
    assert!(error.to_string().contains("no session"), "{error}");
}

#[test]
fn commands_reach_only_the_session_they_name() {
    let harness = Harness::new();
    let first = harness
        .engine
        .open_session(source("/tmp/a.mp4"), true)
        .expect("open a");
    let second = harness
        .engine
        .open_session(source("/tmp/b.mp4"), true)
        .expect("open b");
    harness.backend(0).take_calls();
    harness.backend(1).take_calls();

    harness
        .engine
        .session(&first)
        .expect("a")
        .set_muted(false)
        .expect("unmute a");
    harness
        .engine
        .session(&second)
        .expect("b")
        .set_rate(2.0)
        .expect("speed b");

    assert_eq!(
        harness.backend(0).take_calls(),
        vec![BackendCall::Muted(false)]
    );
    assert_eq!(
        harness.backend(1).take_calls(),
        vec![BackendCall::Rate(2.0)]
    );
    let roster = harness.engine.roster();
    let a = roster
        .sessions
        .iter()
        .find(|session| session.id == first)
        .expect("a in the roster");
    let b = roster
        .sessions
        .iter()
        .find(|session| session.id == second)
        .expect("b in the roster");
    assert!(!a.muted);
    assert!((b.rate - 2.0).abs() < f64::EPSILON);
    assert!(b.muted, "the other cell kept its own mute state");
}

#[test]
fn updates_are_published_once_per_change_and_never_re_send_an_equal_snapshot() {
    let harness = Harness::new();
    let id = harness
        .engine
        .open_session(source("/tmp/clip.mp4"), true)
        .expect("open");

    // The first publish carries the roster and the (empty) positions.
    let first = harness.engine.take_updates();
    assert!(first.roster.is_some(), "the roster is new");
    assert!(first.progress.is_some(), "the positions are new");

    // Nothing changed: no write at all, so TSX bindings do not re-run.
    let quiet = harness.engine.take_updates();
    assert!(quiet.roster.is_none(), "an equal roster is not re-sent");
    assert!(quiet.progress.is_none(), "equal positions are not re-sent");

    // One position report changes only the progress channel.
    harness
        .backend(0)
        .emit_current(BackendEventKind::FileLoaded);
    harness
        .backend(0)
        .emit_current(BackendEventKind::DurationMs(30_000));
    harness
        .backend(0)
        .emit_current(BackendEventKind::PositionMs(1_500));
    let after = harness.engine.take_updates();
    let progress = after.progress.expect("the progress changed");
    assert_eq!(progress.len(), 1);
    assert_eq!(progress[0].id, id);
    assert_eq!(progress[0].position_ms, 1_500);
    assert_eq!(progress[0].duration_ms, 30_000);
    assert!(progress[0].playing);
}

#[test]
fn an_end_action_close_reaps_the_session_on_the_next_publish() {
    let harness = Harness::new();
    let id = harness
        .engine
        .open_session(source("/tmp/clip.mp4"), true)
        .expect("open");
    let session = harness.engine.session(&id).expect("the session");
    session
        .set_end_action(player_core::engine::VideoEndAction::Close)
        .expect("end action");

    harness
        .backend(0)
        .emit_current(BackendEventKind::FileLoaded);
    harness
        .backend(0)
        .emit_current(BackendEventKind::EndFile(EndFileEvent {
            reason: EndFileReason::Eof,
            error: None,
        }));
    assert!(session.wants_close());

    let updates = harness.engine.take_updates();
    let roster = updates.roster.expect("the roster changed");
    assert!(
        roster.sessions.is_empty(),
        "the closed cell left the roster"
    );
    assert_eq!(harness.engine.session_count(), 0);
    // `reap_finished` closes asynchronously off the engine thread.
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
    while harness.backend(0).shutdown_count() < 1 && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(harness.backend(0).shutdown_count(), 1);
}

#[test]
fn the_quit_path_returns_immediately_and_refuses_later_opens() {
    let harness = Harness::new();
    for uri in ["/tmp/a.mp4", "/tmp/b.mp4", "/tmp/c.mp4"] {
        harness
            .engine
            .open_session(source(uri), true)
            .expect("open");
    }
    let started = Instant::now();
    harness.engine.shutdown_nonblocking();
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_millis(20),
        "the quit hook took {elapsed:?}; NSH's whole quit budget is 200 ms"
    );
    assert!(harness.engine.is_shutting_down());
    let error = harness
        .engine
        .open_session(source("/tmp/late.mp4"), true)
        .expect_err("a shutting-down engine refuses new sessions");
    assert!(error.to_string().contains("shutting down"), "{error}");
}

#[test]
fn a_quit_marks_every_session_closing_and_tears_them_down_once() {
    let harness = Harness::new();
    let ids: Vec<String> = (0..3)
        .map(|index| {
            harness
                .engine
                .open_session(source(&format!("/tmp/{index}.mp4")), true)
                .expect("open")
        })
        .collect();
    let sessions: Vec<Arc<player_core::engine::PlayerSession>> = ids
        .iter()
        .map(|id| harness.engine.session(id).expect("the session"))
        .collect();
    for session in &sessions {
        assert!(!session.is_closing());
    }
    harness.engine.shutdown_nonblocking();
    // The mark happens synchronously, so no command can reach a handle that
    // is about to be destroyed.
    for session in &sessions {
        let error = session.play().expect_err("closing");
        assert!(error.to_string().contains("closed"), "{error}");
    }
    // Wait for the detached teardown thread, then check each backend shut
    // down exactly once.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let all_closed = (0..3)
            .all(|index| harness.backend(index).shutdown_count() == 1);
        if all_closed {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the quit teardown did not finish in 5 s"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    for index in 0..3 {
        assert_eq!(harness.backend(index).shutdown_count(), 1);
        assert_eq!(harness.backend(index).nonblocking_shutdown_count(), 1);
    }
}

#[test]
fn concurrent_opens_and_closes_from_several_threads_never_deadlock() {
    const THREADS: usize = 6;
    const ROUNDS: usize = 4;
    let harness = Harness::new();
    let engine = Arc::new(harness.engine);
    let barrier = Arc::new(Barrier::new(THREADS));
    let mut handles = Vec::new();
    for thread in 0..THREADS {
        let engine = Arc::clone(&engine);
        let barrier = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            barrier.wait();
            for round in 0..ROUNDS {
                let id = engine
                    .open_session(source(&format!("/tmp/t{thread}-{round}.mp4")), true)
                    .expect("open");
                engine
                    .session(&id)
                    .expect("the session")
                    .play()
                    .expect("play");
                engine.close_session(&id).expect("close");
            }
        }));
    }
    for handle in handles {
        handle.join().expect("no thread panicked");
    }
    assert_eq!(engine.session_count(), 0, "every session was closed");
}

#[test]
fn closing_every_session_at_once_leaves_an_empty_roster() {
    let harness = Harness::new();
    for index in 0..9 {
        harness
            .engine
            .open_session(source(&format!("/tmp/cell-{index}.mp4")), true)
            .expect("open");
    }
    assert_eq!(harness.engine.session_count(), 9);
    let started = Instant::now();
    harness.engine.close_all();
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(5),
        "closing nine cells took {elapsed:?}"
    );
    assert_eq!(harness.engine.session_count(), 0);
    assert!(harness.engine.roster().sessions.is_empty());
    for index in 0..9 {
        assert_eq!(harness.backend(index).shutdown_count(), 1);
    }
}

#[test]
fn the_shutting_down_flag_reaches_the_roster() {
    let harness = Harness::new();
    harness
        .engine
        .open_session(source("/tmp/clip.mp4"), false)
        .expect("open");
    assert!(!harness.engine.take_updates().roster.expect("roster").shutting_down);
    harness.engine.shutdown_nonblocking();
    let roster = harness.engine.take_updates().roster.expect("a new roster");
    assert!(roster.shutting_down, "TSX must see that commands will throw");
}

#[test]
fn a_roster_change_always_wakes_the_pump_queue() {
    // This is the Rust half of `Engine.test.tsx`'s pump test: the store's pump
    // loop only re-runs a TSX binding because the engine notifies this queue
    // and bumps the revision the roster view carries.
    let harness = Harness::new();
    assert_eq!(harness.engine.queue().pending(), 0, "a fresh engine owes no wake");

    let id = harness
        .engine
        .open_session(source("/tmp/clip.mp4"), true)
        .expect("open");
    let after_open = harness.engine.queue().pending();
    assert!(after_open >= 1, "opening a session wakes the pump");

    let revision = harness.engine.roster().revision;
    harness.engine.close_all();
    assert!(
        harness.engine.queue().pending() > after_open,
        "closing wakes the pump again"
    );
    assert!(
        harness.engine.roster().revision > revision,
        "and the revision TSX can read moved"
    );
    assert!(harness.engine.session(&id).is_err(), "the session is gone");
}

#[test]
fn a_position_tick_is_published_at_most_once_per_two_hundred_milliseconds() {
    // Deterministic virtual clock via `handle_backend_event_at`: zero sleeps
    // and zero wall-clock deadlines, so scheduler jitter on a loaded CI
    // runner cannot change the number of emitted or published reports.
    assert_eq!(POSITION_REPORT_INTERVAL, Duration::from_millis(200));

    let harness = Harness::new();
    let id = harness
        .engine
        .open_session(source("/tmp/clip.mp4"), true)
        .expect("open");
    let session = harness.engine.session(&id).expect("the session");
    let generation = session.generation();
    let t0 = Instant::now();
    // `FileLoaded` moves status to Ready and forgets prior report cadence.
    session.handle_backend_event_at(
        BackendEvent::new(generation, BackendEventKind::FileLoaded),
        t0,
    );

    // 90 distinct position reports 5 ms apart (last at t = 450 ms), as if
    // coming from a fast position poll bypassing the engine's poll loop.
    let total_reports = 90_u64;
    let mut last_published = session.published_position_ms();
    let mut prev_change_offset_ms: Option<u64> = None;
    let mut changes = 0_u64;

    for step in 1..=total_reports {
        let offset_ms = step * 5;
        let pos_ms = (offset_ms as i64) * 10;
        session.handle_backend_event_at(
            BackendEvent::new(generation, BackendEventKind::PositionMs(pos_ms)),
            t0 + Duration::from_millis(offset_ms),
        );
        assert_eq!(
            session.live_position_ms(),
            pos_ms,
            "live position follows every report even inside the throttle window"
        );
        let published = session.published_position_ms();
        if published != last_published {
            assert_eq!(
                published, pos_ms,
                "a flush publishes the latest live position"
            );
            if let Some(prev) = prev_change_offset_ms {
                assert!(
                    offset_ms - prev >= POSITION_REPORT_INTERVAL.as_millis() as u64,
                    "publishes at {prev} ms and {offset_ms} ms are closer than 200 ms"
                );
            }
            prev_change_offset_ms = Some(offset_ms);
            last_published = published;
            changes += 1;
        }
    }

    // With first publish at t = 5 ms and interval 200 ms, flushes land at
    // t = 5, 205 and 405 ms (next would be 605 ms) -> exactly 3 changes.
    assert_eq!(
        changes, 3,
        "200 ms throttle over 450 ms of virtual ticks must publish exactly 3 times (got {changes})"
    );
    assert!(
        changes * 10 < total_reports,
        "throttle must suppress intermediate position reports"
    );
    harness.engine.close_all();
}
