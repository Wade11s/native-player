//! Asking libmpv for the frame it has on show, off the UI thread.
//!
//! Upstream (`gridplayer/mpv_player/player.py:1563-1577`, GPL-3.0-or-later):
//!
//! ```text
//! self.mpv.command_async("screenshot-raw", "video", callback=taken)
//! ```
//!
//! That is the **`video`** mode: the clean decoded picture, without burned-in
//! soft subtitles and without the OSD. It is an asynchronous command upstream
//! answers on mpv's event thread; this port makes the same command with
//! `mpv_command_ret`, which blocks until the frame is ready, and therefore
//! only ever runs on a worker thread ([`capture_on_worker`] and
//! [`capture_and_save_on_worker`]). Nothing here is called from the UI thread.
//!
//! The command's argv is exactly `["screenshot-raw", "video"]`, pinned by a
//! unit test, so the mode cannot drift to `subtitles` or `window`.
//!
//! A handle that is playing must keep a real video output; a **silent probe
//! handle** (`vo=null`, `ao=null`) also answers `screenshot-raw` — verified
//! against libmpv 0.42 on macOS, which is what makes the integration test in
//! `tests/snapshot_capture.rs` possible without ever creating a window.

use std::ffi::CString;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use crate::ffi::abi::{self, MpvNode};
use crate::ffi::{LoadedLibmpv, MpvHandle};

use super::error::SnapshotError;
use super::naming::{SaveRequest, SavedScreenshot, save_screenshot};
use super::pixels::{CapturedFrame, NodeGuard, frame_from_node};

/// `screenshot-raw`'s mode: the clean video frame, without subtitles or OSD
/// (upstream `player.py:1574`).
pub const SCREENSHOT_MODE_VIDEO: &str = "video";

/// The exact command argv, in one place so a test can pin it.
pub fn screenshot_argv() -> [&'static str; 2] {
    ["screenshot-raw", SCREENSHOT_MODE_VIDEO]
}

/// How long a capture may take before the caller is told it timed out.
///
/// A 4K frame's grab plus encode is tens of milliseconds; ten seconds is the
/// "something is wrong" bound, not an expected duration, and it keeps a stuck
/// mpv from hanging a save forever.
pub const CAPTURE_BUDGET: Duration = Duration::from_secs(10);

/// The name of the thread a capture runs on (logs and crash reports).
pub const WORKER_NAME: &str = "snapshot-capture";

/// Run `screenshot-raw` on `handle` and return the guarded node tree.
///
/// The guard owns the tree: `mpv_free_node_contents` runs exactly once on
/// every path, including a refused command (libmpv may have written a partial
/// node before it failed).
pub fn screenshot_node(
    handle: &MpvHandle,
    library: &LoadedLibmpv,
) -> Result<NodeGuard, SnapshotError> {
    if handle.library_path() != library.path() {
        return Err(SnapshotError::Internal(format!(
            "the handle ({}) and the loaded libmpv ({}) are different libraries",
            handle.library_path(),
            library.path()
        )));
    }

    let args = screenshot_argv();
    let strings: Vec<CString> = args
        .iter()
        .map(|argument| {
            CString::new(*argument)
                .map_err(|_| SnapshotError::Internal(format!("{argument} is not a C string")))
        })
        .collect::<Result<_, _>>()?;

    let mut pointers: Vec<*const std::ffi::c_char> =
        strings.iter().map(|string| string.as_ptr()).collect();
    pointers.push(std::ptr::null());

    let symbols = library.symbols();
    let mut node = MpvNode::none();

    // SAFETY: `handle` is initialized and alive for the call (the caller owns
    // it); the argv is NUL-terminated and outlives the call; `node` is a
    // valid out-parameter that libmpv fills or clears.
    let code = unsafe { (symbols.command_ret)(handle.raw(), pointers.as_ptr(), &mut node) };

    let mut guard = NodeGuard::new(node, symbols.free_node_contents);

    if code < 0 {
        let error = library.error(code).to_string();
        // Free whatever libmpv wrote before it refused: once, here.
        guard.release_now();
        return Err(SnapshotError::Mpv(error));
    }

    Ok(guard)
}

