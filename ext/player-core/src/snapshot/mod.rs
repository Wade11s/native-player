//! Video snapshots (P2.6, issue #21): a cell's clean frame to a file or the
//! clipboard, with Finder reveal.
//!
//! This is **frame screenshots**, not upstream's layout `SnapshotsManager`
//! (grid state plus video positions, `player/managers/snapshots.py`): the
//! feature users get here is upstream's `utils/screenshots.py` plus
//! `video_block_screenshot.py` and `mpv_player/player.py`'s
//! `take_screenshot` — the picture a cell has on show.
//!
//! Layers, from the bottom up:
//!
//! - [`pixels`] — `screenshot-raw`'s `mpv_node` map (bgr0 and friends), stride
//!   handling including bottom-up rows, and the `NodeGuard` that frees the
//!   node tree exactly once.
//! - [`capture`] — the `screenshot-raw` `"video"` command on a worker thread,
//!   bounded by [`capture::CAPTURE_BUDGET`], and the saved-file job.
//! - [`naming`] — upstream's filename template specifiers, sanitization,
//!   screenshots folder resolution, `%n` / " (N)" collision candidates and the
//!   atomic file reservation.
//! - [`cut`] — the on-show cut/reshape, over [`crate::geometry`] (P1.5).
//! - [`encode`] — PNG lossless and JPEG at the setting's quality (`image`,
//!   `png` + `jpeg` only).
//! - [`finder`] — "Show in Finder" / "Open Screenshots Folder" as an argv
//!   array through an injected launcher.
//! - `pasteboard_macos` — the PNG on the pasteboard, `&NSPasteboard` explicit
//!   so a test can never reach the user's real clipboard.
//! - [`bridge`] — `Snapshot`, the `#[module]` TSX imports: the pure naming
//!   rules, and the production clipboard/Finder intents.
//!
//! Nothing here runs on the UI thread: a capture is a worker thread whose
//! result arrives as an encoded file, and the raw `RGBA8` buffer never
//! crosses into TSX (SPEC §8, issue #21).
//!
//! The live-session seam is
//! [`crate::engine::session::PlayerSession::capture_handle`] (an add-only
//! engine accessor that takes the session's command lock and checks
//! `is_closing` inside it), and [`bridge::capture_to_file_with`] is the job
//! `Snapshot::capture_to_file` runs on NSH's blocking pool: session id →
//! handle → `screenshot-raw video` → encode → atomic write → path.

pub mod bridge;
pub mod capture;
pub mod cut;
pub mod encode;
pub mod error;
pub mod finder;
pub mod naming;
#[cfg(target_os = "macos")]
pub mod pasteboard_macos;
pub mod pixels;

pub use bridge::{Snapshot, capture_to_file_with};
pub use capture::{
    CAPTURE_BUDGET, capture_and_save_on_worker, capture_frame, capture_on_worker, screenshot_argv,
    screenshot_node,
};
pub use cut::{Cut, ScreenshotView};
pub use encode::{apply_view, encode_frame, encode_jpeg, encode_png};
pub use error::SnapshotError;
pub use finder::{FinderLauncher, OpenCommandLauncher, open_folder, reveal_in_finder};
pub use naming::{
    CandidatePaths, DEFAULT_STEM, LocalDateTime, MAX_EXTENSION_LENGTH, MAX_NAME_TRIES,
    MAX_STEM_LENGTH, MAX_TITLE_LENGTH, SCREENSHOT_FORMATS, SCREENSHOTS_DIR_NAME, SaveRequest,
    SavedScreenshot, ScreenshotDefaults, ScreenshotFormat, ScreenshotName, candidate_paths,
    has_counter, position_txt, render_filename, reserve_path, sanitize_filename, save_screenshot,
    save_screenshot_with, screenshots_dir, screenshots_dir_with, unknown_specifiers,
};
pub use pixels::{CapturedFrame, NodeGuard, RawScreenshot, frame_from_node, frame_from_raw};
