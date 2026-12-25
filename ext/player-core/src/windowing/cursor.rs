//! Cursor auto-hide: the port of upstream GridPlayer's
//! `player/managers/mouse_hide.py`, as a policy that answers what to do at
//! each moment, with the AppKit call left to the platform
//! ([`crate::platform::macos::cursor`]).
//!
//! Upstream's rules, kept as they are:
//!
//! - The timer arms itself only with `misc/mouse_hide` on, for
//!   `misc/mouse_hide_timeout` seconds (5 by default, `settings.py`).
//! - On the tick, the cursor is left alone with no videos, while a modal is
//!   open, while the pointer rests on the List window (elsewhere than a
//!   video), and while the window is away (minimized or hidden — nothing is
//!   on screen to hide the pointer over).
//! - Resting on a video's controls kept up for the pointer **restarts** the
//!   timer instead of hiding (`is_overlay_kept_by_pointer`), so the controls
//!   stay usable.
//! - Any move, wheel, press, context menu or key shows the cursor at once and
//!   restarts the timer.
//! - Losing the focus (window blur, another app) shows it at once: the cursor
//!   is never left invisible over another app.
//!
//! `NSCursor.hide`/`unhide` are reference counted globally in AppKit, so this
//! machine is strictly balanced: `Hide` only while shown, `Unhide` only while
//! hidden, and the counters it keeps (`hide_calls`, `unhide_calls`) can always
//! be checked against `is_hidden`.

use nsh_core::prelude::*;

/// The default idle timeout in milliseconds (`misc/mouse_hide_timeout: 5` s
/// upstream).
pub const DEFAULT_HIDE_TIMEOUT_MS: u32 = 5_000;

/// The most a timer may be asked for (an hour: a nonsense setting must not
/// overflow a duration).
pub const MAX_HIDE_TIMEOUT_MS: u32 = 3_600_000;

/// What the pointer and playback are doing, as the policy sees them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, JsObject)]
pub struct CursorContext {
    /// At least one video plays (upstream hides only while cells play).
    pub playing: bool,
    /// The pointer rests on the video area.
    pub pointer_over_video: bool,
    /// The pointer rests on a video's controls, kept up for it.
    pub pointer_over_kept_overlay: bool,
    /// A modal dialog is open.
    pub modal_open: bool,
    /// The window is minimized or hidden (nothing on screen to hide over).
    pub window_away: bool,
    /// The window has the keyboard focus (another app's focus shows it).
    pub focused: bool,
}

impl Default for CursorContext {
    fn default() -> Self {
        Self {
            playing: false,
            pointer_over_video: false,
            pointer_over_kept_overlay: false,
            modal_open: false,
            window_away: false,
            focused: true,
        }
    }
}

/// What the timer tick asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorIdleAction {
    /// Hide the pointer now (and stop the timer).
    Hide,
    /// Show the pointer (it was hidden), then restart the timer.
    Unhide,
    /// Keep the timer running: the pointer rests on controls kept up for it.
    RestartTimer,
    /// Leave the pointer as it is and let the timer stop.
    Stop,
}

/// What a change of context or an activity asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorAction {
    /// Nothing to do.
    None,
    /// Hide the pointer.
    Hide,
    /// Show the pointer.
    Unhide,
}

/// The auto-hide policy: no clocks, no AppKit, only the decisions and the
/// counters that keep them balanced.
#[derive(Debug, Clone)]
pub struct CursorHidePolicy {
    enabled: bool,
    timeout_ms: u32,
    context: CursorContext,
    hidden: bool,
    hide_calls: u64,
    unhide_calls: u64,
}

impl Default for CursorHidePolicy {
    fn default() -> Self {
        Self::new(true, DEFAULT_HIDE_TIMEOUT_MS)
    }
}

impl CursorHidePolicy {
    /// A policy with the setting on and `timeout_ms` of idle before hiding.
    pub fn new(enabled: bool, timeout_ms: u32) -> Self {
        Self {
            enabled,
            timeout_ms: timeout_ms.min(MAX_HIDE_TIMEOUT_MS),
            context: CursorContext::default(),
            hidden: false,
            hide_calls: 0,
            unhide_calls: 0,
        }
    }

