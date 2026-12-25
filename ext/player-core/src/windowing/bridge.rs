//! The `Windowing` module TSX imports: the app's one owner of the window
//! title, the display-sleep assertion, the cursor policy and the
//! `pause_minimized` bookkeeping.
//!
//! Why Rust owns it (SPEC §10.6, §10.7): the assertion must outlive a TSX hot
//! reload and be released exactly once, and `NSCursor`'s `hide`/`unhide` are
//! reference counted process-wide — a stale component must not be able to
//! unbalance them. The module state lives here in `OnceLock` scope, like the
//! engine's, and every transition answers the *actions* it decided on, so
//! TSX only applies them to its windows.
//!
//! The playing count is read from the engine's roster, never passed in from
//! a render: a pause or a close elsewhere in the app cannot leave the Mac
//! kept awake by a stale count.
//!
//! Cursor calls are scheduled on the platform's main thread
//! (`ModuleCx::run_on_main_thread`, `nsh-core-0.10.1/src/element/module.rs`)
//! because AppKit requires it; the report of that run is available through
//! [`Windowing::cursor_state`] (`last_apply_on_main_thread`) so a native test
//! can prove the AppKit call really ran there.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

use nsh_core::prelude::*;

use super::cursor::{CursorContext, CursorHidePolicy, CursorIdleAction};
use super::minimize::{MinimizeOutcome, PauseMinimized, SessionPlayback};
use super::power::{INHIBIT_REASON, KeepAwake, KeepAwakeMode, keep_awake_mode};
use super::title::{TitleInput, WindowTitleController, WindowTitleUpdate};
use crate::engine::PlaybackState;
use crate::engine::engine_handle;

#[cfg(target_os = "macos")]
use crate::platform::macos::cursor as platform_cursor;
#[cfg(target_os = "macos")]
use crate::platform::macos::power::IOKitPowerAssertions;

#[cfg(target_os = "macos")]
type PlatformPower = IOKitPowerAssertions;
#[cfg(not(target_os = "macos"))]
type PlatformPower = super::power::NoopPowerAssertions;

/// The whole windowing state, owned by this module for the app's life.
struct WindowingState {
    title: WindowTitleController,
    power: KeepAwake<PlatformPower>,
    cursor: CursorHidePolicy,
    pause: PauseMinimized,
    inhibit_screensaver: bool,
}

static STATE: OnceLock<Mutex<WindowingState>> = OnceLock::new();

/// How many AppKit cursor calls ran (and where they ran).
static CURSOR_APPLY_COUNT: AtomicU64 = AtomicU64::new(0);
static CURSOR_APPLY_ON_MAIN_THREAD: AtomicBool = AtomicBool::new(false);

fn platform_power() -> PlatformPower {
    #[cfg(target_os = "macos")]
    {
        IOKitPowerAssertions::new(INHIBIT_REASON)
    }
    #[cfg(not(target_os = "macos"))]
    {
        super::power::NoopPowerAssertions
    }
}

fn state() -> MutexGuard<'static, WindowingState> {
    STATE
        .get_or_init(|| {
            Mutex::new(WindowingState {
                title: WindowTitleController::default(),
                power: KeepAwake::new(platform_power()),
                cursor: CursorHidePolicy::default(),
                pause: PauseMinimized::default(),
                inhibit_screensaver: true,
            })
        })
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What the cursor policy decided and where the AppKit call ran.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct CursorStateView {
    /// Whether the setting (`misc/mouse_hide`) is on.
    pub enabled: bool,
    /// Whether the app hid the cursor and has not shown it again.
    pub hidden: bool,
    /// The idle timeout in milliseconds.
    pub timeout_ms: u32,
    /// How many times the app hid the cursor.
    pub hide_calls: u64,
    /// How many times it showed it again (always hides minus `hidden`).
    pub unhide_calls: u64,
    /// Whether a video plays.
    pub playing: bool,
    /// Whether the pointer rests on the video area.
    pub pointer_over_video: bool,
    /// Whether the window is away (minimized or hidden).
    pub window_away: bool,
    /// How many AppKit cursor calls the platform ran.
    pub apply_count: u64,
    /// Whether the last of them ran on the main thread (AppKit's requirement).
    pub last_apply_on_main_thread: bool,
    /// Whether the caller should restart the idle timer after this tick (the
    /// pointer rests on controls kept up for it).
    pub restart_timer: bool,
}

impl CursorStateView {
    fn of(policy: &CursorHidePolicy) -> Self {
        let context = policy.context();
        Self {
            enabled: policy.enabled(),
            hidden: policy.is_hidden(),
            timeout_ms: policy.timeout_ms(),
            hide_calls: policy.hide_calls(),
            unhide_calls: policy.unhide_calls(),
            playing: context.playing,
            pointer_over_video: context.pointer_over_video,
            window_away: context.window_away,
            apply_count: CURSOR_APPLY_COUNT.load(Ordering::Relaxed),
            last_apply_on_main_thread: CURSOR_APPLY_ON_MAIN_THREAD.load(Ordering::Relaxed),
            restart_timer: false,
        }
    }
}

