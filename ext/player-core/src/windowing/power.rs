//! Keeping the Mac awake while videos play: the port of upstream GridPlayer's
//! `utils/keepawake.py` mode machine and `player/managers/screensaver.py`,
//! with the platform's assertion behind the [`PowerAssertions`] seam.
//!
//! The mode answers what the system may do (upstream `KeepAwakeMode`):
//!
//! - [`KeepAwakeMode::None`] — nothing plays (or the user turned the setting
//!   off): the screen and the system may sleep as they like.
//! - [`KeepAwakeMode::Sleep`] — something plays with nothing to watch (the
//!   window minimized or hidden): the system stays awake, the screen may go
//!   off. A **muted playing video counts as playing** there: upstream's count
//!   is `len(video_blocks.unpaused)`, i.e. every block meant to play
//!   (`video_blocks.py:94-97`), whatever its volume.
//! - [`KeepAwakeMode::Screen`] — something plays in sight: the screen stays on
//!   and the system with it.
//!
//! The machine mirrors upstream's macOS `KeepAwake.set_mode` exactly: an
//! unchanged mode makes no platform call, and on a change the new assertion is
//! **created before the old one is released**, "leaving no gap"
//! (`keepawake.py`, macOS branch). A create that fails leaves no id to
//! release, so a bogus assertion is never released.
//!
//! A failed create is **retried by the next refresh**: the mode and the id are
//! only replaced once the new assertion exists, so a `SCREEN ↔ SLEEP` switch
//! that the system refused keeps the old assertion held **and** keeps the old
//! mode stored. `mode != target` therefore stays true and the next identical
//! `set_mode(target)` (a `refresh` with the same playing count and window
//! state) naturally tries again; a failure from `NONE` leaves the mode `NONE`
//! with no id, which retries the same way. The alternative — storing the
//! failed target with no id — would make every later identical refresh a
//! no-op and silently stop preventing sleep.

use std::fmt;

/// What the system may do while the app plays (upstream `KeepAwakeMode`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum KeepAwakeMode {
    /// Nothing plays (or sleep prevention is off).
    #[default]
    None,
    /// Sound plays with nothing to watch: the system awake, the screen free.
    Sleep,
    /// Something plays in sight: the screen and the system kept awake.
    Screen,
}

impl KeepAwakeMode {
    /// The mode's name in TSX (`"none"`, `"sleep"`, `"screen"`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Sleep => "sleep",
            Self::Screen => "screen",
        }
    }

    /// The assertion type this mode holds on macOS (upstream
    /// `keepawake_macos.ASSERTION_NO_*`): the display-sleep one for
    /// [`Self::Screen`], the idle-system one for [`Self::Sleep`].
    pub fn assertion_kind(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            // `kIOPMAssertPreventUserIdleSystemSleep` /
            // `kIOPMAssertionTypePreventUserIdleSystemSleep`
            // ("PreventUserIdleSystemSleep", IOPMLib.h:292, 1004).
            Self::Sleep => Some("PreventUserIdleSystemSleep"),
            // `kIOPMAssertPreventUserIdleDisplaySleep` /
            // `kIOPMAssertionTypePreventUserIdleDisplaySleep`
            // ("PreventUserIdleDisplaySleep", IOPMLib.h:314, 1011).
            Self::Screen => Some("PreventUserIdleDisplaySleep"),
        }
    }
}

impl fmt::Display for KeepAwakeMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Why the system did not hand out an assertion.
///
/// The numeric `IOReturn` is carried so a caller (the live smoke test) can tell
/// a sandbox refusal from any other regression instead of treating every
/// failure as "no power management here".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerError {
    /// IOKit answered with this `IOReturn` (`IOReturn.h`); `kIOReturnSuccess`
    /// is 0, so a non-zero code is a refusal.
    IOKit(i32),
    /// CoreFoundation refused to make the assertion's strings (it never does
    /// for a NUL-free UTF-8 string, but the failure is not one to hide).
    CoreFoundation,
    /// There is nothing to create: the mode holds no assertion, or this
    /// platform has no power management to ask.
    NoAssertion,
}