    /// Turns the setting on or off and sets the idle timeout. Turning it off
    /// shows the cursor at once.
    pub fn configure(&mut self, enabled: bool, timeout_ms: u32) -> CursorAction {
        self.enabled = enabled;
        self.timeout_ms = timeout_ms.min(MAX_HIDE_TIMEOUT_MS);
        if !enabled {
            return self.show();
        }
        CursorAction::None
    }

    /// Whether the setting is on.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// The idle timeout in milliseconds.
    pub fn timeout_ms(&self) -> u32 {
        self.timeout_ms
    }

    /// What the policy currently sees.
    pub fn context(&self) -> CursorContext {
        self.context
    }

    /// Whether the app hid the cursor and has not shown it again. Never `true`
    /// without a matching `hide` (AppKit's own hiding is not ours to touch).
    pub fn is_hidden(&self) -> bool {
        self.hidden
    }

    /// How many times the policy hid the cursor.
    pub fn hide_calls(&self) -> u64 {
        self.hide_calls
    }

    /// How many times it showed it again.
    pub fn unhide_calls(&self) -> u64 {
        self.unhide_calls
    }

    /// Whether the pointer may be hidden right now.
    fn can_hide(&self) -> bool {
        self.enabled
            && self.context.playing
            && self.context.pointer_over_video
            && !self.context.pointer_over_kept_overlay
            && !self.context.modal_open
            && !self.context.window_away
            && self.context.focused
    }

    fn hide(&mut self) -> CursorAction {
        if self.hidden {
            return CursorAction::None;
        }
        self.hidden = true;
        self.hide_calls += 1;
        CursorAction::Hide
    }

    fn show(&mut self) -> CursorAction {
        if !self.hidden {
            return CursorAction::None;
        }
        self.hidden = false;
        self.unhide_calls += 1;
        CursorAction::Unhide
    }

    /// New context (playback started or paused, the pointer moved onto or off
    /// the video, a modal opened, the window blurred, minimized or hidden).
    ///
    /// A context that no longer allows hiding shows the cursor at once: focus
    /// loss, a minimize and a modal while hidden always end with a visible
    /// pointer.
    pub fn set_context(&mut self, context: CursorContext) -> CursorAction {
        self.context = context;
        if self.hidden && !self.can_hide() {
            return self.show();
        }
        CursorAction::None
    }

    /// Pointer movement, a wheel, a press, a context menu or a key: shows the
    /// cursor if it was hidden (`show_cursor` upstream) and restarts the
    /// timer.
    pub fn on_activity(&mut self) -> CursorAction {
        self.show()
    }

    /// The idle timer fired (`hide_cursor` upstream).
    pub fn on_idle(&mut self) -> CursorIdleAction {
        if self.hidden {
            return CursorIdleAction::Stop;
        }

        if !self.enabled
            || !self.context.playing
            || self.context.modal_open
            || self.context.window_away
            || !self.context.focused
        {
            return CursorIdleAction::Stop;
        }

        // Resting on the List window: being read, not watched.
        if !self.context.pointer_over_video {
            return CursorIdleAction::Stop;
        }

        // Resting on a video's controls, kept up for the pointer: looked at
        // again as long later, should they go meanwhile.
        if self.context.pointer_over_kept_overlay {
            return CursorIdleAction::RestartTimer;
        }

        if !self.can_hide() {
            return CursorIdleAction::Stop;
        }

        match self.hide() {
            CursorAction::Hide => CursorIdleAction::Hide,
            _ => CursorIdleAction::Stop,
        }
    }

    /// Shows the cursor whatever the context (the app is quitting, the window
    /// closed, the pointer left): a balanced `unhide` when it is ours to show.
    pub fn force_show(&mut self) -> CursorAction {
        self.show()
    }

    /// Whether the policy's intent is a hidden pointer. This is the *intent*,
    /// not (yet) a promise about AppKit: [`CursorExecutor`] owns that.
    pub fn intent_hidden(&self) -> bool {
        self.hidden
    }
}

/// The platform's cursor calls, behind a seam so failures are testable.
pub trait CursorBackend {
    /// Hides (`true`) or shows (`false`) the pointer and answers whether the
    /// platform call really ran. `false` means AppKit was not touched at all
    /// (the call was not on the main thread, or the platform has no cursor),
    /// which is a *failed* transition, never a silent one.
    fn apply(&mut self, hidden: bool) -> bool;
}

/// A backend that holds nothing, for the platforms this app does not ship on
/// (and for a pure headless run, where there is no AppKit to touch).
#[derive(Debug, Default)]
pub struct NoopCursorBackend;

