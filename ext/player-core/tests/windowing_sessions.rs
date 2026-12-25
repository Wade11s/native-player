//! `pause_minimized` and the display-sleep modes over **real** silent sessions
//! (issue #14, reviews M6 and M10).
//!
//! The native off-screen run drives the same behavior through the UI
//! (`src/features/window/Window.native.test.tsx`), but a minimized window's own
//! controls cannot be pressed: the "user pauses the cell while the window is
//! away" case has no UI path. This test drives the **bridge** the controller
//! calls (`Windowing.sessionAway`, `noteManualPause`, `powerRefresh`) with two
//! real `PlayerEngine` sessions, so the acceptance path and the engine's real
//! transport state are what is asserted.
//!
//! Nothing can be heard: every session opens with `ao=null` and the engine's
//! defaults (`mute=yes`), and both are closed by an RAII guard even when an
//! assertion panics. The display-sleep assertion is real (this is macOS); the
//! guard releases it, so a failed run never leaves the Mac awake.
//!
//! It needs libmpv and a generated clip, and skips only for the exact reasons
//! `windowing_hidden_cells.rs` documents (an installed-but-broken libmpv or a
//! broken `NATIVEPLAYER_LIBMPV` override fails loudly).

use std::path::Path;
use std::time::{Duration, Instant};

use player_core::engine::{MediaSource, PlaybackState, engine_handle};
use player_core::ffi::{
    HOMEBREW_APPLE_SILICON, HOMEBREW_INTEL, LibLoadError, LoadedLibmpv, bundle_dylib_path,
    env_override_path, locate,
};
use player_core::render::sources;
use player_core::windowing::Windowing;

/// The window id this test reports to `Windowing` (never the app's `"main"`).
const TEST_WINDOW: &str = "rust-test-sessions";

/// How long a session may take to reach the state a call asked for.
const STATE_BOUND: Duration = Duration::from_secs(10);

/// A library that is installed on this machine (or explicitly requested).
fn a_library_is_expected() -> bool {
    env_override_path().is_some()
        || [HOMEBREW_APPLE_SILICON, HOMEBREW_INTEL]
            .iter()
            .any(|path| Path::new(path).exists())
        || bundle_dylib_path().is_some_and(|path| path.exists())
}

/// Loads libmpv, or skips only when this machine truly has none.
fn libmpv_available(test_name: &str) -> bool {
    match LoadedLibmpv::load() {
        Ok(_) => true,
        Err(error) => {
            if a_library_is_expected() {
                panic!(
                    "{test_name}: libmpv is installed (or an explicit \
                     NATIVEPLAYER_LIBMPV override is set) but failed to load: {error}"
                );
            }
            let located = locate(None);
            assert!(
                matches!(located, Err(LibLoadError::LibraryNotFound { .. })),
                "{test_name}: libmpv could not be loaded and locate() disagrees \
                 ({located:?}); refusing to skip a real failure: {error}"
            );
            assert!(
                matches!(error, LibLoadError::LibraryNotFound { .. }),
                "{test_name}: unexpected load failure on a machine without libmpv: {error:?}"
            );
            let reason = format!("libmpv is not installed on this machine ({})", error.problem_kind());
            assert_eq!(reason, "libmpv is not installed on this machine (missing)");
            eprintln!("SKIP {test_name}: {reason}");
            false
        }
    }
}

/// The sessions this test opened, closed on drop; the bridge state and the
/// display-sleep assertion are released too.
struct TestSessions {
    ids: Vec<String>,
}

impl TestSessions {
    fn open(&mut self, path: &str, autoplay: bool, test_name: &str) -> String {
        // `ao=null`: the session decodes into nothing audible, even if the
        // engine's own defaults ever change. `mute=yes` is the belt and braces.
        let source = MediaSource::with_options(
            path,
            vec![
                ("ao".to_owned(), "null".to_owned()),
                ("mute".to_owned(), "yes".to_owned()),
                ("volume".to_owned(), "0".to_owned()),
            ],
        )
        .unwrap_or_else(|error| panic!("{test_name}: {path} as a media source: {error}"));
        let id = engine_handle()
            .open_session(source, autoplay)
            .unwrap_or_else(|error| panic!("{test_name}: opening {path}: {error}"));
        self.ids.push(id.clone());
        id
    }
}

