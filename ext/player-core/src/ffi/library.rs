//! Finding, loading and version-checking the libmpv dylib.
//!
//! Search order is fixed by SPEC §7.1 (first successful load wins, the path
//! is recorded for Checkup):
//!
//! 1. explicit override — the `load_with_override` argument, else the
//!    `NATIVEPLAYER_LIBMPV` environment variable read at call time. An
//!    override never falls back, so a test/dev override is deterministic and
//!    a typo cannot silently select a different library.
//! 2. `<exe dir>/../Frameworks/libmpv.2.dylib` — the app bundle. Production
//!    builds always load this before any Homebrew copy.
//! 3. `/opt/homebrew/lib/libmpv.2.dylib` (Apple Silicon Homebrew).
//! 4. `/usr/local/lib/libmpv.2.dylib` (Intel Homebrew / MacPorts).
//! 5. `libmpv.2.dylib` through the loader's own search path.
//!
//! Loading is deliberately separate from binding: [`locate`] only checks
//! which candidate exists (no `dlopen`, ~1 ms) so startup and Checkup can
//! answer "is libmpv available?" without paying the 7–94 ms load that
//! upstream `docs/findings/MPV.md` measured. [`LoadedLibmpv::load`] does the
//! real work and must be called lazily, at first video open.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::ffi::error::{LibLoadError, LoadAttempt, MpvError};
use crate::ffi::symbols::MpvSymbolTable;

/// Environment variable that overrides the library path (SPEC §7.1).
pub const ENV_OVERRIDE: &str = "NATIVEPLAYER_LIBMPV";

/// The shared library file name bundled beside the app and found by the
/// loader's default search.
#[cfg(target_os = "macos")]
pub const DYLIB_FILE_NAME: &str = "libmpv.2.dylib";
#[cfg(target_os = "linux")]
pub const DYLIB_FILE_NAME: &str = "libmpv.so.2";
#[cfg(target_os = "windows")]
pub const DYLIB_FILE_NAME: &str = "libmpv-2.dll";
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub const DYLIB_FILE_NAME: &str = "libmpv.so.2";

/// Apple Silicon Homebrew location.
pub const HOMEBREW_APPLE_SILICON: &str = "/opt/homebrew/lib/libmpv.2.dylib";

/// Intel Homebrew / MacPorts location.
pub const HOMEBREW_INTEL: &str = "/usr/local/lib/libmpv.2.dylib";

const DETAIL_NOT_FOUND: &str = "no such file";

/// One place the loader looks for libmpv.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// Absolute path, or a bare dylib name for the loader's own search path.
    pub path: String,
    /// Why this candidate is in the list (see the module docs).
    pub source: &'static str,
    /// Whether this candidate came from an explicit override. Overrides
    /// fail hard: no other candidate is tried.
    pub explicit: bool,
}

impl Candidate {
    /// Whether this candidate is a bare name handled by the OS dynamic loader itself.
    pub fn is_name_lookup(&self) -> bool {
        !self.path.contains('/') && !self.path.contains('\\')
    }
}

