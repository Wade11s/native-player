//! The macOS platform layer: native file panels (P0.5, issue #6), the
//! VideoToolbox research helpers, the IOKit display-sleep assertion and the
//! `NSCursor` calls behind the windowing module (P1.8, issue #14).
//!
//! Everything here is `#[cfg(target_os = "macos")]`-only and kept behind
//! [`super`]'s small platform seam, so the crate (and `cargo test`) still
//! builds where AppKit does not exist; the seam answers "nothing was picked"
//! there.

pub mod cursor;
pub mod panels;
pub mod power;
pub use super::videotoolbox;
