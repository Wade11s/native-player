//! Structured errors for loading and driving libmpv.
//!
//! Upstream GridPlayer (`gridplayer/utils/media_libs.py`, GPL-3.0-or-later)
//! distinguishes `MISSING`, `WONT_LOAD` and `TOO_OLD` library problems; the
//! same three kinds survive here as [`LibLoadError::problem_kind`] so the
//! Checkup screen can keep that vocabulary, and every error carries the
//! diagnostics an agent or user needs to fix the problem (SPEC §7.1).

use std::fmt;

use super::abi::MpvErrorCode;

/// One attempted library candidate and what went wrong with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadAttempt {
    /// The candidate, as offered to `dlopen` (an absolute path, or a bare
    /// dylib name for the default loader search).
    pub path: String,
    /// How the candidate was chosen (see the loader's search order).
    pub source: &'static str,
    /// Human readable failure detail (`dlerror`, or "no such file").
    pub detail: String,
}

impl LoadAttempt {
    /// Whether the candidate exists on disk but could not be loaded.
    pub fn exists(&self) -> bool {
        self.detail != NOT_FOUND_DETAIL
    }
}

const NOT_FOUND_DETAIL: &str = "no such file";

/// Why libmpv could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibLoadError {
    /// No candidate could be loaded — or an explicit override path does not
    /// exist. `attempted` holds every candidate with its per-path detail.
    LibraryNotFound {
        /// Every candidate that was tried, in search order.
        attempted: Vec<LoadAttempt>,
    },
    /// A candidate exists but `dlopen` rejected it (wrong architecture,
    /// broken dependency, not a Mach-O file, …). An explicit override never
    /// falls back to another candidate, so tests and dev overrides are
    /// deterministic (SPEC §7.1).
    LibraryLoadFailed {
        /// The path handed to `dlopen`.
        path: String,
        /// `dlerror()` output.
        detail: String,
    },
    /// The library loaded but its client API is older than
    /// [`super::abi::MIN_CLIENT_API_VERSION`].
    VersionTooOld {
        /// Version reported by `mpv_client_api_version()`.
        found: u32,
        /// The minimum we accept.
        required: u32,
    },
    /// The library loaded but a required symbol is missing (an incompatible
    /// or incomplete libmpv build).
    SymbolMissing {
        /// The first missing symbol name.
        name: String,
    },
}

impl LibLoadError {
    /// The upstream `LibProblem`-style kind: `"missing"`, `"wont_load"`,
    /// `"too_old"` or `"symbol_missing"`.
    pub fn problem_kind(&self) -> &'static str {
        match self {
            LibLoadError::LibraryNotFound { .. } => "missing",
            LibLoadError::LibraryLoadFailed { .. } => "wont_load",
            LibLoadError::VersionTooOld { .. } => "too_old",
            LibLoadError::SymbolMissing { .. } => "symbol_missing",
        }
    }

    /// Every candidate that was tried, with its detail (empty for the
    /// non-search variants).
    pub fn attempts(&self) -> &[LoadAttempt] {
        match self {
            LibLoadError::LibraryNotFound { attempted } => attempted,
            _ => &[],
        }
    }
}

impl fmt::Display for LibLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LibLoadError::LibraryNotFound { attempted } => {
                write!(f, "libmpv was not found; tried ")?;
                if attempted.is_empty() {
                    return write!(f, "no candidates");
                }
                for (index, attempt) in attempted.iter().enumerate() {
                    if index > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{} ({})", attempt.path, attempt.detail)?;
                }
                Ok(())
            }
            LibLoadError::LibraryLoadFailed { path, detail } => {
                write!(f, "libmpv at {path} failed to load: {detail}")
            }
            LibLoadError::VersionTooOld { found, required } => write!(
                f,
                "libmpv client API {}.{} is too old; {}.{} or newer is required \
                 (libmpv 0.37+)",
                found >> 16,
                found & 0xffff,
                required >> 16,
                required & 0xffff,
            ),
            LibLoadError::SymbolMissing { name } => {
                write!(f, "libmpv is missing the required symbol {name}")
            }
        }
    }
}

impl std::error::Error for LibLoadError {}

/// A libmpv call failed with one of its error codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MpvError {
    /// The negative `mpv_error` code (or a synthesized code when libmpv did
    /// not fail, e.g. a NUL byte in a Rust string).
    pub code: MpvErrorCode,
    /// Human readable message, from `mpv_error_string()` when available.
    pub message: String,
}

impl MpvError {
    /// Build an error with an explicit message (no libmpv call involved).
    pub fn new(code: MpvErrorCode, message: impl Into<String>) -> Self {
        MpvError {
            code,
            message: message.into(),
        }
    }

    /// Whether the failure means "property exists but is unavailable right
    /// now" (e.g. `video-params` before a file is loaded).
    pub fn is_unavailable(&self) -> bool {
        self.code == super::abi::error::PROPERTY_UNAVAILABLE
            || self.code == super::abi::error::PROPERTY_NOT_FOUND
    }
}

impl fmt::Display for MpvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "libmpv error {}: {}", self.code, self.message)
    }
}

impl std::error::Error for MpvError {}
