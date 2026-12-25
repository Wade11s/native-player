//! The `Windowing` module TSX imports: the app's one owner of the window
//! titles, the display-sleep assertion, the cursor policy and the
//! `pause_minimized` bookkeeping.
//!
//! Why Rust owns it (SPEC §10.6, §10.7): the assertion must outlive a TSX hot
//! reload and be released exactly once, and `NSCursor`'s `hide`/`unhide` are
//! reference counted process-wide — a stale component must not be able to
//! unbalance them. The module state lives here in `OnceLock` scope, like the
//! engine's, and every transition answers the *actions* it decided on, so
//! TSX only applies them to its windows.
//!
//! What is **per window** and what is **process-wide** (issue #14 review M4):
//!
//! - per window (`window_id`, the shell's `Window` id, `"main"` by default):
//!   the title controller (its own change-only memory and `[*]` state), the
//!   `pause_minimized` reducer (away state and the auto-paused set) and the
//!   cells' layout visibility;
//! - process-wide: the display-sleep assertion (the Mac is one machine; the
//!   mode is `SLEEP` while *every* tracked window is away) and the cursor
//!   accounting (`NSCursor`'s hide count is process-wide by definition).
//!
//! The playing count is read from the engine's roster, never passed in from
//! a render: a pause or a close elsewhere in the app cannot leave the Mac
//! kept awake by a stale count.
//!
//! Cursor calls are scheduled on the platform's main thread
//! (`ModuleCx::run_on_main_thread`, `nsh-core-0.10.1/src/element/module.rs`)
//! because AppKit requires it. The executor in [`super::cursor`] owns the
//! accounting: the policy holds the *intent*, the executor keeps the shadow of
//! what AppKit really has, and a transition commits only when the dispatched
//! call reports it ran (review H1). A dropped or refused dispatch therefore
//! leaves both sides alone instead of recording a call that never happened,
//! and each task reconciles to the **latest** intent, so a hide queued before
//! a newer show cannot hide the pointer behind it.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

use nsh_core::prelude::*;

use super::cursor::{
    CursorBackend, CursorContext, CursorExecutor, CursorHidePolicy, CursorIdleAction,
};
use super::minimize::{MinimizeOutcome, PauseMinimized, SessionPlayback};
use super::power::{INHIBIT_REASON, KeepAwake, KeepAwakeMode, keep_awake_mode};
use super::title::{DEFAULT_APP_NAME, TitleInput, WindowTitleController, WindowTitleUpdate};
use super::cell_visible;
use crate::engine::{PlaybackState, SessionSnapshot};
use crate::engine::engine_handle;
use crate::render::sources;

#[cfg(target_os = "macos")]
use crate::platform::macos::cursor as platform_cursor;
#[cfg(target_os = "macos")]
use crate::platform::macos::power::IOKitPowerAssertions;

#[cfg(target_os = "macos")]
type PlatformPower = IOKitPowerAssertions;
#[cfg(not(target_os = "macos"))]
type PlatformPower = super::power::NoopPowerAssertions;

/// The app's cursor calls. `apply` reports whether AppKit really ran them; the
/// counters keep the native proof (`lastApplyOnMainThread`).
#[derive(Debug, Clone, Copy, Default)]
pub struct PlatformCursor;

impl CursorBackend for PlatformCursor {
    fn apply(&mut self, hidden: bool) -> bool {
        #[cfg(target_os = "macos")]
        let ran = platform_cursor::apply(hidden);
        #[cfg(not(target_os = "macos"))]
        let ran = {
            let _ = hidden;
            false
        };
        CURSOR_APPLY_ON_MAIN_THREAD.store(ran, Ordering::Relaxed);
        CURSOR_APPLY_COUNT.fetch_add(1, Ordering::Relaxed);
        ran
    }
}

/// One window's own state. A second window (or a test's controller) never
/// shares a title's change-only memory or another window's auto-paused cells.
struct WindowState {
    title: WindowTitleController,
    pause: PauseMinimized,
    /// The cells the layout shows (`cell id` → visible in the layout). The cell
    /// id is the `sourceId` its per-cell `gpuView` binds (ADR 0001).
    cells: BTreeMap<String, bool>,
}