impl PowerError {
    /// The `IOReturn` the system answered, when it is one.
    pub fn io_return(self) -> Option<i32> {
        match self {
            Self::IOKit(code) => Some(code),
            Self::CoreFoundation | Self::NoAssertion => None,
        }
    }
}

impl fmt::Display for PowerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IOKit(code) => write!(formatter, "IOKit refused the assertion ({code:#010x})"),
            Self::CoreFoundation => {
                formatter.write_str("CoreFoundation refused the assertion's strings")
            }
            Self::NoAssertion => formatter.write_str("this mode holds no assertion here"),
        }
    }
}

/// The platform's power assertions: create one for a mode, release one by id.
///
/// macOS implements it over IOKit
/// ([`crate::platform::macos::power::IOKitPowerAssertions`]); the tests use a
/// fake that records the call order.
pub trait PowerAssertions {
    /// Creates one assertion of `mode`'s kind and answers its id, or why the
    /// system refused (the live test distinguishes a sandbox refusal from a
    /// real regression by the `IOReturn`).
    fn create(&mut self, mode: KeepAwakeMode) -> Result<u32, PowerError>;

    /// Releases a previously created assertion by id.
    fn release(&mut self, assertion_id: u32);
}

/// A backend that holds nothing, for the platforms this app does not ship on.
#[derive(Debug, Default)]
pub struct NoopPowerAssertions;

impl PowerAssertions for NoopPowerAssertions {
    fn create(&mut self, _mode: KeepAwakeMode) -> Result<u32, PowerError> {
        Err(PowerError::NoAssertion)
    }

    fn release(&mut self, _assertion_id: u32) {}
}

/// Upstream `KeepAwake` on macOS: at most one assertion held, created before
/// the previous one is released, and released on drop.
#[derive(Debug)]
pub struct KeepAwake<B: PowerAssertions> {
    mode: KeepAwakeMode,
    assertion_id: Option<u32>,
    last_error: Option<PowerError>,
    backend: B,
}

impl<B: PowerAssertions> KeepAwake<B> {
    /// A controller holding nothing, with `backend` doing the platform calls.
    pub fn new(backend: B) -> Self {
        Self {
            mode: KeepAwakeMode::None,
            assertion_id: None,
            last_error: None,
            backend,
        }
    }

    /// The mode the system is being kept in. A refused switch leaves this at
    /// the mode still held, so the next refresh with the same target retries.
    pub fn mode(&self) -> KeepAwakeMode {
        self.mode
    }

    /// Why the last `set_mode` could not hold its target, `None` after a
    /// switch that succeeded (or a release).
    pub fn last_error(&self) -> Option<PowerError> {
        self.last_error
    }

    /// The assertion held right now, if any (a diagnostic for tests).
    pub fn assertion_id(&self) -> Option<u32> {
        self.assertion_id
    }

    /// The backend, for a test to read what it was asked.
    pub fn backend(&self) -> &B {
        &self.backend
    }

    /// Upstream `set_mode`: an unchanged mode does nothing; otherwise the new
    /// assertion is created before the old one is let go.
    ///
    /// A create that fails changes **nothing**: the old assertion stays held,
    /// the old mode stays stored and the error is kept in
    /// [`Self::last_error`]. Because the stored mode is then still the old one,
    /// the next `set_mode` with the same target is a change again and retries
    /// (the retry property this state machine depends on).
    pub fn set_mode(&mut self, mode: KeepAwakeMode) {
        if mode == self.mode {
            return;
        }

        if mode == KeepAwakeMode::None {
            if let Some(assertion_id) = self.assertion_id.take() {
                self.backend.release(assertion_id);
            }
            self.mode = KeepAwakeMode::None;
            self.last_error = None;
            return;
        }

        // "the new one held before the old one is let go, leaving no gap"
        // (upstream keepawake.py, macOS branch). Only a successful create
        // replaces the held id and the stored mode.
        match self.backend.create(mode) {
            Ok(assertion_id) => {
                let previous = self.assertion_id.replace(assertion_id);
                if let Some(previous) = previous {
                    self.backend.release(previous);
                }
                self.mode = mode;
                self.last_error = None;
            }
            Err(error) => {
                // Keep the old assertion and the old mode: the target is still
                // unmet, so the next refresh retries it.
                self.last_error = Some(error);
            }
        }

        debug_assert!(
            self.assertion_id.is_some() == (self.mode != KeepAwakeMode::None),
            "a held mode always has an assertion id"
        );
    }
}