impl CursorBackend for NoopCursorBackend {
    fn apply(&mut self, _hidden: bool) -> bool {
        false
    }
}

/// What one reconcile step did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorReconcile {
    /// AppKit already matched the policy: no platform call was made.
    Consistent,
    /// The platform call ran: AppKit and the policy agree now.
    Applied,
    /// The platform call could not run (not the main thread, a refused
    /// dispatch): AppKit may disagree with the policy until the next reconcile
    /// or the executor's `Drop`.
    NotApplied,
}

/// The serial executor: `policy` holds the *intent*, `appkit_hidden` the
/// **shadow of what AppKit really has**, and a transition commits only after
/// the platform call ran.
///
/// Why (issue #14 review H1): the policy used to mutate `hidden` and its
/// counters *before* the asynchronous main-thread dispatch, and the dispatch's
/// `MainThreadError` was discarded. A dropped task could then record a hide
/// that never ran, or an unhide while AppKit stayed hidden, and every later
/// call was unbalanced.
///
/// The rules this type enforces:
///
/// - `appkit_hidden` only changes when the platform call reports it ran, so
///   AppKit is never hidden while the executor believes it is shown.
/// - [`Self::reconcile`] reads the policy's **latest** intent at execution
///   time, so a hide queued before a newer show cannot hide the pointer after
///   it: the stale task reconciles to the current intent instead of applying
///   its own.
/// - A refused call leaves `needs_reconcile()` true and is retried by the next
///   cursor call instead of being forgotten.
/// - `Drop` shows the pointer once if the app hid it (or meant to) and shows
///   it again in the policy, so the counters end balanced even when a hide
///   never reached AppKit.
pub struct CursorExecutor<B: CursorBackend> {
    policy: CursorHidePolicy,
    appkit_hidden: bool,
    failed_calls: u64,
    backend: B,
}

impl<B: CursorBackend> CursorExecutor<B> {
    /// An executor with `policy`'s intent and no AppKit state of its own (a
    /// fresh process's cursor is shown).
    pub fn new(policy: CursorHidePolicy, backend: B) -> Self {
        Self {
            policy,
            appkit_hidden: false,
            failed_calls: 0,
            backend,
        }
    }

    /// The intent.
    pub fn policy(&self) -> &CursorHidePolicy {
        &self.policy
    }

    /// The intent, to let a caller queue the next decision.
    pub fn policy_mut(&mut self) -> &mut CursorHidePolicy {
        &mut self.policy
    }

    /// The backend, for a test to read what it was asked.
    pub fn backend(&self) -> &B {
        &self.backend
    }

    /// Whether AppKit's pointer is hidden by this app.
    pub fn appkit_hidden(&self) -> bool {
        self.appkit_hidden
    }

    /// How many platform calls could not run (a diagnostic).
    pub fn failed_calls(&self) -> u64 {
        self.failed_calls
    }

    /// Records the outcome of one main-thread dispatch and answers its value
    /// when the task really ran (review R3-L1).
    ///
    /// This is the **single** place a dispatched task's result is reported
    /// back: production's `bridge::commit_cursor` awaits `run_on_main_thread`
    /// and passes that `Result` here, so a task that never ran
    /// (`MainThreadError::Dropped`) or panicked counts as a failed call
    /// instead of being discarded — and the intent stays owed, because
    /// [`Self::reconcile`] was never reached. The counter is the caller's
    /// evidence that such a call happened; `needs_reconcile()` still says
    /// whether an action is owed.
    pub fn handle_dispatch_outcome<T, E>(&mut self, outcome: Result<T, E>) -> Option<T> {
        match outcome {
            Ok(value) => Some(value),
            Err(_) => {
                self.failed_calls += 1;
                None
            }
        }
    }

    /// Whether AppKit disagrees with the intent (a refused call is owed).
    pub fn needs_reconcile(&self) -> bool {
        self.policy.is_hidden() != self.appkit_hidden
    }

    /// Brings AppKit to the policy's latest intent, **here** (the caller runs
    /// it on the main thread; this type makes no blocking call itself).
    pub fn reconcile(&mut self) -> CursorReconcile {
        let desired = self.policy.is_hidden();
        if desired == self.appkit_hidden {
            return CursorReconcile::Consistent;
        }
        if self.backend.apply(desired) {
            self.appkit_hidden = desired;
            CursorReconcile::Applied
        } else {
            self.failed_calls += 1;
            CursorReconcile::NotApplied
        }
    }
}

