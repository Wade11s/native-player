//! Platform integration: the native file panels (`Panel`), the path and
//! media-type conventions they share with the rest of the app, and the macOS
//! VideoToolbox research helpers (P0.5, issue #6).
//!
//! Layers, from the bottom up:
//!
//! - [`paths`] — absolute POSIX path ↔ `file://` URI, extensions, file names:
//!   pure string rules, identical on every platform and every door into the
//!   app (panels, drag and drop, CLI, `openFiles`).
//! - [`media`] — which extensions the app plays and which playlists it reads,
//!   checked against `nsh.json`'s Launch Services declarations.
//! - [`spec`] — a panel request as data ([`spec::PanelSpec`]) and the
//!   configuration read-back ([`spec::PanelConfig`]), so the AppKit layer only
//!   applies and reports, never decides.
//! - [`panel`] — the `Panel` module TSX calls: `Panel.pickVideos(...)` → the
//!   chosen absolute paths, `Panel.savePlaylist(...)` → the chosen path.
//! - `macos` — the AppKit implementation (`NSOpenPanel`/`NSSavePanel` as
//!   window sheets) and the VideoToolbox decision helpers, both `cfg`-gated:
//!   elsewhere the seam answers "nothing was picked" and the crate still
//!   compiles and tests.
//!
//! Panels answer **paths only**. Nothing in this module reads a file's bytes:
//! a multi-gigabyte video never crosses the Rust → TSX bridge (SPEC §10.4).

pub mod media;
pub mod panel;
pub mod paths;
pub mod spec;
pub mod videotoolbox;

#[cfg(target_os = "macos")]
pub mod macos;

/// A one-shot answer from a platform callback to an async module function
/// (the panels' completion handlers; see [`macos::panels`]).
#[cfg(target_os = "macos")]
mod oneshot;

pub use panel::Panel;
pub use spec::{PanelConfig, PanelKind, PanelSpec};