/// Runs the AppKit call on the platform's main thread and waits for it, so the
/// state a caller gets back already counts the call and says where it ran.
/// AppKit's cursor methods must be on the main thread; a pure headless run has
/// none, and the platform layer refuses there (the counters still record the
/// attempt, off the main thread, which is what a test then sees).
async fn schedule_cursor(hidden: bool) {
    let _ = run_on_main_thread(move || {
            #[cfg(target_os = "macos")]
            let report = platform_cursor::apply(hidden);
            #[cfg(not(target_os = "macos"))]
            let report = {
                let _ = hidden;
                false
            };
            CURSOR_APPLY_ON_MAIN_THREAD.store(report, Ordering::Relaxed);
            CURSOR_APPLY_COUNT.fetch_add(1, Ordering::Relaxed);
    })
    .await;
}

fn apply_power(st: &mut WindowingState, playing_count: u32) -> KeepAwakeMode {
    let mode = keep_awake_mode(st.inhibit_screensaver, playing_count, st.pause.is_away());
    st.power.set_mode(mode);
    mode
}

/// The sessions as the engine has them right now.
fn session_playbacks() -> Vec<SessionPlayback> {
    engine_handle()
        .roster()
        .sessions
        .iter()
        .map(|snapshot| SessionPlayback {
            id: snapshot.id.clone(),
            playing: snapshot.playback == PlaybackState::Playing,
        })
        .collect()
}

/// The windowing module: titles, the display-sleep assertion, the cursor and
/// pausing while the window is away.
#[module]
pub struct Windowing;

#[module]
impl Windowing {
    // ---------------------------------------------------------------- title

    /// The app's name in a title without a playlist (default `NativePlayer`).
    pub fn set_app_name(name: String) -> String {
        let mut st = state();
        st.title.set_app_name(name);
        st.title.app_name().to_owned()
    }

    /// Turns the video's name in the title on or off (`View` menu upstream)
    /// and reports the title to push when it changed.
    pub fn set_video_title_enabled(enabled: bool) -> Option<WindowTitleUpdate> {
        state().title.set_video_title_enabled(enabled)
    }

    /// Composes the window title from the cells, Single Mode's big one, the
    /// playlist file and its changes. `null` when the window already shows
    /// it: tell the window only of a change.
    pub fn update_title(input: TitleInput) -> Option<WindowTitleUpdate> {
        state().title.update(&input)
    }

    /// The plain title the window should show right now.
    pub fn display_title() -> String {
        state().title.display_title()
    }

    // ---------------------------------------------------------------- power

    /// Applies the display-sleep policy for what the engine plays right now,
    /// with the user's `player/inhibit_screensaver` setting. Answers the mode
    /// (`none`, `sleep`, `screen`).
    pub fn power_refresh(inhibit_screensaver: bool) -> String {
        let playing_count = engine_handle()
            .roster()
            .sessions
            .iter()
            .filter(|snapshot| snapshot.playback == PlaybackState::Playing)
            .count() as u32;

        let mut st = state();
        st.inhibit_screensaver = inhibit_screensaver;
        apply_power(&mut st, playing_count).as_str().to_owned()
    }

    /// The mode the process holds right now.
    pub fn power_mode() -> String {
        state().power.mode().as_str().to_owned()
    }

    /// Lets go of the assertion (quitting, or the setting turned off).
    pub fn power_release() -> String {
        let mut st = state();
        st.power.set_mode(KeepAwakeMode::None);
        st.power.mode().as_str().to_owned()
    }

    /// What mode a playing count, window state and setting would hold
    /// (upstream's `ScreensaverManager._mode`), without touching the machine.
    pub fn keep_awake_mode(
        inhibit_screensaver: bool,
        playing_count: u32,
        is_away: bool,
    ) -> String {
        keep_awake_mode(inhibit_screensaver, playing_count, is_away)
            .as_str()
            .to_owned()
    }

    // --------------------------------------------------------------- cursor

    /// Sets the cursor setting (`misc/mouse_hide`) and its idle timeout in
    /// milliseconds. Turning it off shows a hidden cursor at once.
    pub async fn cursor_configure(enabled: bool, timeout_ms: u32) -> CursorStateView {
        let show = {
            let mut st = state();
            let action = st.cursor.configure(enabled, timeout_ms);
            action == super::cursor::CursorAction::Unhide
        };
        if show {
            schedule_cursor(false).await;
        }
        CursorStateView::of(&state().cursor)
    }