impl<B: CursorBackend> Drop for CursorExecutor<B> {
    fn drop(&mut self) {
        // The owner is going away: if AppKit is hidden by us (or the intent
        // says it should be), show it once, best effort. This is the fallback
        // behind the shell's quit listener for a process whose engine is torn
        // down without a shutdown call.
        let hidden = self.appkit_hidden || self.policy.is_hidden();
        self.policy.force_show();
        if self.appkit_hidden {
            if self.backend.apply(false) {
                self.appkit_hidden = false;
            }
        } else if hidden {
            // The hide never reached AppKit: showing would unbalance another
            // app's hide, so nothing is called (the intent alone is balanced).
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A deterministic linear congruential generator, so the long random walk
    /// is the same on every run.
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            self.0 >> 33
        }

        fn chance(&mut self, percent: u64) -> bool {
            self.next() % 100 < percent
        }
    }

    fn playing_over_video() -> CursorContext {
        CursorContext {
            playing: true,
            pointer_over_video: true,
            ..CursorContext::default()
        }
    }

    #[test]
    fn the_defaults_are_upstreams() {
        let policy = CursorHidePolicy::default();
        assert!(policy.enabled(), "misc/mouse_hide defaults to true");
        assert_eq!(policy.timeout_ms(), 5_000, "misc/mouse_hide_timeout = 5");
        assert!(!policy.is_hidden());
    }

    #[test]
    fn the_cursor_hides_after_idle_over_a_playing_video() {
        let mut policy = CursorHidePolicy::default();
        policy.set_context(playing_over_video());

        assert_eq!(policy.on_idle(), CursorIdleAction::Hide);
        assert!(policy.is_hidden());
        assert_eq!(policy.hide_calls(), 1);
        // Nothing on screen hides it again.
        assert_eq!(policy.on_idle(), CursorIdleAction::Stop);
        assert_eq!(policy.hide_calls(), 1);
    }

    #[test]
    fn a_paused_video_or_no_video_never_hides_it() {
        let mut policy = CursorHidePolicy::default();

        policy.set_context(CursorContext {
            playing: false,
            pointer_over_video: true,
            ..CursorContext::default()
        });
        assert_eq!(policy.on_idle(), CursorIdleAction::Stop);
        assert!(!policy.is_hidden());

        policy.set_context(playing_over_video());
        policy.set_context(CursorContext {
            playing: false,
            ..playing_over_video()
        });
        assert_eq!(policy.on_idle(), CursorIdleAction::Stop);
    }

    #[test]
    fn a_modal_or_a_pointer_off_the_video_keeps_it_visible() {
        let mut policy = CursorHidePolicy::default();

        policy.set_context(CursorContext {
            modal_open: true,
            ..playing_over_video()
        });
        assert_eq!(policy.on_idle(), CursorIdleAction::Stop);

        policy.set_context(CursorContext {
            pointer_over_video: false,
            ..playing_over_video()
        });
        assert_eq!(policy.on_idle(), CursorIdleAction::Stop);
        assert!(!policy.is_hidden());
    }

    #[test]
    fn controls_kept_up_for_the_pointer_restart_the_timer() {
        let mut policy = CursorHidePolicy::default();
        policy.set_context(CursorContext {
            pointer_over_kept_overlay: true,
            ..playing_over_video()
        });

        assert_eq!(policy.on_idle(), CursorIdleAction::RestartTimer);
        assert!(!policy.is_hidden());
        assert_eq!(policy.hide_calls(), 0);
    }

    #[test]
    fn any_activity_shows_it_and_the_setting_off_never_hides() {
        let mut policy = CursorHidePolicy::default();
        policy.set_context(playing_over_video());
        policy.on_idle();

        assert_eq!(policy.on_activity(), CursorAction::Unhide);
        assert!(!policy.is_hidden());
        assert_eq!(policy.unhide_calls(), 1);
        // Balanced: a second show does nothing.
        assert_eq!(policy.on_activity(), CursorAction::None);

        assert_eq!(policy.configure(false, 5_000), CursorAction::None);
        assert_eq!(policy.on_idle(), CursorIdleAction::Stop);
        assert!(!policy.is_hidden());
    }

