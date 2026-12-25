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
}