    /// Reports what the pointer and the window are doing: playback started or
    /// paused, the pointer moved onto or off the video, a modal opened, the
    /// window blurred, minimized or hidden.
    ///
    /// A context that no longer allows hiding shows the cursor at once, so a
    /// blur, a minimize or a modal never leaves it invisible.
    pub async fn cursor_context(context: CursorContext) -> CursorStateView {
        let show = {
            let mut st = state();
            let action = st.cursor.set_context(context);
            action == super::cursor::CursorAction::Unhide
        };
        if show {
            schedule_cursor(false).await;
        }
        CursorStateView::of(&state().cursor)
    }

    /// The idle timer fired: hides the cursor when it may (and stops the
    /// timer), or asks for the timer to be restarted when the pointer rests on
    /// a video's controls kept up for it (upstream `mouse_timer.start()` in
    /// `hide_cursor`). `restart_timer` in the answer says which.
    pub async fn cursor_idle() -> CursorStateView {
        let action = {
            let mut st = state();
            st.cursor.on_idle()
        };
        if action == CursorIdleAction::Hide {
            schedule_cursor(true).await;
        }
        let mut view = CursorStateView::of(&state().cursor);
        view.restart_timer = action == CursorIdleAction::RestartTimer;
        view
    }

    /// Pointer movement, a wheel, a press, a context menu or a key: shows the
    /// cursor at once when it was hidden, and the caller restarts the timer.
    pub async fn cursor_activity() -> CursorStateView {
        let show = {
            let mut st = state();
            let action = st.cursor.on_activity();
            action == super::cursor::CursorAction::Unhide
        };
        if show {
            schedule_cursor(false).await;
        }
        CursorStateView::of(&state().cursor)
    }

    /// Shows the cursor whatever the context (the window closed, the app is
    /// quitting): one balanced `unhide` when it is ours to show.
    pub async fn cursor_force_show() -> CursorStateView {
        let show = {
            let mut st = state();
            let action = st.cursor.force_show();
            action == super::cursor::CursorAction::Unhide
        };
        if show {
            schedule_cursor(false).await;
        }
        CursorStateView::of(&state().cursor)
    }

    /// The cursor policy's state and counters (a test's and the preview's
    /// read-only view).
    pub fn cursor_state() -> CursorStateView {
        CursorStateView::of(&state().cursor)
    }

    // --------------------------------------------- away / pause_minimized

    /// Turns `playlist/pause_minimized` on or off for this playlist.
    pub fn set_pause_minimized(enabled: bool) {
        let mut st = state();
        st.pause.set_enabled(enabled);
        let playing_count = playing_sessions() as u32;
        apply_power(&mut st, playing_count);
    }

    /// Whether `pause_minimized` is on.
    pub fn is_pause_minimized() -> bool {
        state().pause.enabled()
    }

    /// The window went away or came back (`away_changed` upstream): pauses the
    /// cells that were playing and remembers them, then plays only those again
    /// on return. Also moves the display-sleep assertion between `sleep` (away)
    /// and `screen` (in sight).
    pub fn session_away(is_away: bool) -> MinimizeOutcome {
        let sessions = session_playbacks();

        let mut st = state();
        let outcome = st.pause.on_away(is_away, &sessions);

        for id in &outcome.paused {
            if let Ok(session) = engine_handle().session(id) {
                let _ = session.pause();
            }
        }
        for id in &outcome.resumed {
            if let Ok(session) = engine_handle().session(id) {
                let _ = session.play();
            }
        }

        let playing_count = playing_sessions() as u32;
        apply_power(&mut st, playing_count);

        outcome
    }

    /// Whether the window is away right now.
    pub fn is_away() -> bool {
        state().pause.is_away()
    }

    /// The sessions the app paused by itself and would play again on return.
    pub fn auto_paused_sessions() -> Vec<String> {
        state().pause.auto_paused().to_vec()
    }

    /// The user paused this session by hand: it is not the app's to resume.
    pub fn note_manual_pause(session_id: String) {
        state().pause.on_manual_pause(&session_id);
    }

    /// Forgets what was auto-paused: nothing starts again on return (upstream
    /// `forget_minimize_pause`, for the media keys).
    pub fn forget_minimize_pause() {
        state().pause.forget();
    }

    // ------------------------------------------------------------- shutdown

    /// Lets go of everything the app holds: the power assertion and the cursor.
    /// Call it from the app's `quit` listener; it makes no blocking call.
    pub async fn shutdown() -> CursorStateView {
        let show = {
            let mut st = state();
            st.power.set_mode(KeepAwakeMode::None);
            let action = st.cursor.force_show();
            action == super::cursor::CursorAction::Unhide
        };
        if show {
            schedule_cursor(false).await;
        }
        CursorStateView::of(&state().cursor)
    }
}

/// How many sessions the engine has playing (the screen-saver count upstream:
/// `video_blocks.unpaused`).
fn playing_sessions() -> usize {
    engine_handle()
        .roster()
        .sessions
        .iter()
        .filter(|snapshot| snapshot.playback == PlaybackState::Playing)
        .count()
}