    #[test]
    fn turning_the_setting_off_shows_a_hidden_cursor_at_once() {
        let mut policy = CursorHidePolicy::default();
        policy.set_context(playing_over_video());
        policy.on_idle();

        assert_eq!(policy.configure(false, 5_000), CursorAction::Unhide);
        assert!(!policy.is_hidden());
    }

    #[test]
    fn losing_focus_or_being_away_shows_it_at_once() {
        let blur = CursorContext {
            focused: false,
            ..playing_over_video()
        };
        let away = CursorContext {
            window_away: true,
            ..playing_over_video()
        };

        for context in [blur, away] {
            let mut policy = CursorHidePolicy::default();
            policy.set_context(playing_over_video());
            policy.on_idle();
            assert!(policy.is_hidden());

            assert_eq!(policy.set_context(context), CursorAction::Unhide);
            assert!(!policy.is_hidden());
        }
    }

    #[test]
    fn a_modal_while_hidden_shows_it_at_once() {
        let mut policy = CursorHidePolicy::default();
        policy.set_context(playing_over_video());
        policy.on_idle();

        assert_eq!(
            policy.set_context(CursorContext {
                modal_open: true,
                ..playing_over_video()
            }),
            CursorAction::Unhide
        );
        assert!(!policy.is_hidden());
        assert_eq!(policy.on_idle(), CursorIdleAction::Stop);
    }

    #[test]
    fn a_long_random_walk_stays_balanced() {
        let mut random = Lcg(0x5eed_0f_c0_ff_ee);
        let mut policy = CursorHidePolicy::default();

        for _ in 0..2_000 {
            let context = CursorContext {
                playing: random.chance(70),
                pointer_over_video: random.chance(70),
                pointer_over_kept_overlay: random.chance(15),
                modal_open: random.chance(10),
                window_away: random.chance(10),
                focused: random.chance(85),
            };
            let action = policy.set_context(context);
            if action == CursorAction::Hide {
                assert!(policy.is_hidden());
            }

            match random.next() % 4 {
                0 => {
                    policy.on_activity();
                }
                1 => {
                    policy.on_idle();
                }
                2 => {
                    policy.configure(random.chance(80), (random.next() % 8_000) as u32);
                }
                _ => {
                    policy.force_show();
                }
            }

            let hidden = u64::from(policy.is_hidden());
            assert_eq!(
                policy.hide_calls(),
                policy.unhide_calls() + hidden,
                "hide/unhide calls must stay balanced"
            );
            assert!(policy.hide_calls() - policy.unhide_calls() <= 1);
        }

        policy.force_show();
        assert_eq!(policy.hide_calls(), policy.unhide_calls());
        assert!(!policy.is_hidden());
    }

    // ------------------------------------------------ the serial executor
    //
    // H1: the AppKit call is dispatched to the main thread, so the tests below
    // model the dispatch as a queue of closures that the test runs (or drops)
    // whenever it likes — including out of order and after the intent moved.

    /// A cursor backend whose AppKit calls the test can read and refuse.
    #[derive(Debug, Clone, Default)]
    struct FakeCursor {
        calls: std::rc::Rc<std::cell::RefCell<Vec<bool>>>,
        hidden: std::rc::Rc<std::cell::Cell<bool>>,
        /// Whether the platform call can run at all (a main thread exists).
        runs: std::rc::Rc<std::cell::Cell<bool>>,
    }

    impl FakeCursor {
        fn working() -> Self {
            let cursor = Self::default();
            cursor.runs.set(true);
            cursor
        }

        fn refusing() -> Self {
            let cursor = Self::default();
            cursor.runs.set(false);
            cursor
        }

        fn calls(&self) -> Vec<bool> {
            self.calls.borrow().clone()
        }

        fn hidden(&self) -> bool {
            self.hidden.get()
        }
    }

    impl CursorBackend for FakeCursor {
        fn apply(&mut self, hidden: bool) -> bool {
            self.calls.borrow_mut().push(hidden);
            if !self.runs.get() {
                return false;
            }
            self.hidden.set(hidden);
            true
        }
    }

    /// The "main thread": a queue of reconcile closures, run when a test says.
    #[derive(Default)]
    struct MainThreadQueue {
        tasks: std::cell::RefCell<
            Vec<Box<dyn FnOnce() -> CursorReconcile>>,
        >,
    }