impl<B: PowerAssertions> Drop for KeepAwake<B> {
    fn drop(&mut self) {
        if let Some(assertion_id) = self.assertion_id.take() {
            self.backend.release(assertion_id);
        }
    }
}

/// Upstream `ScreensaverManager._mode`: what to hold for this playing count,
/// window state and setting.
pub fn keep_awake_mode(inhibit_screensaver: bool, playing_count: u32, is_away: bool) -> KeepAwakeMode {
    if !inhibit_screensaver {
        return KeepAwakeMode::None;
    }
    if playing_count == 0 {
        return KeepAwakeMode::None;
    }
    if is_away {
        KeepAwakeMode::Sleep
    } else {
        KeepAwakeMode::Screen
    }
}

/// The reason the system is given for the assertion (upstream
/// `keepawake.INHIBIT_REASON`, shown by `pmset -g assertions`).
pub const INHIBIT_REASON: &str = "Playing media.";

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// A backend that hands out ids in order and records every call, so the
    /// create-before-release ordering is observable.
    #[derive(Debug, Clone, Default)]
    struct FakePower {
        calls: Rc<RefCell<Vec<String>>>,
        next_id: Rc<RefCell<u32>>,
        fail: Rc<RefCell<bool>>,
    }

    /// The real `kIOReturnNotPermitted` (`IOReturn.h:138`,
    /// `iokit_common_err(0x2e2)` = `0xe00002e2`), the code a sandboxed host
    /// answers a refused assertion with. The fake returns it so the failure
    /// path runs against the value the platform really produces (review L3).
    const FAKE_REFUSAL: i32 = 0xe000_02e2u32 as i32;

    impl FakePower {
        fn new() -> Self {
            let fake = Self::default();
            *fake.next_id.borrow_mut() = 100;
            fake
        }

        fn refusing() -> Self {
            let fake = Self::new();
            *fake.fail.borrow_mut() = true;
            fake
        }

        fn calls(&self) -> Vec<String> {
            self.calls.borrow().clone()
        }
    }

    impl PowerAssertions for FakePower {
        fn create(&mut self, mode: KeepAwakeMode) -> Result<u32, PowerError> {
            self.calls.borrow_mut().push(format!("create:{}", mode.as_str()));
            if *self.fail.borrow() {
                return Err(PowerError::IOKit(FAKE_REFUSAL));
            }
            let mut next = self.next_id.borrow_mut();
            *next += 1;
            Ok(*next)
        }

        fn release(&mut self, assertion_id: u32) {
            self.calls
                .borrow_mut()
                .push(format!("release:{assertion_id}"));
        }
    }

    #[test]
    fn the_mode_matrix_matches_upstream() {
        // 0 playing → nothing, whatever the window state.
        assert_eq!(keep_awake_mode(true, 0, false), KeepAwakeMode::None);
        assert_eq!(keep_awake_mode(true, 0, true), KeepAwakeMode::None);
        // 2 playing on screen → the screen kept on.
        assert_eq!(keep_awake_mode(true, 2, false), KeepAwakeMode::Screen);
        // 2 playing away → only the system kept awake.
        assert_eq!(keep_awake_mode(true, 2, true), KeepAwakeMode::Sleep);
        // 1 or 5 playing on screen → the screen kept on.
        assert_eq!(keep_awake_mode(true, 1, false), KeepAwakeMode::Screen);
        assert_eq!(keep_awake_mode(true, 5, false), KeepAwakeMode::Screen);
        // The setting off → nothing, whatever plays.
        assert_eq!(keep_awake_mode(false, 5, false), KeepAwakeMode::None);
        assert_eq!(keep_awake_mode(false, 5, true), KeepAwakeMode::None);
    }

    #[test]
    fn an_unchanged_mode_makes_no_platform_calls() {
        let fake = FakePower::new();
        let mut keep_awake = KeepAwake::new(fake.clone());

        keep_awake.set_mode(KeepAwakeMode::Screen);
        let after_first = fake.calls();
        assert_eq!(after_first, ["create:screen"]);

        for _ in 0..3 {
            keep_awake.set_mode(KeepAwakeMode::Screen);
        }
        assert_eq!(fake.calls(), after_first);
        assert_eq!(keep_awake.mode(), KeepAwakeMode::Screen);
    }

    #[test]
    fn the_new_assertion_is_held_before_the_old_one_is_let_go() {
        let fake = FakePower::new();
        let mut keep_awake = KeepAwake::new(fake.clone());

        keep_awake.set_mode(KeepAwakeMode::Screen);
        let screen_id = keep_awake.assertion_id().expect("an assertion held");

        keep_awake.set_mode(KeepAwakeMode::Sleep);
        let sleep_id = keep_awake.assertion_id().expect("an assertion held");
        assert_ne!(screen_id, sleep_id, "the new one is a new assertion");
        assert_eq!(
            fake.calls(),
            [
                "create:screen".to_owned(),
                "create:sleep".to_owned(),
                format!("release:{screen_id}"),
            ]
        );

        keep_awake.set_mode(KeepAwakeMode::Screen);
        let held = keep_awake.assertion_id().expect("an assertion held");
        assert_ne!(held, sleep_id);
        assert_eq!(
            fake.calls().last().cloned().unwrap_or_default(),
            format!("release:{sleep_id}")
        );

        // Back to NONE releases the held one and creates nothing.
        keep_awake.set_mode(KeepAwakeMode::None);
        assert_eq!(keep_awake.assertion_id(), None);
        assert_eq!(keep_awake.mode(), KeepAwakeMode::None);
        assert_eq!(
            fake.calls().last().cloned().unwrap_or_default(),
            format!("release:{held}")
        );
        assert_eq!(
            fake.calls().iter().filter(|call| call.starts_with("release:")).count(),
            3
        );
    }

    #[test]
    fn a_refused_assertion_is_never_released_and_is_retried() {
        let fake = FakePower::refusing();
        let mut keep_awake = KeepAwake::new(fake.clone());

        keep_awake.set_mode(KeepAwakeMode::Screen);
        // Nothing was held, so the mode is still `none` — which is what makes
        // the next refresh retry the same target instead of no-opping.
        assert_eq!(keep_awake.mode(), KeepAwakeMode::None);
        assert_eq!(keep_awake.assertion_id(), None);
        assert_eq!(keep_awake.last_error().map(PowerError::io_return), Some(Some(FAKE_REFUSAL)));
        assert_eq!(fake.calls(), ["create:screen"]);

        // The system accepts this time: the same target succeeds, nothing is
        // released (there was nothing to release) and the error is cleared.
        *fake.fail.borrow_mut() = false;
        keep_awake.set_mode(KeepAwakeMode::Screen);
        assert_eq!(
            fake.calls(),
            ["create:screen", "create:screen"],
            "the failed create is retried, never released"
        );
        assert_eq!(keep_awake.mode(), KeepAwakeMode::Screen);
        assert_eq!(keep_awake.assertion_id(), Some(101));
        assert_eq!(keep_awake.last_error(), None);

        keep_awake.set_mode(KeepAwakeMode::None);
        assert_eq!(
            fake.calls().last().cloned().unwrap_or_default(),
            "release:101"
        );
    }

    #[test]
    fn a_refused_switch_keeps_the_held_assertion_and_retries_the_target() {
        // M1: SCREEN held, the SLEEP create refused.
        let fake = FakePower::new();
        let mut keep_awake = KeepAwake::new(fake.clone());
        keep_awake.set_mode(KeepAwakeMode::Screen);
        let screen_id = keep_awake.assertion_id().expect("screen held");

        *fake.fail.borrow_mut() = true;
        keep_awake.set_mode(KeepAwakeMode::Sleep);

        // The old assertion is still held, the old mode is still stored, and
        // the failed target is remembered as an error, not as the mode.
        assert_eq!(keep_awake.mode(), KeepAwakeMode::Screen);
        assert_eq!(keep_awake.assertion_id(), Some(screen_id));
        assert_eq!(keep_awake.last_error().map(PowerError::io_return), Some(Some(FAKE_REFUSAL)));
        assert_eq!(
            fake.calls(),
            ["create:screen", "create:sleep"],
            "a refused switch releases nothing"
        );
        assert_eq!(
            fake.calls().iter().filter(|call| call.starts_with("release:")).count(),
            0,
            "zero releases while the switch is refused"
        );

        // The next refresh with the same target retries: `screen != sleep`
        // is still a change. On success the new assertion is created first and
        // only then is the old one let go.
        *fake.fail.borrow_mut() = false;
        keep_awake.set_mode(KeepAwakeMode::Sleep);
        assert_eq!(keep_awake.mode(), KeepAwakeMode::Sleep);
        let sleep_id = keep_awake.assertion_id().expect("sleep held");
        assert_ne!(sleep_id, screen_id);
        assert_eq!(
            fake.calls(),
            [
                "create:screen".to_owned(),
                "create:sleep".to_owned(),
                "create:sleep".to_owned(),
                format!("release:{screen_id}"),
            ]
        );
        assert_eq!(keep_awake.last_error(), None);
    }

    #[test]
    fn a_refused_switch_to_none_still_releases() {
        // `none` needs no create: a held assertion is always released, whatever
        // the backend would answer for a create.
        let fake = FakePower::new();
        let mut keep_awake = KeepAwake::new(fake.clone());
        keep_awake.set_mode(KeepAwakeMode::Sleep);
        let id = keep_awake.assertion_id().expect("held");

        *fake.fail.borrow_mut() = true;
        keep_awake.set_mode(KeepAwakeMode::None);
        assert_eq!(keep_awake.mode(), KeepAwakeMode::None);
        assert_eq!(keep_awake.assertion_id(), None);
        assert_eq!(keep_awake.last_error(), None);
        assert_eq!(
            fake.calls(),
            ["create:sleep".to_owned(), format!("release:{id}")]
        );
    }

    #[test]
    fn drop_releases_the_held_assertion_exactly_once() {
        let fake = FakePower::new();
        {
            let mut keep_awake = KeepAwake::new(fake.clone());
            keep_awake.set_mode(KeepAwakeMode::Screen);
            let id = keep_awake.assertion_id().expect("held");
            keep_awake.set_mode(KeepAwakeMode::None);
            assert_eq!(keep_awake.assertion_id(), None);
            assert_eq!(fake.calls(), ["create:screen".to_owned(), format!("release:{id}")]);
        }
        // Dropped after a release: nothing more is released.
        assert_eq!(fake.calls(), ["create:screen".to_owned(), format!("release:101")]);
    }

    #[test]
    fn drop_lets_go_of_a_mode_still_held() {
        let fake = FakePower::new();
        {
            let mut keep_awake = KeepAwake::new(fake.clone());
            keep_awake.set_mode(KeepAwakeMode::Sleep);
            assert_eq!(keep_awake.assertion_id(), Some(101));
        }
        assert_eq!(
            fake.calls(),
            ["create:sleep".to_owned(), "release:101".to_owned()]
        );
    }
}