/// The frame `handle` has on show, copied into an owned `RGBA8` buffer.
///
/// The node is freed as soon as its bytes are copied (the guard's drop), so
/// nothing of libmpv's lives past this call.
pub fn capture_frame(
    handle: &MpvHandle,
    library: &LoadedLibmpv,
) -> Result<CapturedFrame, SnapshotError> {
    let guard = screenshot_node(handle, library)?;

    if guard.node().format == abi::format::NONE {
        return Err(SnapshotError::NoFrame);
    }

    frame_from_node(guard.node())
}

/// [`capture_frame`] on a worker thread, with [`CAPTURE_BUDGET`]'s bound.
///
/// The caller waits on a channel, never on mpv; the thread that called this
/// may be the shell's blocking pool but is never the render or event thread.
/// The library is loaded on the worker (it is process-wide and cheap after the
/// first load) so nothing non-`Send` crosses.
pub fn capture_on_worker(handle: Arc<MpvHandle>) -> Result<CapturedFrame, SnapshotError> {
    let expected_library = handle.library_path().to_owned();
    let (sender, receiver) = mpsc::channel();

    std::thread::Builder::new()
        .name(WORKER_NAME.to_owned())
        .spawn(move || {
            let result = LoadedLibmpv::load()
                .map_err(|error| SnapshotError::Mpv(error.to_string()))
                .and_then(|library| {
                    if library.path() != expected_library {
                        return Err(SnapshotError::Internal(format!(
                            "the handle's libmpv ({expected_library}) is not the one that loaded ({})",
                            library.path()
                        )));
                    }
                    capture_frame(&handle, &library)
                });
            // The receiver may have timed out; a harmless failed send.
            let _ = sender.send(result);
        })
        .map_err(|error| {
            SnapshotError::Internal(format!("the capture worker did not start: {error}"))
        })?;

    receive_within(&receiver)
}

/// Capture a frame and save it, both on a worker thread.
pub fn capture_and_save_on_worker(
    handle: Arc<MpvHandle>,
    request: SaveRequest,
) -> Result<SavedScreenshot, SnapshotError> {
    let expected_library = handle.library_path().to_owned();
    let (sender, receiver) = mpsc::channel();

    std::thread::Builder::new()
        .name(WORKER_NAME.to_owned())
        .spawn(move || {
            let result = LoadedLibmpv::load()
                .map_err(|error| SnapshotError::Mpv(error.to_string()))
                .and_then(|library| {
                    if library.path() != expected_library {
                        return Err(SnapshotError::Internal(format!(
                            "the handle's libmpv ({expected_library}) is not the one that loaded ({})",
                            library.path()
                        )));
                    }
                    let frame = capture_frame(&handle, &library)?;
                    save_screenshot(&frame, &request)
                });
            let _ = sender.send(result);
        })
        .map_err(|error| {
            SnapshotError::Internal(format!("the capture worker did not start: {error}"))
        })?;

    receive_within(&receiver)
}

/// Wait for a worker's answer, bounded by [`CAPTURE_BUDGET`].
fn receive_within<T>(
    receiver: &mpsc::Receiver<Result<T, SnapshotError>>,
) -> Result<T, SnapshotError> {
    match receiver.recv_timeout(CAPTURE_BUDGET) {
        Ok(answer) => answer,
        Err(RecvTimeoutError::Timeout) => Err(SnapshotError::Timeout(
            u64::try_from(CAPTURE_BUDGET.as_millis()).unwrap_or(10_000),
        )),
        Err(RecvTimeoutError::Disconnected) => Err(SnapshotError::Internal(
            "the capture worker ended without an answer".to_owned(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_is_screenshot_raw_with_the_video_mode() {
        // Upstream `player.py:1574`: `command_async("screenshot-raw", "video")`.
        assert_eq!(screenshot_argv(), ["screenshot-raw", "video"]);
        assert_eq!(SCREENSHOT_MODE_VIDEO, "video");
    }

    #[test]
    fn the_worker_name_is_stable() {
        assert_eq!(WORKER_NAME, "snapshot-capture");
        assert!(CAPTURE_BUDGET >= Duration::from_secs(1));
    }
}