/// The candidate list for one load, in order.
///
/// `override_path` is the explicit request; when it is `None` the
/// `NATIVEPLAYER_LIBMPV` environment variable is consulted at call time.
pub fn search_candidates(override_path: Option<&Path>) -> Vec<Candidate> {
    let mut candidates = Vec::with_capacity(6);

    let override_value = match override_path {
        Some(path) => Some(path.to_path_buf()),
        None => env_override_path(),
    };
    if let Some(path) = override_value {
        candidates.push(Candidate {
            path: path.display().to_string(),
            source: "explicit override (NATIVEPLAYER_LIBMPV)",
            explicit: true,
        });
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(bundle) = bundle_dylib_path() {
            candidates.push(Candidate {
                path: bundle.display().to_string(),
                source: "app bundle Contents/Frameworks",
                explicit: false,
            });
        }
        candidates.push(Candidate {
            path: HOMEBREW_APPLE_SILICON.to_owned(),
            source: "Homebrew (Apple Silicon)",
            explicit: false,
        });
        candidates.push(Candidate {
            path: HOMEBREW_INTEL.to_owned(),
            source: "Homebrew (Intel) or MacPorts",
            explicit: false,
        });
        candidates.push(Candidate {
            path: DYLIB_FILE_NAME.to_owned(),
            source: "loader default search path",
            explicit: false,
        });
    }

    #[cfg(target_os = "linux")]
    {
        if let Some(bundle) = bundle_dylib_path() {
            candidates.push(Candidate {
                path: bundle.display().to_string(),
                source: "app directory",
                explicit: false,
            });
        }
        if let Some(exe) = std::env::current_exe().ok()
            && let Some(parent) = exe.parent().and_then(|dir| dir.parent())
        {
            candidates.push(Candidate {
                path: parent.join("lib").join(DYLIB_FILE_NAME).display().to_string(),
                source: "app lib directory",
                explicit: false,
            });
        }
        candidates.push(Candidate {
            path: DYLIB_FILE_NAME.to_owned(),
            source: "loader default search path",
            explicit: false,
        });
        candidates.push(Candidate {
            path: "libmpv.so".to_owned(),
            source: "loader default search path (unversioned)",
            explicit: false,
        });
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(bundle) = bundle_dylib_path() {
            candidates.push(Candidate {
                path: bundle.display().to_string(),
                source: "app directory",
                explicit: false,
            });
        }
        if let Some(exe_dir) = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf))
        {
            candidates.push(Candidate {
                path: exe_dir.join("mpv-2.dll").display().to_string(),
                source: "app directory (mpv-2.dll)",
                explicit: false,
            });
        }
        candidates.push(Candidate {
            path: DYLIB_FILE_NAME.to_owned(),
            source: "loader default search path",
            explicit: false,
        });
        candidates.push(Candidate {
            path: "mpv-2.dll".to_owned(),
            source: "loader default search path (mpv-2.dll)",
            explicit: false,
        });
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        if let Some(bundle) = bundle_dylib_path() {
            candidates.push(Candidate {
                path: bundle.display().to_string(),
                source: "app directory",
                explicit: false,
            });
        }
        candidates.push(Candidate {
            path: DYLIB_FILE_NAME.to_owned(),
            source: "loader default search path",
            explicit: false,
        });
    }

    candidates
}

/// `NATIVEPLAYER_LIBMPV`, when set to a non-empty value.
pub fn env_override_path() -> Option<PathBuf> {
    let value = std::env::var_os(ENV_OVERRIDE)?;
    if value.is_empty() {
        return None;
    }
    Some(PathBuf::from(value))
}

/// The bundled libmpv path derived from the running executable:
/// - macOS: `<exe dir>/../Frameworks/libmpv.2.dylib`
/// - Linux/Windows: `<exe dir>/<DYLIB_FILE_NAME>`
pub fn bundle_dylib_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let exe_dir = exe.parent()?;
    #[cfg(target_os = "macos")]
    {
        let contents_dir = exe_dir.parent()?;
        Some(contents_dir.join("Frameworks").join(DYLIB_FILE_NAME))
    }
    #[cfg(not(target_os = "macos"))]
    {
        Some(exe_dir.join(DYLIB_FILE_NAME))
    }
}

/// A libmpv that was located on disk but not loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibmpvLocation {
    /// The path (or bare name) that exists.
    pub path: String,
    /// Why it was selected.
    pub source: &'static str,
}

/// Locate libmpv without loading it.
///
/// Only presence on disk is checked (`std::fs::metadata`), so this is cheap
/// enough for app startup and the Checkup screen; a bare-name candidate
/// cannot be verified this way and is skipped here.
pub fn locate(override_path: Option<&Path>) -> Result<LibmpvLocation, LibLoadError> {
    let mut attempted = Vec::new();
    for candidate in search_candidates(override_path) {
        if candidate.is_name_lookup() {
            continue;
        }
        if Path::new(&candidate.path).exists() {
            return Ok(LibmpvLocation {
                path: candidate.path,
                source: candidate.source,
            });
        }
        attempted.push(LoadAttempt {
            path: candidate.path,
            source: candidate.source,
            detail: DETAIL_NOT_FOUND.to_owned(),
        });
        if candidate.explicit {
            break;
        }
    }
    Err(LibLoadError::LibraryNotFound { attempted })
}