    impl MainThreadQueue {
        /// Queues one reconcile of `executor`, as `run_on_main_thread` does.
        fn dispatch<B: CursorBackend + 'static>(
            &self,
            executor: &std::rc::Rc<std::cell::RefCell<CursorExecutor<B>>>,
        ) {
            let executor = std::rc::Rc::clone(executor);
            self.tasks
                .borrow_mut()
                .push(Box::new(move || executor.borrow_mut().reconcile()));
        }

        /// Runs every queued task in the order it was queued.
        fn run_all(&self) -> Vec<CursorReconcile> {
            let tasks: Vec<_> = self.tasks.borrow_mut().drain(..).collect();
            tasks.into_iter().map(|task| task()).collect()
        }

        /// Drops every queued task without running it (a dispatch whose
        /// surface went away: `MainThreadError::Dropped`).
        fn drop_all(&self) {
            self.tasks.borrow_mut().clear();
        }
    }

    fn executor_with(cursor: FakeCursor) -> std::rc::Rc<std::cell::RefCell<CursorExecutor<FakeCursor>>> {
        let mut policy = CursorHidePolicy::default();
        policy.set_context(playing_over_video());
        std::rc::Rc::new(std::cell::RefCell::new(CursorExecutor::new(policy, cursor)))
    }

    #[test]
    fn a_dispatched_hide_reaches_appkit_and_commits_only_then() {
        let cursor = FakeCursor::working();
        let executor = executor_with(cursor.clone());
        let queue = MainThreadQueue::default();

        assert_eq!(executor.borrow_mut().policy_mut().on_idle(), CursorIdleAction::Hide);
        // The intent is hidden; AppKit is not yet, and the executor knows it.
        assert!(executor.borrow().policy().is_hidden());
        assert!(!executor.borrow().appkit_hidden());
        assert!(executor.borrow().needs_reconcile());

        queue.dispatch(&executor);
        assert_eq!(queue.run_all(), [CursorReconcile::Applied]);
        assert!(cursor.hidden());
        assert!(executor.borrow().appkit_hidden());
        assert!(!executor.borrow().needs_reconcile());
        assert_eq!(cursor.calls(), [true]);

        // A second reconcile with nothing to do calls AppKit not at all.
        queue.dispatch(&executor);
        assert_eq!(queue.run_all(), [CursorReconcile::Consistent]);
        assert_eq!(cursor.calls(), [true]);
    }

    #[test]
    fn a_queued_hide_never_runs_after_a_newer_show() {
        // The hide is queued, then the user moves the pointer before the main
        // thread runs it: the stale task must not hide anything.
        let cursor = FakeCursor::working();
        let executor = executor_with(cursor.clone());
        let queue = MainThreadQueue::default();

        executor.borrow_mut().policy_mut().on_idle();
        queue.dispatch(&executor);
        assert_eq!(
            executor.borrow_mut().policy_mut().on_activity(),
            CursorAction::Unhide
        );

        // The newer show has not been dispatched yet: the queued hide runs
        // last but reconciles to the latest intent (shown), so nothing is
        // hidden and no unbalanced unhide is issued either.
        assert_eq!(queue.run_all(), [CursorReconcile::Consistent]);
        assert!(!cursor.hidden());
        assert!(cursor.calls().is_empty(), "the stale hide never reached AppKit");
        assert!(!executor.borrow().needs_reconcile());
    }

    #[test]
    fn out_of_order_tasks_reconcile_to_the_latest_intent() {
        let cursor = FakeCursor::working();
        let executor = executor_with(cursor.clone());

        // Intent: hidden. Queue its task.
        executor.borrow_mut().policy_mut().on_idle();
        let hide: Box<dyn FnOnce() -> CursorReconcile> = {
            let executor = std::rc::Rc::clone(&executor);
            Box::new(move || executor.borrow_mut().reconcile())
        };

        // A newer show arrives and queues its own task.
        executor.borrow_mut().policy_mut().on_activity();
        let show: Box<dyn FnOnce() -> CursorReconcile> = {
            let executor = std::rc::Rc::clone(&executor);
            Box::new(move || executor.borrow_mut().reconcile())
        };

        // Run them in the wrong order: the stale hide first. It reconciles to
        // the *latest* intent (shown, and AppKit was never hidden), so it is a
        // no-op; the show after it is a no-op too.
        assert_eq!(hide(), CursorReconcile::Consistent);
        assert_eq!(show(), CursorReconcile::Consistent);
        assert!(!cursor.hidden());
        assert!(cursor.calls().is_empty());

        // And the other way round: hide intent, hide task run, then a show
        // queued behind it is superseded by a new idle before either runs.
        executor.borrow_mut().policy_mut().on_idle();
        let first: Box<dyn FnOnce() -> CursorReconcile> = {
            let executor = std::rc::Rc::clone(&executor);
            Box::new(move || executor.borrow_mut().reconcile())
        };
        executor.borrow_mut().policy_mut().on_activity();
        let stale_show: Box<dyn FnOnce() -> CursorReconcile> = {
            let executor = std::rc::Rc::clone(&executor);
            Box::new(move || executor.borrow_mut().reconcile())
        };
        executor.borrow_mut().policy_mut().on_idle();

        // The newest task runs first (a hide), the stale show second: AppKit
        // must still end hidden, because the stale show reads the latest
        // intent instead of applying its own.
        assert_eq!(first(), CursorReconcile::Applied);
        assert!(cursor.hidden());
        assert_eq!(stale_show(), CursorReconcile::Consistent);
        assert!(cursor.hidden(), "the stale show never uncovered the pointer");
        assert_eq!(cursor.calls(), [true]);
        assert!(!executor.borrow().needs_reconcile());
    }

    #[test]
    fn a_dropped_dispatch_leaves_both_states_alone_and_the_next_call_heals_it() {
        let cursor = FakeCursor::working();
        let executor = executor_with(cursor.clone());
        let queue = MainThreadQueue::default();

        executor.borrow_mut().policy_mut().on_idle();
        queue.dispatch(&executor);
        // The surface went away before the task ran (`MainThreadError::Dropped`).
        queue.drop_all();

        assert!(executor.borrow().policy().is_hidden());
        assert!(!executor.borrow().appkit_hidden(), "AppKit was never touched");
        assert!(cursor.calls().is_empty());
        assert!(executor.borrow().needs_reconcile());

        // The shell shows the pointer (blur/quit): the intent is shown and the
        // reconcile finds nothing to do, because AppKit never hid.
        assert_eq!(
            executor.borrow_mut().policy_mut().force_show(),
            CursorAction::Unhide
        );
        queue.dispatch(&executor);
        assert_eq!(queue.run_all(), [CursorReconcile::Consistent]);
        assert!(
            cursor.calls().is_empty(),
            "a hide that never ran must not be matched by an unhide"
        );
        assert!(!cursor.hidden());
    }

    #[test]
    fn a_refused_platform_call_is_retried_by_the_next_reconcile() {
        let cursor = FakeCursor::refusing();
        let executor = executor_with(cursor.clone());
        let queue = MainThreadQueue::default();

        executor.borrow_mut().policy_mut().on_idle();
        queue.dispatch(&executor);
        assert_eq!(queue.run_all(), [CursorReconcile::NotApplied]);
        assert!(executor.borrow().needs_reconcile());
        assert_eq!(executor.borrow().failed_calls(), 1);
        assert!(!executor.borrow().appkit_hidden());

        // The platform can run now (a main thread arrived): the owed hide is
        // applied on the next call, without the caller asking again.
        cursor.runs.set(true);
        queue.dispatch(&executor);
        assert_eq!(queue.run_all(), [CursorReconcile::Applied]);
        assert!(cursor.hidden());
        assert!(!executor.borrow().needs_reconcile());
        assert_eq!(cursor.calls(), [true, true]);
    }

    #[test]
    fn dropping_the_executor_shows_the_pointer_once_and_balances_the_counters() {
        let cursor = FakeCursor::working();
        let executor = executor_with(cursor.clone());
        let queue = MainThreadQueue::default();
        executor.borrow_mut().policy_mut().on_idle();
        queue.dispatch(&executor);
        queue.run_all();
        assert!(cursor.hidden());

        // The engine is torn down without a shutdown call: the fallback runs.
        drop(executor);
        assert!(!cursor.hidden());
        assert_eq!(cursor.calls(), [true, false]);
    }

    #[test]
    fn dropping_after_a_failed_hide_never_unhides_appkit() {
        let cursor = FakeCursor::refusing();
        let executor = executor_with(cursor.clone());
        let queue = MainThreadQueue::default();
        executor.borrow_mut().policy_mut().on_idle();
        queue.dispatch(&executor);
        queue.run_all();
        assert!(!cursor.hidden());

        drop(executor);
        // No hide reached AppKit, so no unhide is issued; the intent alone is
        // balanced by the fallback's `force_show`.
        assert_eq!(cursor.calls(), [true]);
    }

    #[test]
    fn a_dispatch_that_never_ran_is_counted_as_a_failed_call() {
        // Reviews L2 and R3-L1: `commit_cursor` used to discard
        // `MainThreadError`, so the `failedCalls` read-out stayed 0 while every
        // dispatch was dropped. The test drives the **same handler** production
        // uses (`CursorExecutor::handle_dispatch_outcome`, called from
        // `bridge::commit_cursor` with the `run_on_main_thread` result) with the
        // platform's own error type, so the Err → failed-call mapping is the one
        // the app runs, not a counter poked by hand.
        use nsh_core::main_thread::MainThreadError;

        let cursor = FakeCursor::working();
        let executor = executor_with(cursor.clone());

        // A fresh executor owes nothing and records nothing.
        assert_eq!(executor.borrow().failed_calls(), 0);
        assert!(!executor.borrow().needs_reconcile());

        // The surface went away before the task ran: the dispatch answered
        // `Err(Dropped)`, the outcome production passes in.
        let dropped: Result<CursorReconcile, MainThreadError> = Err(MainThreadError::Dropped);
        let value = executor.borrow_mut().handle_dispatch_outcome(dropped);
        assert!(value.is_none(), "a task that never ran has no value");
        assert_eq!(
            executor.borrow().failed_calls(),
            1,
            "a dropped task is a failed call"
        );
        assert!(!cursor.hidden(), "a call that never ran touches no platform");

        // A dispatch that ran (the shape a successful task answers) is not a
        // failure, and its value is handed back.
        let ran: Result<CursorReconcile, MainThreadError> = Ok(CursorReconcile::Consistent);
        assert_eq!(
            executor.borrow_mut().handle_dispatch_outcome(ran),
            Some(CursorReconcile::Consistent)
        );
        assert_eq!(executor.borrow().failed_calls(), 1, "a call that ran counts once");

        // The decision is still owed: the next dispatch applies it and counts
        // as a call that ran (so the failure count stays at one).
        executor.borrow_mut().policy_mut().on_idle();
        assert!(executor.borrow().needs_reconcile());
        assert_eq!(executor.borrow_mut().reconcile(), CursorReconcile::Applied);
        assert_eq!(executor.borrow().failed_calls(), 1);
        assert!(cursor.hidden());
    }

    #[test]
    fn the_intent_stays_balanced_through_failures_drops_and_out_of_order_tasks() {
        let cursor = FakeCursor::working();
        let executor = executor_with(cursor.clone());
        let queue = MainThreadQueue::default();
        let mut steps = 0;

        for step in 0..200u32 {
            match step % 7 {
                0 => {
                    executor.borrow_mut().policy_mut().on_idle();
                    queue.dispatch(&executor);
                }
                1 => {
                    queue.run_all();
                }
                2 => {
                    queue.drop_all();
                }
                3 => {
                    executor.borrow_mut().policy_mut().on_activity();
                    queue.dispatch(&executor);
                }
                4 => {
                    cursor.runs.set(!cursor.runs.get());
                }
                5 => {
                    executor.borrow_mut().policy_mut().force_show();
                    queue.dispatch(&executor);
                }
                _ => {
                    queue.run_all();
                }
            }
            steps += 1;
            let executor_state = executor.borrow();
            assert_eq!(
                executor_state.appkit_hidden(),
                cursor.hidden(),
                "the AppKit shadow never disagrees with the fake's real state"
            );
            // Review L1: the balance is asserted on **every** step, not only
            // on the `step % 7 == 6` branch the walk used to check (the ADR
            // and the spike said "after every step" — this is that).
            let policy = executor_state.policy();
            assert_eq!(
                policy.hide_calls(),
                policy.unhide_calls() + u64::from(policy.is_hidden()),
                "the intent is balanced at step {step}"
            );
        }

        assert_eq!(steps, 200);
        // No queued task may hold the last `Rc`: a queued dispatch is exactly
        // what a torn-down surface drops.
        queue.drop_all();
        cursor.runs.set(true);
        drop(executor);
        assert!(!cursor.hidden(), "the drop always ends with a shown pointer");
    }
}