impl WindowState {
    fn new(app_name: &str) -> Self {
        Self {
            title: WindowTitleController::new(app_name),
            pause: PauseMinimized::default(),
            cells: BTreeMap::new(),
        }
    }
}

/// The whole windowing state, owned by this module for the app's life.
struct WindowingState {
    app_name: String,
    windows: BTreeMap<String, WindowState>,
    power: KeepAwake<PlatformPower>,
    cursor: CursorExecutor<PlatformCursor>,
    inhibit_screensaver: bool,
}

static STATE: OnceLock<Mutex<WindowingState>> = OnceLock::new();

/// How many AppKit cursor calls the platform ran (and where they ran).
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
                app_name: DEFAULT_APP_NAME.to_owned(),
                windows: BTreeMap::new(),
                power: KeepAwake::new(platform_power()),
                cursor: CursorExecutor::new(CursorHidePolicy::default(), PlatformCursor),
                inhibit_screensaver: true,
            })
        })
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl WindowingState {
    /// This window's state, created on first use.
    fn window(&mut self, window_id: &str) -> &mut WindowState {
        if !self.windows.contains_key(window_id) {
            let state = WindowState::new(&self.app_name);
            self.windows.insert(window_id.to_owned(), state);
        }
        self.windows
            .get_mut(window_id)
            .expect("the window was just inserted")
    }

    /// Whether the window is away (minimized or hidden); an unknown window is
    /// in sight.
    fn window_away(&self, window_id: &str) -> bool {
        self.windows
            .get(window_id)
            .is_some_and(|window| window.pause.is_away())
    }

    /// Whether *no* tracked window is in sight: the display-sleep machine's
    /// "away" (with no windows at all, nothing is away — the app is starting).
    fn all_windows_away(&self) -> bool {
        !self.windows.is_empty()
            && self
                .windows
                .values()
                .all(|window| window.pause.is_away())
    }

    /// Applies the display-sleep policy for the playing count and the window
    /// states, and answers the mode stored afterwards.
    fn refresh_power(&mut self, playing_count: u32) -> KeepAwakeMode {
        let mode = keep_awake_mode(
            self.inhibit_screensaver,
            playing_count,
            self.all_windows_away(),
        );
        self.power.set_mode(mode);
        // A refused switch keeps the old mode held (its retry is the next
        // refresh with the same target), so answer what is really held.
        self.power.mode()
    }

    /// Tells every cell of `window_id` what it should render now.
    fn apply_cell_visibility(&mut self, window_id: &str) {
        let away = self.window_away(window_id);
        let Some(window) = self.windows.get(window_id) else {
            return;
        };
        for (cell_id, visible_in_layout) in &window.cells {
            let visible = cell_visible(away, *visible_in_layout);
            // The render worker is the one place that maps this to
            // `skip_rendering`; only an open source is touched.
            if let Some(source) = sources().get(cell_id) {
                source.set_visible(visible);
            }
        }
    }
}