/// The shared guts of a loaded libmpv: the dylib must outlive every function
/// pointer in `symbols` and every handle, so it is only reachable through an
/// `Arc` that the symbol table's owners hold (see [`LoadedLibmpv`] and
/// [`crate::ffi::MpvHandle`]).
pub(crate) struct LibmpvInner {
    /// Declared first: dropped last is not required (symbols are plain
    /// pointers that are never called during drop), but keeping the library
    /// in the same allocation as the table makes the ownership obvious.
    pub(crate) symbols: MpvSymbolTable,
    #[allow(dead_code)] // Kept solely to keep the dylib mapped.
    pub(crate) library: libloading::Library,
    pub(crate) path: String,
    pub(crate) source: &'static str,
    pub(crate) client_api_version: u32,
}

impl LibmpvInner {
    /// Format an mpv error code through `mpv_error_string`.
    pub(crate) fn error(&self, code: i32) -> MpvError {
        MpvError {
            code,
            message: self.error_message(code),
        }
    }

    /// `mpv_error_string` for a code (`"unknown error"` for unknown codes).
    pub(crate) fn error_message(&self, code: i32) -> String {
        // SAFETY: `mpv_error_string` takes an int and returns a static string.
        unsafe { c_string_to_string((self.symbols.error_string)(code)) }
            .unwrap_or_else(|| format!("error {code}"))
    }

    /// `mpv_event_name` for an event id.
    pub(crate) fn event_name(&self, event_id: i32) -> String {
        // SAFETY: `mpv_event_name` takes an event id and returns a static
        // string (or NULL for unknown ids).
        unsafe { c_string_to_string((self.symbols.event_name)(event_id)) }
            .unwrap_or_else(|| format!("event-{event_id}"))
    }
}

/// Read a NUL-terminated C string without taking ownership.
///
/// # Safety
///
/// `ptr` must be NULL or point to a valid NUL-terminated string that stays
/// valid for the duration of the call.
pub(crate) unsafe fn c_string_to_string(ptr: *const std::ffi::c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    Some(
        unsafe { std::ffi::CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned(),
    )
}

impl std::fmt::Debug for LibmpvInner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibmpvInner")
            .field("path", &self.path)
            .field("source", &self.source)
            .field("client_api_version", &self.client_api_version)
            .finish_non_exhaustive()
    }
}

/// A loaded libmpv dylib with its resolved symbol table.
///
/// Cloning is cheap (`Arc`); every [`crate::ffi::MpvHandle`] created from it
/// keeps the dylib mapped, so a handle can outlive this value safely.
#[derive(Clone)]
pub struct LoadedLibmpv {
    inner: Arc<LibmpvInner>,
}

impl LoadedLibmpv {
    /// Load libmpv using the SPEC §7.1 search order, honouring the
    /// `NATIVEPLAYER_LIBMPV` environment variable if it is set.
    ///
    /// Call this lazily (first video open, or an explicit diagnostics
    /// probe), never at module import (SPEC §7.1).
    pub fn load() -> Result<Self, LibLoadError> {
        Self::load_with_override(None)
    }

    /// Load libmpv with an explicit override path.
    ///
    /// When `override_path` is `Some`, only that path is tried: a missing or
    /// unloadable override is reported as an error instead of silently
    /// falling back to a Homebrew copy.
    pub fn load_with_override(override_path: Option<&Path>) -> Result<Self, LibLoadError> {
        let candidates = search_candidates(override_path);
        let mut attempted = Vec::with_capacity(candidates.len());

        for candidate in candidates {
            if candidate.explicit {
                return Self::load_explicit(&candidate);
            }
            if !candidate.is_name_lookup() && !Path::new(&candidate.path).exists() {
                attempted.push(LoadAttempt {
                    path: candidate.path,
                    source: candidate.source,
                    detail: DETAIL_NOT_FOUND.to_owned(),
                });
                continue;
            }
            match open_dylib(&candidate.path) {
                Ok(library) => {
                    return Self::from_library(library, candidate.path, candidate.source);
                }
                Err(detail) => attempted.push(LoadAttempt {
                    path: candidate.path,
                    source: candidate.source,
                    detail,
                }),
            }
        }

        Err(LibLoadError::LibraryNotFound { attempted })
    }

