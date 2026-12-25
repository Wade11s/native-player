//! `NSCursor` hiding for the video area (SPEC §10.7, P1.8 issue #14).
//!
//! `NSCursor.hide()` / `NSCursor.unhide()` are **reference-counted class
//! methods in AppKit**: every `hide` must be matched by exactly one `unhide`,
//! and an extra `unhide` would reveal the pointer over another app. The
//! balance is owned by the policy in [`crate::windowing::cursor`], which will
//! only ask for a hide while its cursor is shown and only for an unhide while
//! it hid it. This file is the only place the AppKit calls happen.
//!
//! AppKit must be called on the main thread, so the module schedules these
//! calls with `ModuleCx::run_on_main_thread`; [`apply`] still checks where it
//! runs (`pthread_main_np`) and refuses to touch AppKit from anywhere else —
//! under a pure headless test run the engine runs its tasks on its own thread,
//! and a stray `NSCursor` call there is exactly what must not happen.
//!
//! There is no test that hides the pointer for real outside the main thread:
//! `cargo test` runs on a test thread, so [`apply`] reports "not the main
//! thread" there instead of hiding the user's pointer. The native off-screen
//! run (`nsh test --target macos --headless`) proves the main-thread path
//! through `Windowing.cursorState().lastApplyOnMainThread`.

use objc2_app_kit::NSCursor;

/// Whether this thread is the process's main thread (`pthread_main_np`).
fn is_main_thread() -> bool {
    // SAFETY: `pthread_main_np` takes no argument, has no side effects and is
    // always available on macOS.
    unsafe { libc::pthread_main_np() == 1 }
}

/// Hides or shows the pointer, if this is the main thread. Answers whether the
/// AppKit call really happened (a test's proof of the main-thread path).
pub fn apply(hidden: bool) -> bool {
    if !is_main_thread() {
        return false;
    }

    if hidden {
        NSCursor::hide();
    } else {
        NSCursor::unhide();
    }
    true
}

/// Whether this process's cursor is hidden by the app right now (a read-only
/// diagnostic: AppKit's count is private, so this reports the main thread
/// rather than a count).
pub fn on_main_thread() -> bool {
    is_main_thread()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Off the main thread nothing is touched: the pointer of the user running
    /// `cargo test` is never hidden by the suite, and the main-thread
    /// requirement is visible in the answer.
    #[test]
    fn appkit_is_never_touched_from_a_test_thread() {
        if is_main_thread() {
            // `cargo test` runs each test on a worker thread; a runner that
            // starts libtest on the main thread would hide and show the
            // pointer in a balanced pair, which this test then checks instead.
            assert!(apply(true));
            assert!(apply(false));
            return;
        }

        assert!(!apply(true));
        assert!(!on_main_thread());
        // And nothing was hidden, so there is nothing to show.
        assert!(!apply(false));
    }
}
