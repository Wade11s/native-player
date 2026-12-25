//! IOKit power assertions: what keeps the Mac's screen (and system) awake
//! while videos play (SPEC §10.6, P1.8 issue #14).
//!
//! The C surface is the one in
//! `…/IOKit.framework/Versions/A/Headers/pwr_mgt/IOPMLib.h`:
//!
//! ```c
//! IOReturn IOPMAssertionCreateWithName(CFStringRef AssertionType,
//!                                      IOPMAssertionLevel AssertionLevel,
//!                                      CFStringRef AssertionName,
//!                                      IOPMAssertionID *AssertionID);   // :776
//! IOReturn IOPMAssertionRelease(IOPMAssertionID AssertionID);         // :662
//! ```
//!
//! with `typedef uint32_t IOPMAssertionID` (:392),
//! `typedef uint32_t IOPMAssertionLevel` (:414), `kIOPMAssertionLevelOn = 255`
//! (:433) and `kIOReturnSuccess` = `KERN_SUCCESS` = 0 (`IOReturn.h:95`).
//!
//! The assertion type strings are the modern names the header defines and the
//! legacy aliases it keeps equal to them:
//!
//! - `kIOPMAssertPreventUserIdleDisplaySleep` =
//!   `kIOPMAssertionTypePreventUserIdleDisplaySleep` =
//!   `"PreventUserIdleDisplaySleep"` (:314, :1011), the *legacy*
//!   `kIOPMAssertionTypeNoDisplaySleep` = `"NoDisplaySleepAssertion"` (:1037);
//! - `kIOPMAssertPreventUserIdleSystemSleep` =
//!   `kIOPMAssertionTypePreventUserIdleSystemSleep` =
//!   `"PreventUserIdleSystemSleep"` (:292, :1004), the *legacy*
//!   `kIOPMAssertionTypeNoIdleSleep` = `"NoIdleSleepAssertion"` (:1030).
//!
//! Upstream GridPlayer passes the legacy strings; the modern ones name the
//! same assertions and are what `pmset -g assertions` reports, so the modern
//! names are passed and the equivalences above are the proof they mean the
//! same. IOKit is a system framework and links normally: only libmpv has to be
//! loaded at runtime (SPEC §7.1).

use std::os::raw::{c_char, c_int};

use crate::windowing::power::{INHIBIT_REASON, KeepAwakeMode, PowerAssertions, PowerError};

/// `kIOReturnSuccess` (`IOReturn.h:95` → `KERN_SUCCESS` = 0).
const K_IO_RETURN_SUCCESS: c_int = 0;

/// `kIOReturnNotPrivileged` (`IOReturn.h:101`):
/// `iokit_common_err(0x2c1)` = `err_system(0x38) | 0x2c1` = `0xe00002c1`.
#[cfg_attr(not(test), allow(dead_code))]
const K_IO_RETURN_NOT_PRIVILEGED: i32 = 0xe000_02c1u32 as i32;

/// `kIOReturnNotPermitted` (`IOReturn.h:138`):
/// `iokit_common_err(0x2e2)` = `err_system(0x38) | 0x2e2` = `0xe00002e2`.
#[cfg_attr(not(test), allow(dead_code))]
const K_IO_RETURN_NOT_PERMITTED: i32 = 0xe000_02e2u32 as i32;

/// `kCFStringEncodingUTF8` (`CFString.h`).
const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

/// `kIOPMAssertionLevelOn` (`IOPMLib.h:433`).
const K_IO_PM_ASSERTION_LEVEL_ON: u32 = 255;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    /// `IOPMLib.h:776`.
    fn IOPMAssertionCreateWithName(
        assertion_type: *const std::ffi::c_void,
        assertion_level: u32,
        assertion_name: *const std::ffi::c_void,
        assertion_id: *mut u32,
    ) -> c_int;

    /// `IOPMLib.h:662`.
    fn IOPMAssertionRelease(assertion_id: u32) -> c_int;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    /// `CFStringCreateWithCString(allocator, cStr, encoding)`.
    fn CFStringCreateWithCString(
        allocator: *const std::ffi::c_void,
        c_str: *const c_char,
        encoding: u32,
    ) -> *const std::ffi::c_void;

    /// `CFRelease(cf)`.
    fn CFRelease(cf: *const std::ffi::c_void);
}

/// A CFString that is released when it goes out of scope.
struct CFString(*const std::ffi::c_void);

impl CFString {
    /// A CFString of `text`, or `None` when CoreFoundation refused (never for
    /// a NUL-free UTF-8 string, but the failure is not one to ignore).
    fn new(text: &str) -> Option<Self> {
        let c_text = std::ffi::CString::new(text).ok()?;
        // SAFETY: `c_text` is a valid NUL-terminated UTF-8 C string that
        // outlives the call; the allocator is NULL (the default), as the C
        // API documents.
        let string = unsafe {
            CFStringCreateWithCString(
                std::ptr::null(),
                c_text.as_ptr(),
                K_CF_STRING_ENCODING_UTF8,
            )
        };
        if string.is_null() {
            None
        } else {
            Some(Self(string))
        }
    }

