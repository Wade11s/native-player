//! The macOS platform layer: native file panels and the VideoToolbox
//! research helpers (P0.5, issue #6).
//!
//! Everything here is `#[cfg(target_os = "macos")]`-only and kept behind
//! [`super`]'s small platform seam, so the crate (and `cargo test`) still
//! builds where AppKit does not exist; the seam answers "nothing was picked"
//! there.

pub mod panels;
pub mod videotoolbox;