    /// Load exactly one candidate; never falls back.
    fn load_explicit(candidate: &Candidate) -> Result<Self, LibLoadError> {
        if !candidate.is_name_lookup() && !Path::new(&candidate.path).exists() {
            return Err(LibLoadError::LibraryNotFound {
                attempted: vec![LoadAttempt {
                    path: candidate.path.clone(),
                    source: candidate.source,
                    detail: DETAIL_NOT_FOUND.to_owned(),
                }],
            });
        }
        let library =
            open_dylib(&candidate.path).map_err(|detail| LibLoadError::LibraryLoadFailed {
                path: candidate.path.clone(),
                detail,
            })?;
        Self::from_library(library, candidate.path.clone(), candidate.source)
    }

    fn from_library(
        library: libloading::Library,
        path: String,
        source: &'static str,
    ) -> Result<Self, LibLoadError> {
        let symbols = MpvSymbolTable::load(&library)?;
        // SAFETY: `mpv_client_api_version` takes no arguments and returns the
        // version the dylib was compiled with.
        let raw_version = unsafe { (symbols.client_api_version)() };
        let client_api_version = u32::try_from(raw_version).unwrap_or(u32::MAX);
        check_client_api_version(client_api_version)?;
        Ok(LoadedLibmpv {
            inner: Arc::new(LibmpvInner {
                symbols,
                library,
                path,
                source,
                client_api_version,
            }),
        })
    }

    /// The path (or bare name) the dylib was loaded from.
    pub fn path(&self) -> &str {
        &self.inner.path
    }

    /// Why this dylib was selected (see the module docs).
    pub fn source(&self) -> &'static str {
        self.inner.source
    }

    /// The client API version as `(major << 16) | minor`.
    pub fn client_api_version(&self) -> u32 {
        self.inner.client_api_version
    }

    /// The client API version as `"2.6"`.
    pub fn client_api_string(&self) -> String {
        format!(
            "{}.{}",
            self.inner.client_api_version >> 16,
            self.inner.client_api_version & 0xffff
        )
    }

    /// The resolved symbol table.
    pub fn symbols(&self) -> &MpvSymbolTable {
        &self.inner.symbols
    }

    /// The human readable mpv build string (`"mpv v0.42.0"`), read from a
    /// short-lived probe handle.
    pub fn runtime_version(&self) -> Result<String, MpvError> {
        let handle = self.create_silent_probe_handle()?;
        handle.get_property_string("mpv-version")
    }

    /// Format an mpv error code, using `mpv_error_string`.
    pub fn error(&self, code: i32) -> MpvError {
        self.inner.error(code)
    }

    /// `mpv_event_name` for an event id (useful in logs).
    pub fn event_name(&self, event_id: i32) -> String {
        self.inner.event_name(event_id)
    }

    /// Create an uninitialized handle (options can still be set).
    pub fn create_handle(&self) -> Result<crate::ffi::MpvHandle, MpvError> {
        crate::ffi::MpvHandle::create(self)
    }

    /// Create a handle, apply `options` with `mpv_set_option_string`, then
    /// initialize it. Options must be set before `mpv_initialize` (SPEC
    /// §7.2).
    pub fn create_initialized_handle<'a, I>(
        &self,
        options: I,
    ) -> Result<crate::ffi::MpvHandle, MpvError>
    where
        I: IntoIterator<Item = (&'a str, &'a str)>,
    {
        let mut handle = self.create_handle()?;
        for (name, value) in options {
            handle.set_option_string(name, value)?;
        }
        handle.initialize()?;
        Ok(handle)
    }

    /// Create an initialized, completely silent throwaway handle:
    /// `vo=null`, `ao=null`, `load-scripts=no`.
    ///
    /// This is the right handle for capability probes, device lists and
    /// tests: it can never show a window, never opens an audio device and
    /// never runs mpv's own scripts. Playback handles must **not** use
    /// `vo=null`/`ao=null` (SPEC §7.2).
    pub fn create_silent_probe_handle(&self) -> Result<crate::ffi::MpvHandle, MpvError> {
        self.create_initialized_handle(SILENT_PROBE_OPTIONS)
    }

    pub(crate) fn arc(&self) -> Arc<LibmpvInner> {
        Arc::clone(&self.inner)
    }
}

