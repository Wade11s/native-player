//! The libmpv diagnostics module the TSX side can call (`MpvLibrary.probe()`).
//!
//! This is the seam the Checkup screen (P2.x) and the settings "Playback
//! engine" row build on: it reports whether a libmpv dylib was found, which
//! one, and both version numbers — without ever creating a playback handle.
//!
//! `probe()` is a synchronous call from JS, so it blocks the engine thread for
//! one `dlopen` plus one throwaway silent core (~0.13 s measured on the dev
//! machine with Homebrew mpv). Call it on demand (Checkup, About), never in a
//! render path. It never throws: a machine without libmpv gets a structured
//! status the UI can display (SPEC §7.1).

use nsh_core::prelude::*;

use super::abi;
use super::library::{LoadedLibmpv, locate};

/// What the shell needs to know about the libmpv on this machine.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct LibmpvStatus {
    /// Whether `dlopen` + symbol resolution + the version check succeeded.
    pub found: bool,
    /// The dylib path (or bare name) that was selected, empty when nothing
    /// was found.
    pub path: String,
    /// Why it was selected: `"explicit override (NATIVEPLAYER_LIBMPV)"`,
    /// `"app bundle Contents/Frameworks"`, `"Homebrew (Apple Silicon)"`, …
    pub source: String,
    /// Client API version as `(major << 16) | minor` (e.g. `131078` for
    /// `2.6`).
    pub client_api_version: u32,
    /// Client API version as `"2.6"`.
    pub client_api: String,
    /// The mpv build string without creating a playback session
    /// (`"mpv v0.42.0"`), empty when unavailable.
    pub version: String,
    /// Upstream `LibProblem`-style kind when something is wrong: `"missing"`,
    /// `"wont_load"`, `"too_old"`, `"symbol_missing"`; empty on success.
    pub error_kind: String,
    /// Human readable error with every candidate that was tried; empty on
    /// success.
    pub error: String,
}

/// The libmpv diagnostics module, imported from `player-core` in TSX.
#[module]
pub struct MpvLibrary;

#[module]
impl MpvLibrary {
    /// The minimum client API version this build requires, as `"2.2"`.
    pub fn required_client_api() -> String {
        format!(
            "{}.{}",
            abi::MIN_CLIENT_API_VERSION >> 16,
            abi::MIN_CLIENT_API_VERSION & 0xffff
        )
    }

    /// Locate libmpv (a cheap `stat` of the SPEC §7.1 candidates) without
    /// loading it or creating an mpv core.
    pub fn locate() -> LibmpvStatus {
        match locate(None) {
            Ok(location) => LibmpvStatus {
                found: true,
                path: location.path,
                source: location.source.to_owned(),
                ..LibmpvStatus::default()
            },
            Err(error) => LibmpvStatus {
                found: false,
                error_kind: error.problem_kind().to_owned(),
                error: error.to_string(),
                source: String::new(),
                ..LibmpvStatus::default()
            },
        }
    }

    /// Load libmpv, resolve its symbols, check the client API version and read
    /// the runtime build string from a throwaway silent core (`vo=null`,
    /// `ao=null`, no scripts: it can never make a sound or open a window).
    ///
    /// Blocks for roughly 0.1–0.15 s on the dev machine; use it on demand.
    pub fn probe() -> LibmpvStatus {
        match LoadedLibmpv::load() {
            Ok(library) => LibmpvStatus {
                found: true,
                path: library.path().to_owned(),
                source: library.source().to_owned(),
                client_api_version: library.client_api_version(),
                client_api: library.client_api_string(),
                version: library.runtime_version().unwrap_or_default(),
                error_kind: String::new(),
                error: String::new(),
            },
            Err(error) => LibmpvStatus {
                found: false,
                path: locate(None)
                    .map(|location| location.path)
                    .unwrap_or_default(),
                error_kind: error.problem_kind().to_owned(),
                error: error.to_string(),
                ..LibmpvStatus::default()
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_defaults_are_not_found() {
        let status = LibmpvStatus::default();
        assert!(!status.found);
        assert!(status.path.is_empty());
        assert!(status.client_api.is_empty());
        assert!(status.error.is_empty());
    }

    #[test]
    fn locate_never_creates_a_core() {
        // Either a path (dev machine, bundle) or a structured error (CI), but
        // never a panic and never a loaded library.
        let status = MpvLibrary::locate();
        if status.found {
            assert!(!status.path.is_empty(), "a found location names its path");
            assert_eq!(status.client_api_version, 0, "locate does not dlopen");
            assert!(status.error.is_empty());
            assert!(!status.source.is_empty());
        } else {
            assert!(!status.error.is_empty());
            assert!(!status.error_kind.is_empty());
        }
    }

    #[test]
    fn required_client_api_is_the_spec_floor() {
        assert_eq!(MpvLibrary::required_client_api(), "2.2");
    }
}