    fn as_ref(&self) -> *const std::ffi::c_void {
        self.0
    }
}

impl Drop for CFString {
    fn drop(&mut self) {
        // SAFETY: the pointer came from `CFStringCreateWithCString` and is
        // released exactly once, here.
        unsafe { CFRelease(self.0) };
    }
}

/// The real IOKit power assertions.
pub struct IOKitPowerAssertions {
    /// The reason shown by `pmset -g assertions` (upstream
    /// `keepawake.INHIBIT_REASON`, "Playing media.").
    reason: String,
}

impl IOKitPowerAssertions {
    /// Assertions named `reason` while held.
    pub fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }

    /// The reason held assertions are named with.
    pub fn reason(&self) -> &str {
        &self.reason
    }
}

impl Default for IOKitPowerAssertions {
    fn default() -> Self {
        Self::new(INHIBIT_REASON)
    }
}

impl PowerAssertions for IOKitPowerAssertions {
    fn create(&mut self, mode: KeepAwakeMode) -> Result<u32, PowerError> {
        let assertion_type = mode
            .assertion_kind()
            .ok_or(PowerError::NoAssertion)?;

        let type_string = CFString::new(assertion_type).ok_or(PowerError::CoreFoundation)?;
        let name_string = CFString::new(&self.reason).ok_or(PowerError::CoreFoundation)?;
        let mut assertion_id: u32 = 0;

        // SAFETY: both CFStrings are alive for the call (they are dropped
        // after it), the level is the documented `kIOPMAssertionLevelOn`, and
        // `assertion_id` is a valid out-pointer for one `IOPMAssertionID`.
        let result = unsafe {
            IOPMAssertionCreateWithName(
                type_string.as_ref(),
                K_IO_PM_ASSERTION_LEVEL_ON,
                name_string.as_ref(),
                &mut assertion_id,
            )
        };

        if result == K_IO_RETURN_SUCCESS && assertion_id != 0 {
            Ok(assertion_id)
        } else {
            // No id: nothing to release, and none is invented (a release of a
            // bogus id could let go of another process's assertion). The
            // `IOReturn` is carried out so a caller can tell a sandbox refusal
            // from a real regression.
            Err(PowerError::IOKit(result))
        }
    }