/// What the cursor policy decided and where the AppKit call ran.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct CursorStateView {
    /// Whether the setting (`misc/mouse_hide`) is on.
    pub enabled: bool,
    /// Whether the policy hid the cursor and has not shown it again.
    pub hidden: bool,
    /// Whether AppKit's pointer is really hidden by the app (the executor's
    /// shadow: it only becomes `true` after a successful main-thread call).
    pub appkit_hidden: bool,
    /// How many platform calls could not run (a diagnostic).
    pub failed_calls: u64,
    /// The idle timeout in milliseconds.
    pub timeout_ms: u32,
    /// How many times the policy hid the cursor.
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
    fn of(executor: &CursorExecutor<PlatformCursor>) -> Self {
        let policy = executor.policy();
        let context = policy.context();
        Self {
            enabled: policy.enabled(),
            hidden: policy.is_hidden(),
            appkit_hidden: executor.appkit_hidden(),
            failed_calls: executor.failed_calls(),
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

/// Brings AppKit to the cursor policy's latest intent on the main thread and
/// answers the state afterwards.
///
/// The dispatched closure re-reads the intent and the AppKit shadow under the
/// lock, so it is order independent: a task queued for an older transition
/// reconciles to whatever the app wants *now*, and a hide can never land after
/// a newer show. A dispatch that never ran (`MainThreadError::Dropped`) or a
/// platform call that could not run leaves both sides untouched and
/// `needs_reconcile() == true`; one retry covers a single dropped task, and the
/// next cursor call covers the rest.
async fn commit_cursor() -> CursorStateView {
    for _ in 0..2 {
        if !state().cursor.needs_reconcile() {
            break;
        }
        let _ = run_on_main_thread(|| {
            let mut st = state();
            st.cursor.reconcile()
        })
        .await;
    }
    CursorStateView::of(&state().cursor)
}

/// The sessions as the engine has them right now.
fn session_playbacks() -> Vec<SessionPlayback> {
    session_playbacks_of(&engine_handle().roster().sessions)
}

fn session_playbacks_of(sessions: &[SessionSnapshot]) -> Vec<SessionPlayback> {
    sessions
        .iter()
        .map(|snapshot| SessionPlayback {
            id: snapshot.id.clone(),
            playing: snapshot.playback == PlaybackState::Playing,
        })
        .collect()
}

/// How many sessions the engine has playing (the screen-saver count upstream:
/// `video_blocks.unpaused`).
fn playing_sessions() -> u32 {
    u32::try_from(
        engine_handle()
            .roster()
            .sessions
            .iter()
            .filter(|snapshot| snapshot.playback == PlaybackState::Playing)
            .count(),
    )
    .unwrap_or(u32::MAX)
}

/// The windowing module: titles, the display-sleep assertion, the cursor, the
/// cells' visibility and pausing while the window is away.
#[module]
pub struct Windowing;

#[module]
impl Windowing {
    // ---------------------------------------------------------------- title

    /// The app's name in a title without a playlist (default `NativePlayer`).
    /// Applies to every window, existing and future.
    pub fn set_app_name(name: String) -> String {
        let mut st = state();
        st.app_name = name;
        let app_name = st.app_name.clone();
        for window in st.windows.values_mut() {
            window.title.set_app_name(&app_name);
        }
        app_name
    }

    /// Turns the video's name in the title on or off (`View` menu upstream)
    /// for one window and reports the title to push when it changed.
    pub fn set_video_title_enabled(
        window_id: String,
        enabled: bool,
    ) -> Option<WindowTitleUpdate> {
        state().window(&window_id).title.set_video_title_enabled(enabled)
    }

    /// Composes the window title from the cells, Single Mode's big one, the
    /// playlist file and its changes. `null` when the window already shows
    /// it: tell the window only of a change.
    pub fn update_title(window_id: String, input: TitleInput) -> Option<WindowTitleUpdate> {
        state().window(&window_id).title.update(&input)
    }

    /// The plain title the window should show right now.
    pub fn display_title(window_id: String) -> String {
        state().window(&window_id).title.display_title()
    }

    /// Forgets one window's title and `pause_minimized` state (its window
    /// closed). The power assertion and the cursor stay process-wide.
    pub fn forget_window(window_id: String) {
        let mut st = state();
        st.windows.remove(&window_id);
        let playing_count = playing_sessions();
        st.refresh_power(playing_count);
    }

    // ---------------------------------------------------------------- power

    /// Applies the display-sleep policy for what the engine plays right now,
    /// with the user's `player/inhibit_screensaver` setting. Answers the mode
    /// (`none`, `sleep`, `screen`) **held** afterwards: a switch the system
    /// refused keeps the previous mode held and is retried by the next refresh
    /// with the same target (module `windowing::power`, M1).
    pub fn power_refresh(inhibit_screensaver: bool) -> String {
        let playing_count = playing_sessions();
        let mut st = state();
        st.inhibit_screensaver = inhibit_screensaver;
        st.refresh_power(playing_count).as_str().to_owned()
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
        let _ = {
            let mut st = state();
            st.cursor.policy_mut().configure(enabled, timeout_ms)
        };
        commit_cursor().await
    }

    /// Reports what the pointer and the window are doing: playback started or
    /// paused, the pointer moved onto or off the video, a modal opened, the
    /// window blurred, minimized or hidden.
    ///
    /// A context that no longer allows hiding shows the cursor at once, so a
    /// blur, a minimize or a modal never leaves it invisible.
    pub async fn cursor_context(context: CursorContext) -> CursorStateView {
        let _ = {
            let mut st = state();
            st.cursor.policy_mut().set_context(context)
        };
        commit_cursor().await
    }

    /// The idle timer fired: hides the cursor when it may (and stops the
    /// timer), or asks for the timer to be restarted when the pointer rests on
    /// a video's controls kept up for it (upstream `mouse_timer.start()` in
    /// `hide_cursor`). `restart_timer` in the answer says which.
    pub async fn cursor_idle() -> CursorStateView {
        let action = {
            let mut st = state();
            st.cursor.policy_mut().on_idle()
        };
        let mut view = commit_cursor().await;
        view.restart_timer = action == CursorIdleAction::RestartTimer;
        view
    }

    /// Pointer movement, a wheel, a press, a context menu or a key: shows the
    /// cursor at once when it was hidden, and the caller restarts the timer.
    pub async fn cursor_activity() -> CursorStateView {
        let _ = {
            let mut st = state();
            st.cursor.policy_mut().on_activity()
        };
        commit_cursor().await
    }

    /// Shows the cursor whatever the context (the window closed, the app is
    /// quitting): one balanced `unhide` when it is ours to show.
    pub async fn cursor_force_show() -> CursorStateView {
        let _ = {
            let mut st = state();
            st.cursor.policy_mut().force_show()
        };
        commit_cursor().await
    }

    /// The cursor policy's state and counters (a test's and the preview's
    /// read-only view).
    pub fn cursor_state() -> CursorStateView {
        CursorStateView::of(&state().cursor)
    }

    // --------------------------------------------- away / pause_minimized

    /// Turns `playlist/pause_minimized` on or off for this window.
    pub fn set_pause_minimized(window_id: String, enabled: bool) {
        let playing_count = playing_sessions();
        let mut st = state();
        st.window(&window_id).pause.set_enabled(enabled);
        st.refresh_power(playing_count);
    }

    /// Whether `pause_minimized` is on for this window.
    pub fn is_pause_minimized(window_id: String) -> bool {
        state()
            .windows
            .get(&window_id)
            .is_some_and(|window| window.pause.enabled())
    }

    /// The window went away or came back (`away_changed` upstream): pauses the
    /// cells that were playing and remembers them, then plays only those again
    /// on return. Also moves the display-sleep assertion between `sleep` (every
    /// window away) and `screen` (one in sight), and applies the cells'
    /// visibility for this window.
    pub fn session_away(window_id: String, is_away: bool) -> MinimizeOutcome {
        let sessions = session_playbacks();

        let outcome = {
            let mut st = state();
            let outcome = st.window(&window_id).pause.on_away(is_away, &sessions);
            st.apply_cell_visibility(&window_id);
            outcome
        };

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

        let playing_count = playing_sessions();
        state().refresh_power(playing_count);

        outcome
    }

    /// Whether this window is away right now.
    pub fn is_away(window_id: String) -> bool {
        state().window_away(&window_id)
    }

    /// Whether every tracked window is away (what the display-sleep policy
    /// counts as "nothing to watch").
    pub fn all_windows_away() -> bool {
        state().all_windows_away()
    }

    /// The sessions this window paused by itself and would play again.
    pub fn auto_paused_sessions(window_id: String) -> Vec<String> {
        state()
            .windows
            .get(&window_id)
            .map(|window| window.pause.auto_paused().to_vec())
            .unwrap_or_default()
    }

    /// The user paused this session by hand: it is not the app's to resume.
    /// Every explicit pause in the shell goes through here (review M10), so a
    /// cell the app paused when the window went away stays paused if the user
    /// paused it again while minimized.
    pub fn note_manual_pause(window_id: String, session_id: String) {
        if let Some(window) = state().windows.get_mut(&window_id) {
            window.pause.on_manual_pause(&session_id);
        }
    }

    /// Forgets what was auto-paused for this window: nothing starts again on
    /// return (upstream `forget_minimize_pause`, for the media keys).
    pub fn forget_minimize_pause(window_id: String) {
        if let Some(window) = state().windows.get_mut(&window_id) {
            window.pause.forget();
        }
    }

    // --------------------------------------------------------- cell visibility

    /// The layout shows or hides one cell of `window_id`. The module combines
    /// it with the window's away state and drives the **render** visibility of
    /// the cell's source, so a hidden cell drains frames with `skip_rendering`
    /// and a cell coming back owes a frame at once (SPEC §8.5). Answers the
    /// cell's `visible` value, which is also what a per-cell `gpuView`'s
    /// `visible` prop gets (the cell id is its `sourceId`, ADR 0001).
    ///
    /// The renderer is untouched: this calls the existing
    /// `VideoSource::set_visible`, which already sends `skip_rendering = 1`
    /// with `block_for_target_time = 0` (review M5).
    pub fn set_cell_visibility(
        window_id: String,
        cell_id: String,
        visible_in_layout: bool,
    ) -> bool {
        let mut st = state();
        let away;
        {
            let window = st.window(&window_id);
            window.cells.insert(cell_id.clone(), visible_in_layout);
            away = window.pause.is_away();
        }
        let visible = cell_visible(away, visible_in_layout);
        if let Some(source) = sources().get(&cell_id) {
            source.set_visible(visible);
        }
        visible
    }

    /// The cell's `visible` value (the same rule as the renderer's), `false`
    /// for a cell the window never reported.
    pub fn cell_visibility(window_id: String, cell_id: String) -> bool {
        let st = state();
        let away = st.window_away(&window_id);
        st.windows
            .get(&window_id)
            .and_then(|window| window.cells.get(&cell_id).copied())
            .is_some_and(|visible_in_layout| cell_visible(away, visible_in_layout))
    }

    // ------------------------------------------------------------- shutdown

    /// Lets go of everything the app holds: the power assertion and the cursor.
    /// Call it from the app's `quit` listener; it makes no blocking call.
    ///
    /// The executor's `Drop` is the fallback behind this call for an engine
    /// torn down without it (review H1): whoever owns the state shows the
    /// pointer once when going away.
    pub async fn shutdown() -> CursorStateView {
        {
            let mut st = state();
            st.power.set_mode(KeepAwakeMode::None);
            st.cursor.policy_mut().force_show();
        }
        commit_cursor().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windowing::minimize::SessionPlayback;

    fn sessions(states: &[(&str, bool)]) -> Vec<SessionPlayback> {
        states
            .iter()
            .map(|(id, playing)| SessionPlayback {
                id: (*id).to_owned(),
                playing: *playing,
            })
            .collect()
    }

    #[test]
    fn window_state_is_keyed_by_window_id() {
        // Two windows never share a title's change-only memory (M4): the first
        // update of each is a change, and the second window is not told about
        // the first's title.
        let mut first = WindowState::new("NativePlayer");
        let mut second = WindowState::new("NativePlayer");
        let input = TitleInput {
            blocks: vec![super::super::title::TitleBlockInput {
                id: "one".to_owned(),
                title: Some("Sunset".to_owned()),
                uri_name: "clip.mp4".to_owned(),
            }],
            ..TitleInput::default()
        };

        assert!(first.title.update(&input).is_some());
        assert!(first.title.update(&input).is_none(), "the first window knows it");
        assert!(
            second.title.update(&input).is_some(),
            "the second window hears its own first title"
        );
        assert_eq!(first.title.display_title(), "Sunset - NativePlayer");
        assert_eq!(second.title.display_title(), "Sunset - NativePlayer");

        // A different grid in the second window leaves the first alone.
        assert!(
            second
                .title
                .update(&TitleInput {
                    blocks: Vec::new(),
                    ..TitleInput::default()
                })
                .is_some()
        );
        assert_eq!(first.title.display_title(), "Sunset - NativePlayer");
        assert_eq!(second.title.display_title(), "NativePlayer");
    }

    #[test]
    fn the_display_sleep_away_state_is_every_window_away() {
        // One window in sight keeps the screen on; all of them away lets the
        // screen sleep while the system stays awake.
        let mut away = PauseMinimized::new(true);
        let mut in_sight = PauseMinimized::new(true);
        away.on_away(true, &sessions(&[]));
        in_sight.on_away(false, &sessions(&[]));

        assert_eq!(
            keep_awake_mode(true, 2, away.is_away()),
            KeepAwakeMode::Sleep
        );
        assert_eq!(
            keep_awake_mode(true, 2, in_sight.is_away()),
            KeepAwakeMode::Screen
        );
        assert!(
            !session_playbacks_of(&[]).iter().any(|session| session.playing),
            "no sessions, no playing count"
        );
    }
}