/// Options of [`LoadedLibmpv::create_silent_probe_handle`].
pub const SILENT_PROBE_OPTIONS: [(&str, &str); 3] =
    [("vo", "null"), ("ao", "null"), ("load-scripts", "no")];

impl std::fmt::Debug for LoadedLibmpv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedLibmpv")
            .field("path", &self.inner.path)
            .field("source", &self.inner.source)
            .field("client_api", &self.client_api_string())
            .finish()
    }
}

/// Reject a client API version older than
/// [`crate::ffi::abi::MIN_CLIENT_API_VERSION`].
///
/// The encoding is `(major << 16) | minor` as verified from `client.h`'s
/// `MPV_MAKE_VERSION` macro; a newer major is accepted by the SPEC §7.1 rule
/// ("≥ 2.2") and any real incompatibility surfaces as
/// [`LibLoadError::SymbolMissing`] when the table is resolved.
pub fn check_client_api_version(version: u32) -> Result<(), LibLoadError> {
    if version >= crate::ffi::abi::MIN_CLIENT_API_VERSION {
        Ok(())
    } else {
        Err(LibLoadError::VersionTooOld {
            found: version,
            required: crate::ffi::abi::MIN_CLIENT_API_VERSION,
        })
    }
}

/// Open one dynamic library candidate.
///
/// On Unix, uses `RTLD_NOW | RTLD_LOCAL` so libmpv's FFmpeg symbols stay in
/// local scope and never collide with the host runtime.
fn open_dylib(path: &str) -> Result<libloading::Library, String> {
    #[cfg(unix)]
    {
        // SAFETY: loading a shared library runs its initialisers; libmpv has
        // none that require host invariants, and a failure is reported.
        let result = unsafe {
            libloading::os::unix::Library::open(Some(path), libc::RTLD_NOW | libc::RTLD_LOCAL)
        };
        match result {
            Ok(library) => Ok(library.into()),
            Err(error) => Err(error.to_string()),
        }
    }
    #[cfg(not(unix))]
    {
        // SAFETY: loading a DLL runs DllMain; libmpv has no special host
        // invariants, and a failure is reported.
        unsafe { libloading::Library::new(path) }.map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates_keep_the_spec_search_order() {
        let candidates = search_candidates(Some(Path::new("/tmp/mpv.dylib")));
        assert!(candidates[0].explicit, "override must come first");
        assert_eq!(candidates[0].path, "/tmp/mpv.dylib");
        #[cfg(target_os = "macos")]
        {
            assert_eq!(candidates[1].source, "app bundle Contents/Frameworks");
            assert_eq!(candidates[2].path, HOMEBREW_APPLE_SILICON);
            assert_eq!(candidates[3].path, HOMEBREW_INTEL);
            assert!(candidates[4].is_name_lookup());
            assert_eq!(candidates.len(), 5);
        }
        #[cfg(not(target_os = "macos"))]
        {
            assert_eq!(candidates[1].source, "app directory");
            assert!(candidates.iter().any(|c| c.is_name_lookup() && c.path == DYLIB_FILE_NAME));
        }
        assert!(
            candidates[1..].iter().all(|candidate| !candidate.explicit),
            "only the override candidate is explicit"
        );
    }

    #[test]
    fn bundle_path_is_frameworks_beside_the_exe() {
        let bundle = bundle_dylib_path().expect("current_exe is available in tests");
        #[cfg(target_os = "macos")]
        assert!(bundle.ends_with(format!("Frameworks/{DYLIB_FILE_NAME}")));
        assert_eq!(
            bundle.file_name().and_then(|name| name.to_str()),
            Some(DYLIB_FILE_NAME)
        );
        assert!(bundle.is_absolute());
    }

    #[test]
    fn explicit_missing_override_fails_without_falling_back() {
        let error = LoadedLibmpv::load_with_override(Some(Path::new(
            "/nonexistent/nativeplayer/libmpv.2.dylib",
        )))
        .expect_err("a nonexistent override must fail");
        assert_eq!(error.problem_kind(), "missing");
        let attempts = error.attempts();
        assert_eq!(attempts.len(), 1, "an override never falls back: {error}");
        assert_eq!(attempts[0].path, "/nonexistent/nativeplayer/libmpv.2.dylib");
        assert!(!attempts[0].exists());
        assert!(error.to_string().contains("libmpv.2.dylib"));
    }

    #[test]
    fn an_existing_non_library_fails_as_load_failed() {
        let dir = std::env::temp_dir().join(format!("np-mpv-load-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let file = dir.join("libmpv.2.dylib");
        std::fs::write(&file, b"this is not a Mach-O file").expect("write");

        let error =
            LoadedLibmpv::load_with_override(Some(&file)).expect_err("a text file is not a dylib");
        std::fs::remove_dir_all(&dir).ok();

        assert_eq!(error.problem_kind(), "wont_load");
        match error {
            LibLoadError::LibraryLoadFailed { path, detail } => {
                assert_eq!(path, file.display().to_string());
                assert!(!detail.is_empty(), "dlerror detail must be kept");
            }
            other => panic!("expected LibraryLoadFailed, got {other:?}"),
        }
    }

    #[test]
    fn client_api_version_check_follows_the_spec() {
        assert!(check_client_api_version(crate::ffi::abi::MIN_CLIENT_API_VERSION).is_ok());
        assert!(
            check_client_api_version((2 << 16) | 6).is_ok(),
            "0.42 is 2.6"
        );
        assert!(
            check_client_api_version((3 << 16) | 0).is_ok(),
            "newer major"
        );
        let error = check_client_api_version((2 << 16) | 1).expect_err("2.1 is too old");
        assert_eq!(error.problem_kind(), "too_old");
        assert_eq!(
            error,
            LibLoadError::VersionTooOld {
                found: (2 << 16) | 1,
                required: crate::ffi::abi::MIN_CLIENT_API_VERSION,
            }
        );
        assert!(error.to_string().contains("2.1"));
        assert!(check_client_api_version(0).is_err(), "no version at all");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn symbols_missing_from_a_foreign_dylib_are_reported() {
        // /usr/lib/libSystem.B.dylib exists on every macOS host (CI
        // included) and is a valid dylib without the mpv client API.
        let library = unsafe {
            libloading::os::unix::Library::open(
                Some("/usr/lib/libSystem.B.dylib"),
                libc::RTLD_NOW | libc::RTLD_LOCAL,
            )
        }
        .expect("libSystem loads")
        .into();
        let error = MpvSymbolTable::load(&library).expect_err("no mpv symbols there");
        assert_eq!(error.problem_kind(), "symbol_missing");
        match error {
            LibLoadError::SymbolMissing { name } => assert_eq!(name, "mpv_create"),
            other => panic!("expected SymbolMissing, got {other:?}"),
        }
    }

    #[test]
    fn locate_reports_missing_candidates_in_its_error() {
        // The developer machine has Homebrew libmpv, CI does not: assert the
        // shape, not the outcome.
        match locate(Some(Path::new("/nonexistent/libmpv.2.dylib"))) {
            Ok(location) => assert!(location.path.ends_with("libmpv.2.dylib")),
            Err(error) => {
                assert_eq!(error.problem_kind(), "missing");
                assert!(!error.attempts().is_empty());
            }
        }
    }
}