impl Drop for TestSessions {
    fn drop(&mut self) {
        for id in self.ids.drain(..) {
            let _ = engine_handle().close_session(&id);
        }
        // The bridge state is process-wide: leave none of this test's behind.
        Windowing::forget_window(TEST_WINDOW.to_owned());
        Windowing::power_release();
    }
}

/// The engine's playback state for one session.
fn playback_of(id: &str) -> PlaybackState {
    engine_handle()
        .roster()
        .sessions
        .iter()
        .find(|session| session.id == id)
        .map(|session| session.playback)
        .unwrap_or_else(|| panic!("session {id} is in the roster"))
}

fn wait_for_playback(id: &str, expected: PlaybackState) -> bool {
    let started = Instant::now();
    while started.elapsed() < STATE_BOUND {
        if playback_of(id) == expected {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    playback_of(id) == expected
}

/// Waits until the session **really** plays: a fresh autoplay session starts
/// optimistically `Playing` while it is still `Loading` (`engine/session.rs`,
/// the `Core` a new session starts with), so a single `Playing` observation can
/// be that optimistic value rather than mpv's. Three consecutive `Playing`
/// observations 20 ms apart mean the roster really says so, which is what the
/// `pause_minimized` snapshot reads a moment later.
fn wait_for_stable_playing(id: &str, test_name: &str) {
    let mut consecutive = 0;
    let started = Instant::now();
    while consecutive < 3 && started.elapsed() < STATE_BOUND {
        if playback_of(id) == PlaybackState::Playing {
            consecutive += 1;
        } else {
            consecutive = 0;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        consecutive >= 3,
        "{test_name}: session {id} keeps playing (the roster reports {:?})",
        playback_of(id)
    );
}

/// Whether the engine still has `id` (its roster is the one source of truth).
fn session_is_open(id: &str) -> bool {
    engine_handle().session(id).is_ok()
}

/// Waits for a closed session to leave the engine's roster, then asserts it
/// did: `close_session` shuts the backend down with a bounded wait.
fn wait_for_closed(id: &str, test_name: &str) {
    let started = Instant::now();
    while started.elapsed() < STATE_BOUND && session_is_open(id) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        !session_is_open(id),
        "{test_name}: session {id} left the roster after close_session"
    );
}

fn test_clip(test_name: &str) -> Option<String> {
    let clip = sources().test_media().first().cloned();
    if clip.is_none() {
        let reason = format!(
            "no test clip (testdata/clip-*.mp4 is absent; run scripts/make_test_media.sh), \
             {test_name} has nothing to play"
        );
        assert!(
            reason.contains("testdata/clip-*.mp4 is absent"),
            "the skip reason names the missing fixture"
        );
        eprintln!("SKIP {test_name}: {reason}");
    }
    clip
}

#[test]
fn minimizing_pauses_real_sessions_and_resumes_only_what_it_paused() {
    // One test for every scenario on purpose: `Windowing` and the engine's
    // roster are process-wide, so two `#[test]`s in this binary would see each
    // other's sessions and display-sleep state (cargo runs test binaries, not
    // tests, one at a time).
    let test_name = "minimizing_pauses_real_sessions_and_resumes_only_what_it_paused";
    if !libmpv_available(test_name) {
        return;
    }
    let Some(clip) = test_clip(test_name) else {
        return;
    };

    minimize_matrix(&clip, test_name);
    manual_pause_while_away(&clip, test_name);
    two_windows_pause_their_own_sessions(&clip, test_name);
}

fn minimize_matrix(clip: &str, test_name: &str) {
    let mut sessions = TestSessions::new();
    let playing = sessions.open(clip, true, test_name);
    let paused = sessions.open(clip, false, test_name);
    wait_for_stable_playing(&playing, test_name);
    assert_ne!(
        playback_of(&paused),
        PlaybackState::Playing,
        "{test_name}: the second session is the user's, not playing"
    );

    // The shell reports the sessions this window's cells own (review N3): the
    // `pause_minimized` reducer only ever sees these.
    Windowing::set_window_sessions(TEST_WINDOW.to_owned(), sessions.ids.clone());
    let mut owned = sessions.ids.clone();
    owned.sort();
    assert_eq!(
        Windowing::window_sessions(TEST_WINDOW.to_owned()),
        owned,
        "{test_name}: the window owns exactly the sessions it reported"
    );

    Windowing::set_pause_minimized(TEST_WINDOW.to_owned(), true);

    // In sight with something playing: the display (and the system) held on.
    assert_eq!(
        Windowing::power_refresh(true),
        "screen",
        "{test_name}: a playing session in sight keeps the screen on"
    );

    // The window goes away: the playing session really pauses, the user's
    // stays where it was, and only the system is kept awake (`SLEEP`).
    let away = Windowing::session_away(TEST_WINDOW.to_owned(), true);
    assert_eq!(away.paused, [playing.clone()]);
    assert!(away.resumed.is_empty());
    assert!(
        wait_for_playback(&playing, PlaybackState::Paused),
        "{test_name}: the auto-paused session is really paused"
    );
    assert_ne!(playback_of(&paused), PlaybackState::Playing);
    // `pause_minimized` paused the only playing cell, so nothing plays any
    // more: the assertion is let go (upstream's count is of *playing* blocks;
    // `SLEEP` is for a playing session with nothing to watch, phase 2 below).
    assert_eq!(
        Windowing::power_refresh(true),
        "none",
        "{test_name}: a paused roster holds nothing while away"
    );
    assert_eq!(
        Windowing::auto_paused_sessions(TEST_WINDOW.to_owned()),
        [playing.clone()]
    );

    // Back in sight: only the session the app paused plays again.
    let back = Windowing::session_away(TEST_WINDOW.to_owned(), false);
    assert_eq!(back.resumed, [playing.clone()]);
    assert!(
        wait_for_playback(&playing, PlaybackState::Playing),
        "{test_name}: the auto-paused session really plays again"
    );
    assert_ne!(
        playback_of(&paused),
        PlaybackState::Playing,
        "{test_name}: the user's session is never resumed"
    );
    assert_eq!(Windowing::power_refresh(true), "screen");
    assert!(Windowing::auto_paused_sessions(TEST_WINDOW.to_owned()).is_empty());

    // Phase 2: with `pause_minimized` off, a playing session keeps playing
    // while the window is away, so only the system stays awake (`SLEEP`).
    Windowing::set_pause_minimized(TEST_WINDOW.to_owned(), false);
    assert_eq!(
        Windowing::session_away(TEST_WINDOW.to_owned(), true).paused,
        Vec::<String>::new(),
        "{test_name}: with the setting off nothing is paused"
    );
    assert_eq!(
        playback_of(&playing),
        PlaybackState::Playing,
        "{test_name}: the session keeps playing while away"
    );
    assert_eq!(
        Windowing::power_refresh(true),
        "sleep",
        "{test_name}: a playing session out of sight keeps only the system awake"
    );
    assert_eq!(Windowing::session_away(TEST_WINDOW.to_owned(), false).resumed, Vec::<String>::new());
    assert_eq!(
        Windowing::power_refresh(true),
        "screen",
        "{test_name}: back in sight the screen is held again"
    );

    // Nothing plays any more: the assertion is let go.
    for id in sessions.ids.clone() {
        let _ = engine_handle().close_session(&id);
        wait_for_closed(&id, test_name);
    }
    sessions.ids.clear();
    Windowing::set_window_sessions(TEST_WINDOW.to_owned(), Vec::new());
    assert_eq!(
        Windowing::power_refresh(true),
        "none",
        "{test_name}: no playing session, no assertion"
    );
    assert_eq!(Windowing::power_mode(), "none");
}

fn manual_pause_while_away(clip: &str, test_name: &str) {
    // M10: the app pauses the cell when the window goes away, the user pauses
    // it again while minimized (an explicit pause command in the shell), and
    // the window coming back must leave it paused.
    //
    // N9: the sessions this phase opens are closed by the guard's `Drop`, and
    // the test asserts they really left the roster — no `ids.clear()` that
    // throws away the only handle to a live session.
    let window = "rust-test-sessions-manual";
    let mut sessions = TestSessions::new();
    let playing = sessions.open(clip, true, test_name);
    wait_for_stable_playing(&playing, test_name);
    Windowing::set_pause_minimized(window.to_owned(), true);
    Windowing::set_window_sessions(window.to_owned(), vec![playing.clone()]);

    let away = Windowing::session_away(window.to_owned(), true);
    assert_eq!(away.paused, [playing.clone()]);
    assert!(wait_for_playback(&playing, PlaybackState::Paused));

    // The user's explicit pause goes through the same two calls the shell
    // makes: the engine's pause and `Windowing.noteManualPause`.
    let _ = engine_handle()
        .session(&playing)
        .expect("the session is open")
        .pause();
    Windowing::note_manual_pause(window.to_owned(), playing.clone());
    assert!(
        Windowing::auto_paused_sessions(window.to_owned()).is_empty(),
        "{test_name}: the cell is no longer the app's to resume"
    );

    let back = Windowing::session_away(window.to_owned(), false);
    assert!(back.resumed.is_empty(), "{test_name}: nothing is resumed");
    assert_ne!(
        playback_of(&playing),
        PlaybackState::Playing,
        "{test_name}: the cell stays paused after the manual pause"
    );

    Windowing::forget_window(window.to_owned());
    // The guard closes the session it opened (no `clear()`): assert the close
    // really happened, in the roster, after the guard goes away.
    drop(sessions);
    wait_for_closed(&playing, test_name);
}

fn two_windows_pause_their_own_sessions(clip: &str, test_name: &str) {
    // Review N3: two windows, two sessions, one owner each. Minimizing window
    // A pauses only A's session and leaves B's playing; restoring A resumes
    // only A's; B's own away transition still works and never touched A's.
    let window_a = "rust-test-sessions-window-a";
    let window_b = "rust-test-sessions-window-b";
    let mut sessions = TestSessions::new();
    let first = sessions.open(clip, true, test_name);
    let second = sessions.open(clip, true, test_name);
    wait_for_stable_playing(&first, test_name);
    wait_for_stable_playing(&second, test_name);

    Windowing::set_pause_minimized(window_a.to_owned(), true);
    Windowing::set_pause_minimized(window_b.to_owned(), true);
    Windowing::set_window_sessions(window_a.to_owned(), vec![first.clone()]);
    Windowing::set_window_sessions(window_b.to_owned(), vec![second.clone()]);

    // A goes away: only A's session pauses.
    let away_a = Windowing::session_away(window_a.to_owned(), true);
    assert_eq!(
        away_a.paused,
        [first.clone()],
        "{test_name}: window A pauses exactly its own session"
    );
    assert!(
        wait_for_playback(&first, PlaybackState::Paused),
        "{test_name}: window A's session really paused"
    );
    assert_eq!(
        playback_of(&second),
        PlaybackState::Playing,
        "{test_name}: window B's session keeps playing while A is away"
    );
    assert_eq!(
        Windowing::auto_paused_sessions(window_a.to_owned()),
        [first.clone()]
    );
    assert!(
        Windowing::auto_paused_sessions(window_b.to_owned()).is_empty(),
        "{test_name}: window B has nothing to resume"
    );

    // A comes back: only A's session resumes.
    let back_a = Windowing::session_away(window_a.to_owned(), false);
    assert_eq!(back_a.resumed, [first.clone()]);
    assert!(
        wait_for_playback(&first, PlaybackState::Playing),
        "{test_name}: window A's session really plays again"
    );
    assert_eq!(
        playback_of(&second),
        PlaybackState::Playing,
        "{test_name}: window B's session was untouched by A's round trip"
    );

    // B's own away transition works and leaves A alone.
    let away_b = Windowing::session_away(window_b.to_owned(), true);
    assert_eq!(away_b.paused, [second.clone()]);
    assert!(
        wait_for_playback(&second, PlaybackState::Paused),
        "{test_name}: window B's session really paused"
    );
    assert_eq!(
        playback_of(&first),
        PlaybackState::Playing,
        "{test_name}: window A's session keeps playing while B is away"
    );
    assert_eq!(
        Windowing::session_away(window_b.to_owned(), false).resumed,
        [second.clone()]
    );

    Windowing::forget_window(window_a.to_owned());
    Windowing::forget_window(window_b.to_owned());
    // The guard closes both; assert the roster no longer holds them.
    drop(sessions);
    wait_for_closed(&first, test_name);
    wait_for_closed(&second, test_name);
}

impl TestSessions {
    /// No sessions yet; the guard closes what `open` added.
    fn new() -> Self {
        Self { ids: Vec::new() }
    }
}
