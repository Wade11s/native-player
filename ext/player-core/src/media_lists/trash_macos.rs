//! The real macOS move to the Trash (P3.5, issue #29).
//!
//! One call: `-[NSFileManager trashItemAtURL:resultingItemURL:error:]`. It is
//! the same API Finder's *Move to Trash* uses, so what it moves sits in the
//! Trash with **Put Back** available, and it works headless (it is a plain
//! filesystem API, no window, no prompt).
//!
//! What this module deliberately does **not** do:
//!
//! - it never deletes: there is no `removeItemAtURL`, no `unlink`, no
//!   `std::fs::remove_file`, and no fallback of any kind when the move fails.
//!   A failure is an `Err` with the system's own `localizedDescription`;
//! - it never touches the Trash's contents. Only the URL the API hands back is
//!   ever named, which is what [`put_back`] restores in the integration test.
//!
//! The `objc2` bindings are the ones this crate already depends on
//! (`objc2 = 0.6.5`, `objc2-foundation = 0.3.2`, whose default features
//! include `NSFileManager`, `NSURL` and `NSError`): no `Cargo.toml` change.

use std::path::{Path, PathBuf};

/// Move `path` to the Trash, answering where it went.
///
/// `Err` carries a message fit for the user: the system's
/// `NSError.localizedDescription`, or a plain one when the system gave none.
#[cfg(target_os = "macos")]
pub fn move_to_trash(path: impl AsRef<Path>) -> Result<PathBuf, String> {
    use objc2::rc::autoreleasepool;
    use objc2::rc::Retained;
    use objc2_foundation::{NSFileManager, NSString, NSURL};

    let path = path.as_ref();
    let source = path.to_string_lossy().into_owned();

    autoreleasepool(|_| {
        let manager = NSFileManager::defaultManager();
        let url = NSURL::fileURLWithPath(&NSString::from_str(&source));

        let mut resulting: Option<Retained<NSURL>> = None;

        match manager.trashItemAtURL_resultingItemURL_error(&url, Some(&mut resulting)) {
            Ok(()) => Ok(resulting
                .and_then(|url| url.path().map(|path| PathBuf::from(path.to_string())))
                .unwrap_or_else(|| path.to_path_buf())),
            Err(error) => {
                let reason = error.localizedDescription().to_string();

                Err(if reason.trim().is_empty() {
                    "the file could not be moved to the Trash".to_owned()
                } else {
                    reason
                })
            }
        }
    })
}

/// Move a trashed file back where it came from — the Trash's **Put Back**.
///
/// Only the integration test calls this, with the exact URL the move handed
/// back, so the test leaves the Trash as it found it. It is not wired to any
/// user action.
#[cfg(target_os = "macos")]
pub fn put_back(trash_url: impl AsRef<Path>, original: impl AsRef<Path>) -> Result<(), String> {
    use objc2::rc::autoreleasepool;
    use objc2_foundation::{NSFileManager, NSString, NSURL};

    let trash_url = trash_url.as_ref().to_string_lossy().into_owned();
    let original = original.as_ref().to_string_lossy().into_owned();

    autoreleasepool(|_| {
        let manager = NSFileManager::defaultManager();
        let from = NSURL::fileURLWithPath(&NSString::from_str(&trash_url));
        let to = NSURL::fileURLWithPath(&NSString::from_str(&original));

        manager
            .moveItemAtURL_toURL_error(&from, &to)
            .map_err(|error| error.localizedDescription().to_string())
    })
}

/// A platform without the macOS Trash: the only supported one is macOS, and
/// this answers a clear error rather than deleting anything.
#[cfg(not(target_os = "macos"))]
pub fn move_to_trash(path: impl AsRef<Path>) -> Result<PathBuf, String> {
    let _ = path;
    Err("moving files to the Trash is only supported on macOS".to_owned())
}

/// See the macOS version; nothing to put back anywhere else.
#[cfg(not(target_os = "macos"))]
pub fn put_back(trash_url: impl AsRef<Path>, original: impl AsRef<Path>) -> Result<(), String> {
    let _ = (trash_url, original);
    Err("moving files out of the Trash is only supported on macOS".to_owned())
}