    fn release(&mut self, assertion_id: u32) {
        // SAFETY: the id came from a successful `create` on this backend and
        // is released exactly once (the machine takes it out of its slot
        // before calling).
        unsafe {
            IOPMAssertionRelease(assertion_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windowing::power::KeepAwake;
    use std::process::Command;

    /// A reason unique to this process, so `pmset`'s output can only show the
    /// assertion this test holds.
    fn unique_reason() -> String {
        format!(
            "NativePlayer P1.8 test {} {}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.subsec_nanos())
                .unwrap_or(0)
        )
    }

    fn pmset_assertions() -> String {
        let output = Command::new("/usr/bin/pmset")
            .args(["-g", "assertions"])
            .output()
            .expect("pmset -g assertions runs on macOS");
        let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        text
    }

    /// Polls `pmset -g assertions` for up to a second until `needle` is (or is
    /// not) listed: powerd publishes assertions asynchronously.
    fn wait_for_assertion(needle: &str, present: bool) -> String {
        let mut last = String::new();
        for _ in 0..20 {
            last = pmset_assertions();
            if last.contains(needle) == present {
                return last;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        last
    }

    /// Whether the process runs inside a macOS **App Sandbox** container.
    ///
    /// macOS sets `APP_SANDBOX_CONTAINER_ID` only for a sandboxed app (the
    /// container's identifier), so an unsandboxed process — this dev Mac, a
    /// GitHub-hosted runner that is not itself sandboxed, a plain shell — has
    /// no such variable. It is the only proof this test accepts that a
    /// permission refusal is the sandbox's doing (review N8): `GITHUB_ACTIONS`
    /// or `CI` alone says nothing about a sandbox and is deliberately not
    /// accepted.
    fn in_app_sandbox() -> bool {
        std::env::var_os("APP_SANDBOX_CONTAINER_ID").is_some_and(|value| !value.is_empty())
    }

    /// Whether a refused create may be reported as skipped rather than failed:
    /// only the two permission codes (`kIOReturnNotPermitted`,
    /// `kIOReturnNotPrivileged`) **and** only inside a real App Sandbox
    /// container. Everything else fails with the numeric code.
    fn may_skip_permission_refusal(code: i32, sandboxed: bool) -> bool {
        sandboxed && (code == K_IO_RETURN_NOT_PERMITTED || code == K_IO_RETURN_NOT_PRIVILEGED)
    }

    #[test]
    fn only_a_sandboxed_permission_refusal_may_skip() {
        // The truth table of the rule the live test applies (review N8): the
        // two real permission codes skip **only** with a verified sandbox,
        // and every other code always fails.
        assert!(may_skip_permission_refusal(K_IO_RETURN_NOT_PERMITTED, true));
        assert!(may_skip_permission_refusal(K_IO_RETURN_NOT_PRIVILEGED, true));
        assert!(!may_skip_permission_refusal(K_IO_RETURN_NOT_PERMITTED, false));
        assert!(!may_skip_permission_refusal(K_IO_RETURN_NOT_PRIVILEGED, false));
        // `kIOReturnError` (0xe00002bc) and `kIOReturnSuccess` are never a
        // permission refusal, sandboxed or not.
        assert!(!may_skip_permission_refusal(0xe000_02bcu32 as i32, true));
        assert!(!may_skip_permission_refusal(0, true));
        assert!(!may_skip_permission_refusal(0, false));
        // The codes are the SDK's: `iokit_common_err(0x2e2)`/`(0x2c1)` with
        // `err_system(0x38)` (`IOReturn.h:101,138`, `mach/error.h:83`).
        assert_eq!(K_IO_RETURN_NOT_PERMITTED, 0xe000_02e2u32 as i32);
        assert_eq!(K_IO_RETURN_NOT_PRIVILEGED, 0xe000_02c1u32 as i32);
    }

    /// The one real-machine smoke test: a display assertion appears in
    /// `pmset -g assertions` while held and is gone once released.
    ///
    /// The controller is an RAII guard (`KeepAwake`), so a panic in the middle
    /// still releases the assertion: no test run leaves the Mac awake.
    #[test]
    fn a_display_assertion_is_listed_while_held_and_gone_after() {
        let reason = unique_reason();
        let backend = IOKitPowerAssertions::new(&reason);
        let mut keep_awake = KeepAwake::new(backend);

        keep_awake.set_mode(KeepAwakeMode::Screen);
        assert_eq!(
            keep_awake
                .backend()
                .reason(),
            reason,
            "the assertion is named after this test's run"
        );

        match keep_awake.assertion_id() {
            Some(assertion_id) => {
                assert_ne!(assertion_id, 0);
                let during = wait_for_assertion(&reason, true);
                assert!(
                    during.contains("PreventUserIdleDisplaySleep"),
                    "the system lists a display-sleep assertion:\n{during}"
                );
                assert!(
                    during.contains(&reason),
                    "the assertion is this test's:\n{during}"
                );
                for line in during
                    .lines()
                    .filter(|line| line.contains(&reason))
                {
                    eprintln!("pmset while held: {}", line.trim());
                }
            }
            None => {
                // A refusal is only a skip for the two permission codes **and**
                // a verified App Sandbox container; every other case fails
                // loudly with its `IOReturn` instead of being reported as a
                // skipped success (review N8). Any other code (a wrong
                // assertion string, an ABI regression, `kIOReturnError`) is
                // always a failure.
                let error = keep_awake
                    .last_error()
                    .expect("a refused create records its IOReturn");
                let code = error.io_return().unwrap_or_else(|| {
                    panic!(
                        "assertion failed: IOKit gave no IOReturn for the refused assertion: \
                         {error}"
                    )
                });
                let sandboxed = in_app_sandbox();
                assert!(
                    may_skip_permission_refusal(code, sandboxed),
                    "assertion failed: IOKit refused the display assertion with IOReturn \
                     {code:#010x} and APP_SANDBOX_CONTAINER_ID set: {sandboxed}; only \
                     kIOReturnNotPermitted (0xe00002e2) or kIOReturnNotPrivileged \
                     (0xe00002c1, IOReturn.h:101,138) inside a verified App Sandbox may skip"
                );
                eprintln!(
                    "SKIP a_display_assertion_is_listed_while_held_and_gone_after: \
                     the App Sandbox container refused the assertion (IOReturn {code:#010x}, \
                     kIOReturnNotPermitted/kIOReturnNotPrivileged); the state machine \
                     above still holds"
                );
                return;
            }
        }

        keep_awake.set_mode(KeepAwakeMode::None);
        let after = wait_for_assertion(&reason, false);
        assert!(
            !after.contains(&reason),
            "the released assertion is gone from pmset:\n{after}"
        );
        if let Some(header) = after
            .lines()
            .find(|line| line.contains("PreventUserIdleDisplaySleep"))
        {
            eprintln!("pmset after release: {}", header.trim());
        }
        eprintln!("pmset after release: no line names the test's assertion");
    }
}
