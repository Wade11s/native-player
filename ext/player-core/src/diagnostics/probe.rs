//! The Checkup probes: what this machine, this libmpv and this data directory
//! actually are (P3.6, issue #30).
//!
//! Every probe here is **read-only and isolated**: the libmpv ones open their
//! own throwaway handle through `LoadedLibmpv::create_silent_probe_handle`
//! (`vo=null`, `ao=null`, `load-scripts=no`) plus `mute=yes`, `config=no` and
//! `idle=yes`, so nothing can show a window, open an audio device or read the
//! user's `mpv.conf`; the self-check loads a clip into such a handle and
//! closes **only that handle** (`MpvHandle`'s `Drop`, on this thread). No probe
//! touches the app's playback sessions, the global engine or a user file.
//!
//! The probes answer *facts*, and the checks turn facts into a row: a missing
//! libmpv is a `FAILED` row with the loader's own reason, never a panic
//! (`library_probe` catches `LoadedLibmpv`'s error and reports it), and the
//! numeric formatting is pure so it is unit-tested without a library.
//!
//! Two facts the issue asks for come from outside this file and travel in as
//! arguments, because only the shell knows them:
//!
//! - the **displays** (`nsh/desktop`'s `displays()`): the TSX controller reads
//!   `scaleFactor` per display and passes them here, so the Checkup row and the
//!   window agree by construction;
//! - the **data directory** (`process.dataDir`): the controller passes it to
//!   every probe that touches disk, so a headless test can point the whole
//!   screen at a temporary directory and never at the user's data.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::ffi::{
    Candidate, LibLoadError, LoadedLibmpv, MpvEventSnapshot, MpvHandle, MpvNodeGuard,
    env_override_path, search_candidates,
};
use crate::render::pixels::software_format;

use super::checkup::{
    Check, CheckGroup, CheckResult, CheckStatus, CheckupPlan, LibProblem, decoded_verdict,
    libmpv_problem_text, self_check_summary,
};

/// The app's NSH version, as `nsh.json` pins it. Read from `Cargo.toml`'s NSH
/// dependency would be a second source of truth; the shell passes its own
/// `appInfo()` version alongside, and a mismatch shows in the row.
pub const NSH_VERSION: &str = "0.12.0";

/// How long the decode self-check may take: 10 s for a one-second clip is ten
/// times the work, and a hang becomes an honest `FAILED` row.
pub const SELF_CHECK_TIMEOUT: Duration = Duration::from_secs(10);

/// How often the self-check looks at the handle while the clip decodes.
pub const SELF_CHECK_POLL: Duration = Duration::from_millis(25);

/// The committed one-second self-check clip embedded in the binary so
/// Checkup works inside packaged `.app` bundles without leaking build paths.
const EMBEDDED_SELF_CHECK_CLIP: &[u8] =
    include_bytes!("../../tests/fixtures/diagnostics/self_check_clip.mp4");

/// Materialize [`EMBEDDED_SELF_CHECK_CLIP`] atomically into a temp cache file
/// when missing or out of date, returning its path.
fn materialize_default_self_check_clip() -> Result<PathBuf, std::io::Error> {
    let dir = std::env::temp_dir().join("nativeplayer-diagnostics");
    std::fs::create_dir_all(&dir)?;
    let target = dir.join("self_check_clip.mp4");
    if let Ok(existing) = std::fs::read(&target) {
        if existing == EMBEDDED_SELF_CHECK_CLIP {
            return Ok(target);
        }
    }
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = dir.join(format!(".self_check_clip.tmp-{}-{seq}", std::process::id()));
    if let Err(error) = std::fs::write(&tmp, EMBEDDED_SELF_CHECK_CLIP) {
        let _ = std::fs::remove_file(&tmp);
        return Err(error);
    }
    if let Err(error) = std::fs::rename(&tmp, &target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(error);
    }
    Ok(target)
}

/// The path to the one-second clip the self-check decodes (materialized from
/// the embedded asset so packaged `.app` bundles never rely on build paths).
pub fn default_self_check_clip() -> PathBuf {
    materialize_default_self_check_clip()
        .unwrap_or_else(|_| std::env::temp_dir().join("nativeplayer-diagnostics/self_check_clip.mp4"))
}

/// The options every probe handle is created with: silent, configless,
/// scriptless and idle, in the order libmpv wants them (before initialize).
pub const PROBE_OPTIONS: [(&str, &str); 6] = [
    ("vo", "null"),
    ("ao", "null"),
    ("mute", "yes"),
    ("config", "no"),
    ("load-scripts", "no"),
    ("idle", "yes"),
];

/// The checkup's rows, in run order: what the dialog shows before a run.
///
/// The titles are the report's row labels, so the list, the report and the
/// copied text cannot drift: [`super::checkup::report_text`] prints exactly
/// these strings.
pub fn plan() -> CheckupPlan {
    let group = |title: &str, titles: &[&str]| CheckGroup {
        title: title.to_owned(),
        checks: titles.iter().map(|title| Check::pending(*title)).collect(),
    };

    CheckupPlan {
        title: "NativePlayer Checkup".to_owned(),
        intro: "Checks this machine, this playback engine and this data directory. \
                Nothing leaves your Mac."
            .to_owned(),
        groups: vec![
            group("Environment", &["App and hardware", "Data directory"]),
            group(
                "Playback",
                &[
                    "libmpv library",
                    "libmpv runtime",
                    "Filters and effects",
                    "Decode self-check",
                    "VideoToolbox support",
                ],
            ),
            group(
                "Storage",
                &[
                    "Settings file",
                    "Logs folder",
                    "Screenshots folder",
                    "Free disk space",
                ],
            ),
        ],
    }
}

/// The report's title (`report_text`'s first line subject).
pub const REPORT_TITLE: &str = "NativePlayer Checkup";

// -- app and hardware ----------------------------------------------------

/// What this build and this Mac are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    /// `player-core`'s version (`env!("CARGO_PKG_VERSION")`).
    pub app_version: String,
    /// The NSH version this build was pinned to.
    pub nsh_version: String,
    /// `macOS 26.3`, or the reason it could not be read.
    pub os_version: String,
    /// Rust's architecture name (`aarch64`).
    pub arch: String,
    /// The CPU's brand string, `unknown` when the kernel will not say.
    pub cpu_brand: String,
}

/// This build and this Mac.
pub fn app_info() -> AppInfo {
    AppInfo {
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        nsh_version: NSH_VERSION.to_owned(),
        os_version: macos_version(),
        arch: std::env::consts::ARCH.to_owned(),
        cpu_brand: cpu_brand(),
    }
}

/// Operating system label (`macOS <ver>`, Linux distro `PRETTY_NAME`, or `Windows`).
pub fn macos_version() -> String {
    #[cfg(target_os = "macos")]
    {
        match sysctl_string("kern.osproductversion") {
            Some(version) => format!("macOS {version}"),
            None => "macOS (version unavailable)".to_owned(),
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(text) = std::fs::read_to_string("/etc/os-release") {
            for line in text.lines() {
                if let Some(rest) = line.strip_prefix("PRETTY_NAME=") {
                    let trimmed = rest.trim().trim_matches('"');
                    if !trimmed.is_empty() {
                        return trimmed.to_owned();
                    }
                }
            }
        }
        "Linux".to_owned()
    }
    #[cfg(target_os = "windows")]
    {
        "Windows".to_owned()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        std::env::consts::OS.to_owned()
    }
}

/// The CPU's brand string (`machdep.cpu.brand_string` on macOS, `/proc/cpuinfo`
/// on Linux, `PROCESSOR_IDENTIFIER` on Windows).
pub fn cpu_brand() -> String {
    #[cfg(target_os = "macos")]
    {
        sysctl_string("machdep.cpu.brand_string").unwrap_or_else(|| "unknown".to_owned())
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(text) = std::fs::read_to_string("/proc/cpuinfo") {
            for line in text.lines() {
                if let Some((_, value)) = line.split_once(':') {
                    if line.trim_start().starts_with("model name") {
                        let name = value.trim();
                        if !name.is_empty() {
                            return name.to_owned();
                        }
                    }
                }
            }
        }
        "unknown".to_owned()
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var("PROCESSOR_IDENTIFIER")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| "unknown".to_owned())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        "unknown".to_owned()
    }
}

/// One `sysctl` string by name (`ctype` left at its default), trimmed.
///
/// Two calls: the first asks for the size with a null buffer, the second fills
/// it. A name the kernel does not have answers `None`, so the row says
/// `unknown` rather than inventing a value. On non-macOS targets, returns `None`.
pub fn sysctl_string(name: &str) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let name = std::ffi::CString::new(name).ok()?;
        let mut size: libc::size_t = 0;
        // SAFETY: a null value with a valid size pointer is how `sysctlbyname`
        // asks for the length; it writes only to `size`.
        let code = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                std::ptr::null_mut(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if code != 0 || size == 0 {
            return None;
        }
        let mut buffer = vec![0u8; size];
        // SAFETY: `buffer` has exactly the size the kernel just asked for.
        let code = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                buffer.as_mut_ptr().cast::<libc::c_void>(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if code != 0 {
            return None;
        }
        buffer.truncate(size);
        // The buffer carries a trailing NUL.
        while buffer.last() == Some(&0) {
            buffer.pop();
        }
        Some(String::from_utf8_lossy(&buffer).trim().to_owned())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = name;
        None
    }
}

/// A display as the shell reports it (`nsh/desktop`'s `displays()`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayInfo {
    /// The display's name (`""` where the platform does not say).
    pub name: String,
    /// Device pixels per point.
    pub scale_factor: f64,
}

/// The displays, as the shell saw them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplaySummary {
    /// How many `displays()` returned (the app's own count, honest about `0`).
    pub count: usize,
    /// The scale factors, as `1x`, `2x` text (`2x` for a Retina panel).
    pub scales: Vec<String>,
}

impl DisplaySummary {
    /// From the shell's list.
    pub fn from_displays(displays: &[DisplayInfo]) -> Self {
        DisplaySummary {
            count: displays.len(),
            scales: displays
                .iter()
                .map(|display| format_scale(display.scale_factor))
                .collect(),
        }
    }

    /// From the JSON array the TSX controller passes (an array of objects with
    /// `name` and `scaleFactor`, the fields `displays()` returns).
    pub fn from_json(json: &str) -> Result<Self, String> {
        let value: serde_json::Value =
            serde_json::from_str(json).map_err(|error| format!("the displays are not JSON: {error}"))?;
        let Some(entries) = value.as_array() else {
            return Err("the displays must be an array".to_owned());
        };
        let mut displays = Vec::with_capacity(entries.len());
        for entry in entries {
            let scale = entry
                .get("scaleFactor")
                .or_else(|| entry.get("scale_factor"))
                .and_then(serde_json::Value::as_f64)
                .ok_or_else(|| format!("a display without a scale factor: {entry}"))?;
            let name = entry
                .get("name")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned();
            displays.push(DisplayInfo {
                name,
                scale_factor: scale,
            });
        }
        Ok(DisplaySummary::from_displays(&displays))
    }

    /// `2x`, `2x, 1x`.
    pub fn scales_text(&self) -> String {
        if self.scales.is_empty() {
            return "none".to_owned();
        }
        self.scales.join(", ")
    }
}

/// A scale factor as `2x` (`1.5` stays `1.5x`).
pub fn format_scale(scale: f64) -> String {
    if (scale - scale.round()).abs() < f64::EPSILON {
        format!("{}x", scale.round() as i64)
    } else {
        format!("{scale}x")
    }
}

/// The "App and hardware" row.
pub fn app_info_check(info: &AppInfo, displays: &DisplaySummary) -> CheckResult {
    let summary = format!(
        "{} on {} {} ({}), NSH {}, {} display{} at {}",
        info.app_version,
        info.os_version,
        info.cpu_brand,
        info.arch,
        info.nsh_version,
        displays.count,
        if displays.count == 1 { "" } else { "s" },
        displays.scales_text()
    );
    let hint = if displays.count == 0 {
        "0 displays reported by NSH: the window may be on a display the desktop service did not list.".to_owned()
    } else {
        String::new()
    };
    if info.cpu_brand == "unknown" {
        return CheckResult::new(CheckStatus::Warning, summary, hint);
    }
    CheckResult::new(CheckStatus::Passed, summary, hint)
}

// -- the libmpv library --------------------------------------------------

/// One place the loader looked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidateReport {
    /// The path (or bare dylib name) it tried.
    pub path: String,
    /// Why that entry is in the list (`Homebrew (Apple Silicon)`, …).
    pub source: String,
    /// Whether it is an explicit `NATIVEPLAYER_LIBMPV` override.
    pub explicit: bool,
    /// Whether the path exists (a bare name cannot be checked here).
    pub exists: bool,
}

/// The result of the library search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryProbe {
    /// Every candidate, in search order.
    pub candidates: Vec<CandidateReport>,
    /// The path and rule that won (`None` when nothing loaded).
    pub loaded: Option<LibmpvLoaded>,
    /// Why the load failed, when it did.
    pub error: Option<String>,
    /// The problem, classified for the row's message.
    pub problem: Option<LibProblemName>,
    /// Whether `NATIVEPLAYER_LIBMPV` was set (an override never falls back).
    pub override_set: bool,
}

/// The winner of the search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibmpvLoaded {
    /// The path (or bare name) the dylib came from.
    pub path: String,
    /// The rule that selected it, in the loader's own words.
    pub source: String,
    /// The client API version as `2.2`.
    pub client_api: String,
}

/// A problem, as its wire name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LibProblemName {
    /// Not on disk anywhere the loader looks.
    Missing,
    /// On disk, and `dlopen` refused it.
    WontLoad,
    /// Loaded, and its client API is too old.
    TooOld,
}

impl LibProblemName {
    /// The pure problem it names.
    pub fn problem(self) -> LibProblem {
        match self {
            LibProblemName::Missing => LibProblem::Missing,
            LibProblemName::WontLoad => LibProblem::WontLoad,
            LibProblemName::TooOld => LibProblem::TooOld,
        }
    }

    /// The wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            LibProblemName::Missing => "missing",
            LibProblemName::WontLoad => "wont_load",
            LibProblemName::TooOld => "too_old",
        }
    }
}

/// Classify a loader failure the way upstream's `LibProblem` does.
pub fn classify_load_error(error: &LibLoadError) -> LibProblemName {
    match error {
        LibLoadError::LibraryNotFound { .. } => LibProblemName::Missing,
        LibLoadError::VersionTooOld { .. } => LibProblemName::TooOld,
        // A library that loaded without the symbols this build needs is one
        // that "won't load" as far as the user is concerned, and upstream's
        // table has no closer line.
        LibLoadError::LibraryLoadFailed { .. } | LibLoadError::SymbolMissing { .. } => {
            LibProblemName::WontLoad
        }
    }
}

/// Walk the search order: what is on disk, what loaded, and why not when
/// nothing did.
///
/// The candidates are the loader's own ([`search_candidates`]), so the row
/// lists exactly the places SPEC §7.1 names, with the loader's own `source`
/// strings. Loading is attempted with the same loader the app uses, so a
/// broken override reports the honest failure instead of a fallback the app
/// would never take.
pub fn library_probe(override_path: Option<&Path>) -> LibraryProbe {
    let candidates: Vec<CandidateReport> = search_candidates(override_path)
        .into_iter()
        .map(|candidate| candidate_report(&candidate))
        .collect();

    let override_set = override_path.is_some() || env_override_path().is_some();

    match LoadedLibmpv::load_with_override(override_path) {
        Ok(library) => LibraryProbe {
            candidates,
            loaded: Some(LibmpvLoaded {
                path: library.path().to_owned(),
                source: library.source().to_owned(),
                client_api: library.client_api_string(),
            }),
            error: None,
            problem: None,
            override_set,
        },
        Err(error) => LibraryProbe {
            candidates,
            loaded: None,
            problem: Some(classify_load_error(&error)),
            error: Some(error.to_string()),
            override_set,
        },
    }
}

/// One candidate's report: whether it is on disk, and whether the loader could
/// check it at all.
fn candidate_report(candidate: &Candidate) -> CandidateReport {
    CandidateReport {
        path: candidate.path.clone(),
        source: candidate.source.to_owned(),
        explicit: candidate.explicit,
        // A bare name is the loader's own search path: it has no path to
        // check, so `false` here means "not checkable", which the row says.
        exists: !candidate.is_name_lookup() && Path::new(&candidate.path).exists(),
    }
}

/// The "libmpv library" row: where it came from, or the exact reason there is
/// none.
pub fn library_check(probe: &LibraryProbe) -> CheckResult {
    if let Some(loaded) = &probe.loaded {
        let summary = format!(
            "{} (client API {}, resolved via {})",
            loaded.path, loaded.client_api, loaded.source
        );
        let hint = if probe.override_set {
            format!(
                "NATIVEPLAYER_LIBMPV is set, so this path was used and no other was tried."
            )
        } else {
            String::new()
        };
        return CheckResult::new(CheckStatus::Passed, summary, hint);
    }

    let problem = probe.problem.map(LibProblemName::problem);
    let text = libmpv_problem_text(problem, false)
        .unwrap_or_else(|| "libmpv is not available".to_owned());
    let searched: Vec<String> = probe
        .candidates
        .iter()
        .map(|candidate| format!("{} — {}", candidate.source, candidate.path))
        .collect();
    let mut hint = format!("Searched:\n{}", searched.join("\n"));
    if let Some(error) = &probe.error {
        hint.push_str(&format!("\nLoader: {error}"));
    }
    CheckResult::new(CheckStatus::Failed, text, hint)
}

// -- the libmpv runtime --------------------------------------------------

/// What one isolated handle says about its build.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeProbe {
    /// `mpv v0.42.0`.
    pub mpv_version: String,
    /// The FFmpeg version string libmpv reports.
    pub ffmpeg_version: String,
    /// The client API version (`2.2`).
    pub client_api: String,
    /// The dylib the handle runs on.
    pub library_path: String,
    /// Whether the build has zimg (which decides the software format).
    pub has_zimg: bool,
    /// `bgra` with zimg, `bgr0` without: the renderer's own rule.
    pub software_format: String,
    /// The video and audio filter names the build lists.
    pub filters: Vec<String>,
    /// Its lavfi demuxers.
    pub demuxers: Vec<String>,
    /// Its GPU contexts.
    pub gpu_contexts: Vec<String>,
    /// The deinterlace modes its filter set cannot serve.
    pub unavailable_deinterlace: Vec<String>,
}

/// Everything one silent handle can answer, in one pass.
pub fn runtime_probe(library: &LoadedLibmpv) -> Result<RuntimeProbe, String> {
    let handle = library
        .create_initialized_handle(PROBE_OPTIONS)
        .map_err(|error| format!("the probe handle did not initialize: {error}"))?;

    let result = read_runtime(&handle, library);
    // Only this handle, only on this thread: `terminate_destroy` consumes it.
    handle.terminate_destroy();
    result
}

/// Read the properties of an already-initialized silent handle.
fn read_runtime(handle: &MpvHandle, library: &LoadedLibmpv) -> Result<RuntimeProbe, String> {
    let property = |name: &str| handle.get_property_string(name).unwrap_or_default();

    let mut filters = node_choices(handle, "option-info/vf");
    filters.extend(node_choices(handle, "option-info/af"));
    filters.sort();
    filters.dedup();

    // The same probe the renderer uses (`render/registry.rs`): the option is
    // there only on a build with zimg.
    let has_zimg = handle.get_property_node("option-info/zimg-scaler").is_ok();
    let software_format = software_format(has_zimg).to_owned();

    let mut demuxers: Vec<String> = property("demuxer-lavf-list")
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect();
    demuxers.sort();
    demuxers.dedup();

    let listed = filters.clone();
    let filters_available = move |names: &[&str]| -> bool {
        listed.is_empty() || names.iter().all(|name| listed.iter().any(|filter| filter == name))
    };
    let unavailable_deinterlace: Vec<String> = crate::view_playback::deinterlace::unavailable_modes(
        Some(&filters_available),
    )
    .into_iter()
    .map(|mode| mode.as_str().to_owned())
    .collect();

    Ok(RuntimeProbe {
        mpv_version: property("mpv-version"),
        ffmpeg_version: property("ffmpeg-version"),
        client_api: library.client_api_string(),
        library_path: library.path().to_owned(),
        has_zimg,
        software_format,
        filters,
        demuxers,
        gpu_contexts: node_choices(handle, "option-info/gpu-context"),
        unavailable_deinterlace,
    })
}

/// The `choices` strings of an `option-info/<option>` node.
///
/// This is the property-based equivalent of the `help` listings upstream parses
/// out of libmpv's log: `option-info/vf`'s choices are the video filter names
/// (lavfi's among them), `option-info/af`'s the audio ones, and
/// `option-info/gpu-context`'s the window systems. Reading them needs no log
/// callback, no `vo`, no file and no window.
pub fn node_choices(handle: &MpvHandle, option: &str) -> Vec<String> {
    let Ok(node) = handle.get_property_node(option) else {
        return Vec::new();
    };
    choices_of(&node)
}

/// The `choices` array of an `option-info` node.
fn choices_of(node: &MpvNodeGuard) -> Vec<String> {
    let Some(choices) = node.view().get("choices") else {
        return Vec::new();
    };
    let Some(list) = choices.as_list() else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|(_, value)| value.as_str())
        .collect()
}

/// The "libmpv runtime" row: the versions the issue asks for, in upstream's
/// own shape (`"<mpv>, FFmpeg <ffmpeg>, API <api>, <path>"`).
pub fn runtime_check(probe: &RuntimeProbe) -> CheckResult {
    let summary = format!(
        "{}, FFmpeg {}, API {}, {}",
        probe.mpv_version, probe.ffmpeg_version, probe.client_api, probe.library_path
    );
    let hint = if probe.mpv_version.is_empty() {
        "libmpv did not report its version.".to_owned()
    } else {
        String::new()
    };
    if probe.mpv_version.is_empty() || probe.ffmpeg_version.is_empty() {
        return CheckResult::new(CheckStatus::Warning, summary, hint);
    }
    CheckResult::new(CheckStatus::Passed, summary, hint)
}

/// The "Filters and effects" row: zimg, the software format it selects, and the
/// filters this build is missing.
pub fn filters_check(probe: &RuntimeProbe) -> CheckResult {
    let summary = format!(
        "{} filters, {} demuxers, {} zimg, software frames are {}",
        probe.filters.len(),
        probe.demuxers.len(),
        if probe.has_zimg { "with" } else { "without" },
        probe.software_format
    );

    let mut lines: Vec<String> = Vec::new();
    let eq = ["firequalizer", "volume"];
    let missing_eq = eq
        .iter()
        .filter(|name| !probe.filters.iter().any(|filter| filter == *name))
        .count();
    if missing_eq > 0 {
        lines.push(
            "The equalizer needs firequalizer and volume, which this libmpv build does not list."
                .to_owned(),
        );
    }
    if !probe.filters.iter().any(|filter| filter == "sofalizer") {
        lines.push(
            "sofalizer is missing, so headphone virtualisation falls back to no spatialisation."
                .to_owned(),
        );
    }
    if !probe.unavailable_deinterlace.is_empty() {
        lines.push(format!(
            "Deinterlace modes this build cannot serve: {}.",
            probe.unavailable_deinterlace.join(", ")
        ));
    }
    if !probe.has_zimg {
        lines.push(
            "This build has no zimg: software frames are bgr0 with the alpha byte forced to 1.0."
                .to_owned(),
        );
    }

    let hint = lines.join("\n");
    if lines.is_empty() {
        CheckResult::new(CheckStatus::Passed, summary, hint)
    } else {
        CheckResult::new(CheckStatus::Warning, summary, hint)
    }
}

// -- VideoToolbox --------------------------------------------------------

/// `kCMVideoCodecType_H264` (`'avc1'`).
pub const FOURCC_H264: u32 = fourcc(*b"avc1");

/// `kCMVideoCodecType_HEVC` (`'hvc1'`).
pub const FOURCC_HEVC: u32 = fourcc(*b"hvc1");

/// A FourCC code as the big-endian `u32` VideoToolbox takes.
pub const fn fourcc(bytes: [u8; 4]) -> u32 {
    u32::from_be_bytes(bytes)
}

#[cfg(target_os = "macos")]
#[link(name = "VideoToolbox", kind = "framework")]
unsafe extern "C" {
    /// `VTIsHardwareDecodeSupported(CMVideoCodecType)`: whether this Mac can
    /// hardware-decode that codec at all (no session, no window).
    fn VTIsHardwareDecodeSupported(codec_type: u32) -> bool;
}

/// Whether VideoToolbox can hardware-decode a codec on this Mac (`false` on
/// non-macOS platforms).
pub fn videotoolbox_supports(codec_type: u32) -> bool {
    #[cfg(target_os = "macos")]
    {
        // SAFETY: `VTIsHardwareDecodeSupported` takes a FourCC and returns a
        // bool; it needs no session, no window and no memory the caller owns.
        unsafe { VTIsHardwareDecodeSupported(codec_type) }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = codec_type;
        false
    }
}

/// What VideoToolbox supports here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoToolboxSupport {
    /// H.264 (`'avc1'`).
    pub h264: bool,
    /// HEVC (`'hvc1'`).
    pub hevc: bool,
}

/// Ask VideoToolbox what it can decode on this Mac.
pub fn videotoolbox_support() -> VideoToolboxSupport {
    VideoToolboxSupport {
        h264: videotoolbox_supports(FOURCC_H264),
        hevc: videotoolbox_supports(FOURCC_HEVC),
    }
}

/// The "VideoToolbox support" row, with the backend the decoder actually
/// engaged when the caller saw one.
pub fn videotoolbox_check(support: &VideoToolboxSupport, engaged_backend: Option<&str>) -> CheckResult {
    let summary = format!(
        "H.264 {}, HEVC {}{}",
        yes_no(support.h264),
        yes_no(support.hevc),
        engaged_backend
            .map(|backend| format!(", last file decoded with {backend}"))
            .unwrap_or_default()
    );

    let mut hint = String::new();
    match engaged_backend {
        // The app's software renderer can only take copy-back frames; saying so
        // where the user sees the support is what makes the two rows agree.
        Some("software") if support.h264 => {
            hint.push_str(
                "VideoToolbox is supported but the last file decoded in software: the file's \
                 codec, or the decode mode setting, kept it on the CPU.",
            );
        }
        _ => {}
    }

    if !support.h264 && !support.hevc {
        return CheckResult::new(CheckStatus::Failed, summary, hint);
    }
    if !support.h264 || !support.hevc {
        return CheckResult::new(CheckStatus::Warning, summary, hint);
    }
    CheckResult::new(CheckStatus::Passed, summary, hint)
}

/// `true`/`false`, spelled for a summary line.
fn yes_no(value: bool) -> &'static str {
    if value { "true" } else { "false" }
}

// -- storage -------------------------------------------------------------

/// What one directory's probes found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryProbe {
    /// The directory that was probed.
    pub path: String,
    /// Whether the directory is there (the log and screenshot directories are
    /// created on first use, so a fresh install has none yet).
    pub exists: bool,
    /// `Ok(())` when a probe file could be written and removed; the exact OS
    /// reason when it could not.
    pub writable: Result<(), String>,
}

/// Storage facts: the data directory, the screenshots directory, the settings
/// file and the free space.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageProbe {
    /// The data directory the shell resolved (`process.dataDir`).
    pub data_dir: DirectoryProbe,
    /// The screenshots directory (`screenshots/dir`, or the default).
    pub screenshots_dir: DirectoryProbe,
    /// The settings file's path.
    pub settings_file: String,
    /// Whether the settings file exists.
    pub settings_exists: bool,
    /// The logs directory (`${dataDir}/logs`).
    pub logs_dir: DirectoryProbe,
    /// The bytes free on the data volume (the `df` figure).
    pub free_bytes: Option<u64>,
    /// Why the free-space figure is missing, when it is.
    pub free_bytes_error: Option<String>,
}

/// Probe a data directory and a screenshots directory.
pub fn storage_probe(data_dir: &Path, screenshots_dir: &Path) -> StorageProbe {
    let settings_file = data_dir.join(crate::settings::store::SETTINGS_FILE);
    let logs_dir = super::logging::logs_dir(data_dir);
    let (free_bytes, free_bytes_error) = match free_disk_bytes(data_dir) {
        Ok(bytes) => (Some(bytes), None),
        Err(error) => (None, Some(error)),
    };

    StorageProbe {
        logs_dir: DirectoryProbe {
            path: logs_dir.display().to_string(),
            exists: logs_dir.is_dir(),
            writable: write_permission(&logs_dir),
        },
        data_dir: DirectoryProbe {
            path: data_dir.display().to_string(),
            exists: data_dir.is_dir(),
            writable: write_permission(data_dir),
        },
        screenshots_dir: DirectoryProbe {
            path: screenshots_dir.display().to_string(),
            exists: screenshots_dir.is_dir(),
            writable: write_permission(screenshots_dir),
        },
        settings_file: settings_file.display().to_string(),
        settings_exists: settings_file.is_file(),
        free_bytes,
        free_bytes_error,
    }
}

/// Whether `dir` accepts a write, by writing and removing a probe file of this
/// module's own name.
///
/// The file's name is fixed except for the pid and a nanosecond stamp, and it
/// is written only inside the directory the app was given; it is removed
/// immediately, in this function, whether the write worked or not. Nothing the
/// user owns is ever touched.
pub fn write_permission(dir: &Path) -> Result<(), String> {
    if !dir.is_dir() {
        return Err("the directory does not exist".to_owned());
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    let probe = dir.join(format!("np-checkup-probe-{}-{nanos}.tmp", std::process::id()));
    let result = std::fs::write(&probe, b"probe").map_err(|error| error.to_string());
    // Removing the probe's own file: never any other path.
    let _ = std::fs::remove_file(&probe);
    result
}

/// The bytes free on the volume holding `path`.
pub fn free_disk_bytes(path: &Path) -> Result<u64, String> {
    #[cfg(unix)]
    {
        let c_path = std::ffi::CString::new(path.as_os_str().as_encoded_bytes())
            .map_err(|_| "the path contains a NUL byte".to_owned())?;
        // SAFETY: `statvfs` fills the struct it is given; the path is a valid
        // NUL-terminated C string.
        let mut stats: libc::statvfs = unsafe { std::mem::zeroed() };
        let code = unsafe { libc::statvfs(c_path.as_ptr(), &mut stats) };
        if code != 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let fragment = if stats.f_frsize > 0 {
            stats.f_frsize
        } else {
            stats.f_bsize
        } as u64;
        Ok(stats.f_bavail as u64 * fragment)
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetDiskFreeSpaceExW(
                directory_name: *const u16,
                free_bytes_available: *mut u64,
                total_number_of_bytes: *mut u64,
                total_number_of_free_bytes: *mut u64,
            ) -> i32;
        }
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut avail: u64 = 0;
        let mut total: u64 = 0;
        let mut free: u64 = 0;
        // SAFETY: `wide` is NUL-terminated UTF-16 and the three out pointers
        // are valid stack locals.
        let ok = unsafe {
            GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut free)
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(avail)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        Err("free disk space probe is unavailable on this platform".to_owned())
    }
}

/// A byte count as `12.3 GB`, `512 MB`, `4 KB`.
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let value = bytes as f64;
    let (scaled, unit) = if value >= KB * KB * KB {
        (value / (KB * KB * KB), "GB")
    } else if value >= KB * KB {
        (value / (KB * KB), "MB")
    } else if value >= KB {
        (value / KB, "KB")
    } else {
        (value, "B")
    };
    if unit == "B" {
        format!("{} {unit}", scaled as u64)
    } else {
        format!("{scaled:.1} {unit}")
    }
}

/// The storage rows: settings, logs, screenshots and free space.
pub fn storage_checks(probe: &StorageProbe) -> Vec<(&'static str, CheckResult)> {
    vec![
        ("Settings file", settings_file_check(probe)),
        ("Logs folder", directory_check("Logs", &probe.logs_dir, &probe.data_dir)),
        (
            "Screenshots folder",
            directory_check("Screenshots", &probe.screenshots_dir, &probe.data_dir),
        ),
        ("Free disk space", free_space_check(probe)),
    ]
}

/// The "Settings file" row: its path, and whether it is there yet.
pub fn settings_file_check(probe: &StorageProbe) -> CheckResult {
    let summary = if probe.settings_exists {
        format!("{} (created)", probe.settings_file)
    } else {
        format!("{} (not created yet: defaults are in use)", probe.settings_file)
    };
    match &probe.data_dir.writable {
        Ok(()) => CheckResult::passed(summary),
        Err(error) => CheckResult::new(
            CheckStatus::Failed,
            summary,
            format!("The data directory is not writable: {error}"),
        ),
    }
}

/// A directory row: its path, writable, or the exact OS reason it is not.
///
/// A directory that does not exist yet is not a fault — the log and screenshot
/// directories are created on first use — but its parent must be writable, or
/// the app cannot create it either.
fn directory_check(label: &str, probe: &DirectoryProbe, parent: &DirectoryProbe) -> CheckResult {
    if !probe.exists {
        return match &parent.writable {
            Ok(()) => CheckResult::new(
                CheckStatus::Passed,
                format!("{} (not created yet)", probe.path),
                format!("{label} is created the first time it is needed."),
            ),
            Err(error) => CheckResult::new(
                CheckStatus::Failed,
                format!("{} (not created yet)", probe.path),
                format!("{label} cannot be created: the data directory is not writable: {error}"),
            ),
        };
    }
    match &probe.writable {
        Ok(()) => CheckResult::passed(probe.path.clone()),
        Err(error) => CheckResult::new(
            CheckStatus::Failed,
            probe.path.clone(),
            format!("{label} cannot be written: {error}"),
        ),
    }
}

/// The "Free disk space" row.
pub fn free_space_check(probe: &StorageProbe) -> CheckResult {
    match (probe.free_bytes, &probe.free_bytes_error) {
        (Some(bytes), _) => {
            let summary = format!("{} free", format_bytes(bytes));
            // Under a gigabyte a 4K clip's snapshots and logs can fill the
            // volume mid-session: worth looking at, not broken.
            if bytes < 1024 * 1024 * 1024 {
                CheckResult::new(
                    CheckStatus::Warning,
                    summary,
                    "Less than a gigabyte free: check downloads, snapshots and logs.".to_owned(),
                )
            } else {
                CheckResult::passed(summary)
            }
        }
        (None, Some(error)) => CheckResult::new(
            CheckStatus::Failed,
            format!("unknown ({error})"),
            "statvfs did not answer for the data directory's volume.".to_owned(),
        ),
        (None, None) => CheckResult::failed("unknown"),
    }
}

// -- the decode self-check ----------------------------------------------

/// One self-check run's facts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelfCheckRun {
    /// The row to show.
    pub result: CheckResult,
    /// `estimated-frame-number` when the run stopped.
    pub frames: i64,
    /// `time-pos` reached, in seconds.
    pub position_seconds: f64,
    /// `duration` of the clip, in seconds.
    pub duration_seconds: f64,
    /// Whether libmpv reported `audio-params` (the sound decoded).
    pub has_audio: bool,
    /// How long the run took.
    pub elapsed_ms: u128,
    /// `hwdec-current` when the run stopped (`no` for software decode).
    pub decoder: Option<String>,
    /// The clip that was decoded (or would have been).
    pub clip: String,
    /// Why nothing decoded, when nothing did.
    pub error: Option<String>,
}

impl SelfCheckRun {
    /// A run that failed before a handle ever opened.
    fn failed(clip: &Path, error: impl Into<String>, elapsed: Duration) -> Self {
        let error = error.into();
        SelfCheckRun {
            result: CheckResult::failed(format!(
                "libmpv could not be loaded: {error} ({} ms)",
                elapsed.as_millis()
            )),
            frames: 0,
            position_seconds: 0.0,
            duration_seconds: 0.0,
            has_audio: false,
            elapsed_ms: elapsed.as_millis(),
            decoder: None,
            clip: clip.display().to_string(),
            error: Some(error),
        }
    }
}

/// Decode the self-check clip on an isolated handle and report what happened.
///
/// The library is loaded through the app's own loader, so the same search
/// order (and the same `NATIVEPLAYER_LIBMPV` override) decides what is tested;
/// a load failure becomes a `FAILED` run naming the loader's reason, never a
/// panic. The handle is silent (`vo=null`, `ao=null`, `mute=yes`), reads no
/// config and runs no script, and this function closes only it.
pub fn run_self_check(clip: Option<&Path>, timeout: Duration) -> SelfCheckRun {
    let started = Instant::now();
    let clip = clip.map(Path::to_path_buf).unwrap_or_else(default_self_check_clip);

    let library = match LoadedLibmpv::load() {
        Ok(library) => library,
        Err(error) => return SelfCheckRun::failed(&clip, error.to_string(), started.elapsed()),
    };

    run_self_check_with_library(&library, &clip, timeout)
}

/// The decode itself, against an already loaded library.
pub fn run_self_check_with_library(
    library: &LoadedLibmpv,
    clip: &Path,
    timeout: Duration,
) -> SelfCheckRun {
    let started = Instant::now();
    let mut run = SelfCheckRun {
        result: CheckResult::failed("not run"),
        frames: 0,
        position_seconds: 0.0,
        duration_seconds: 0.0,
        has_audio: false,
        elapsed_ms: 0,
        decoder: None,
        clip: clip.display().to_string(),
        error: None,
    };

    if !clip.is_file() {
        run.error = Some(format!("{} is not a file", clip.display()));
        run.result = CheckResult::failed(format!("the self-check clip is missing: {}", clip.display()));
        run.elapsed_ms = started.elapsed().as_millis();
        return run;
    }

    let handle = match library.create_initialized_handle(PROBE_OPTIONS) {
        Ok(handle) => handle,
        Err(error) => {
            run.error = Some(error.to_string());
            run.result = CheckResult::failed(format!("the probe handle did not initialize: {error}"));
            run.elapsed_ms = started.elapsed().as_millis();
            return run;
        }
    };

    let clip_text = clip.display().to_string();
    if let Err(error) = handle.command(&["loadfile", &clip_text, "replace"]) {
        run.error = Some(error.to_string());
        run.result = CheckResult::failed(format!("libmpv did not open the clip: {error}"));
        run.elapsed_ms = started.elapsed().as_millis();
        handle.terminate_destroy();
        return run;
    }

    let deadline = Instant::now() + timeout;
    let mut last_error: Option<String> = None;
    let mut ended = false;

    while Instant::now() < deadline {
        std::thread::sleep(SELF_CHECK_POLL);

        run.frames = handle.get_property_i64("estimated-frame-number").unwrap_or(run.frames);
        if let Ok(position) = handle.get_property_f64("time-pos") {
            run.position_seconds = position;
        }
        if let Ok(duration) = handle.get_property_f64("duration") {
            run.duration_seconds = duration;
        }
        if !run.has_audio {
            run.has_audio = handle
                .get_property_node("audio-params")
                .map(|node| node.view().as_list().is_some())
                .unwrap_or(false);
        }
        if handle.get_property_flag("eof-reached").unwrap_or(false) {
            ended = true;
        }

        // Upstream's stop rule (`_mpv_plays`): a picture and a sound decoded.
        if run.frames != 0 && run.has_audio {
            break;
        }
        if ended {
            last_error = drain_events(&handle);
            break;
        }
    }
    if run.error.is_none() {
        run.error = last_error;
    }

    run.decoder = handle
        .get_property_string("hwdec-current")
        .ok()
        .filter(|decoder| !decoder.trim().is_empty());
    run.elapsed_ms = started.elapsed().as_millis();
    handle.terminate_destroy();
    if let Some(decoder) = &run.decoder {
        *last_decoder().lock().unwrap_or_else(|poison| poison.into_inner()) = Some(decoder.clone());
    }

    let verdict = decoded_verdict(run.frames, run.has_audio);
    let summary = self_check_summary(
        &verdict,
        run.position_seconds,
        run.duration_seconds,
        run.frames,
        run.elapsed_ms,
    );
    run.result = match verdict.status {
        CheckStatus::Passed => CheckResult::passed(summary),
        _ => {
            let hint = match &run.error {
                Some(error) => error.clone(),
                None => format!(
                    "{} did not decode in {} ms: check the clip and the decoder.",
                    run.clip,
                    run.elapsed_ms
                ),
            };
            CheckResult::new(CheckStatus::Failed, summary, hint)
        }
    };
    run
}

/// Drain the pending events and return the last error-level log message, if
/// libmpv left one (a decode error ends a run with `eof-reached` too).
fn drain_events(handle: &MpvHandle) -> Option<String> {
    let mut last: Option<String> = None;
    loop {
        let event: MpvEventSnapshot = handle.wait_event(0.0);
        if event.name().is_empty() || event.name() == "none" {
            break;
        }
        if let Some(log) = event.log_message() {
            if log.level.is_empty() || log.level == "error" || log.level == "fatal" {
                last = Some(format!("{}: {}", log.prefix, log.text.trim()));
            }
        }
    }
    last
}

/// The decoder the last self-check engaged (`hwdec-current`), kept for the
/// VideoToolbox row so it can say what actually decoded.
static LAST_DECODER: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// The decoder the last self-check engaged, if one ran in this process.
pub fn last_decoder() -> &'static std::sync::Mutex<Option<String>> {
    &LAST_DECODER
}

/// The decoder the last self-check engaged, as text.
pub fn last_decoder_text() -> Option<String> {
    last_decoder()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone()
}

/// The "Decode self-check" row from a run (itself, so the caller cannot lose
/// the numbers).
pub fn self_check_check(run: &SelfCheckRun) -> CheckResult {
    run.result.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fourcc_codes_are_the_documented_constants() {
        assert_eq!(FOURCC_H264, 0x6176_6331, "'avc1'");
        assert_eq!(FOURCC_HEVC, 0x6876_6331, "'hvc1'");
        assert_eq!(fourcc(*b"avc1"), u32::from_be_bytes(*b"avc1"));
    }

    #[test]
    fn the_byte_formatting_is_compact_and_readable() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2.0 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(format_bytes(500 * 1024 * 1024 * 1024), "500.0 GB");
    }

    #[test]
    fn a_scale_factor_reads_as_x() {
        assert_eq!(format_scale(1.0), "1x");
        assert_eq!(format_scale(2.0), "2x");
        assert_eq!(format_scale(1.5), "1.5x");
    }

    #[test]
    fn the_displays_come_from_the_shells_own_list() {
        let summary = DisplaySummary::from_json(
            r#"[{"name":"Built-in","scaleFactor":2.0},{"name":"Studio","scaleFactor":1.0}]"#,
        )
        .expect("the shell's list");
        assert_eq!(summary.count, 2);
        assert_eq!(summary.scales_text(), "2x, 1x");

        let empty = DisplaySummary::from_json("[]").expect("no displays");
        assert_eq!(empty.count, 0);
        assert_eq!(empty.scales_text(), "none");
        assert!(DisplaySummary::from_json("{}").is_err());
        assert!(DisplaySummary::from_json(r#"[{"name":"x"}]"#).is_err());
    }

    #[test]
    fn the_app_row_says_when_there_are_no_displays() {
        let info = AppInfo {
            app_version: "0.1.0".to_owned(),
            nsh_version: NSH_VERSION.to_owned(),
            os_version: "macOS 26.3".to_owned(),
            arch: "aarch64".to_owned(),
            cpu_brand: "Apple M2".to_owned(),
        };
        let displays = DisplaySummary {
            count: 0,
            scales: Vec::new(),
        };
        let result = app_info_check(&info, &displays);
        assert_eq!(result.status, CheckStatus::Passed);
        assert!(result.summary.contains("0 displays"), "{}", result.summary);
        assert!(!result.hint.is_empty(), "0 displays is called out");

        let unknown = AppInfo {
            cpu_brand: "unknown".to_owned(),
            ..info
        };
        assert_eq!(
            app_info_check(&unknown, &DisplaySummary::from_displays(&[])).status,
            CheckStatus::Warning
        );
    }

    #[test]
    fn this_mac_reports_a_real_os_and_cpu() {
        let info = app_info();
        assert_eq!(info.arch, std::env::consts::ARCH);
        #[cfg(target_os = "macos")]
        {
            assert!(info.os_version.starts_with("macOS "), "{}", info.os_version);
            assert!(info.os_version.len() > "macOS ".len(), "{}", info.os_version);
        }
        #[cfg(not(target_os = "macos"))]
        {
            assert!(!info.os_version.is_empty(), "{}", info.os_version);
        }
        assert!(!info.cpu_brand.is_empty());
        assert_eq!(sysctl_string("does.not.exist"), None);
    }

    #[test]
    fn a_missing_override_is_a_failed_row_with_the_reason() {
        let probe = library_probe(Some(Path::new("/nonexistent/np-i30-no-libmpv.dylib")));
        assert!(probe.loaded.is_none());
        assert!(probe.override_set);
        assert_eq!(probe.problem, Some(LibProblemName::Missing));
        assert!(probe.candidates[0].explicit, "the override is searched first");
        assert!(!probe.candidates[0].exists);
        // The rest of the list is what the loader would try without an
        // override; with one it never gets there, which is why nothing loaded.
        assert!(probe.candidates.len() > 1);
        let result = library_check(&probe);
        assert_eq!(result.status, CheckStatus::Failed);
        assert_eq!(result.summary, "libmpv not found");
        assert!(result.hint.contains("Searched:"), "{}", result.hint);
    }

    #[test]
    fn a_write_probe_reports_denial_and_restores_nothing_it_did_not_create() {
        let dir = tempfile::tempdir().expect("a temp dir");
        assert_eq!(write_permission(dir.path()), Ok(()));
        let missing = dir.path().join("nope");
        assert!(write_permission(&missing).is_err());

        // No probe file is left behind.
        let left: Vec<String> = std::fs::read_dir(dir.path())
            .expect("the dir")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(left.is_empty(), "the probe removed its own file: {left:?}");
    }

    #[test]
    fn free_space_is_positive_and_the_storage_rows_are_built() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let free = free_disk_bytes(dir.path()).expect("statvfs answers for /tmp");
        assert!(free > 0, "the free space is a real number");

        let probe = storage_probe(dir.path(), dir.path());
        let sampled = probe.free_bytes.expect("the storage probe sampled the free space");
        assert!(sampled > 0);
        let difference = sampled.abs_diff(free);
        assert!(
            difference < 2 * 1024 * 1024 * 1024,
            "both samples are the same volume's free space ({sampled} vs {free})"
        );
        assert!(!probe.settings_exists);
        assert!(probe.settings_file.ends_with("settings.json"));
        let rows = storage_checks(&probe);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].0, "Settings file");
        assert_eq!(rows[0].1.status, CheckStatus::Passed);
        assert_eq!(rows[3].0, "Free disk space");
        assert_eq!(rows[3].1.status, CheckStatus::Passed);
        assert!(rows[3].1.summary.ends_with(" free"), "{}", rows[3].1.summary);

        // A missing logs directory is "not created yet", not a failure.
        assert!(!probe.logs_dir.exists);
        assert_eq!(rows[1].0, "Logs folder");
        assert_eq!(rows[1].1.status, CheckStatus::Passed);
        assert!(rows[1].1.summary.ends_with("(not created yet)"), "{}", rows[1].1.summary);
    }

    #[test]
    fn the_plan_names_every_row_once() {
        let plan = plan();
        let titles = plan.check_titles();
        assert_eq!(titles.len(), 11);
        let mut unique = titles.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), titles.len(), "titles are the report's labels");
        assert_eq!(
            titles,
            vec![
                "App and hardware",
                "Data directory",
                "libmpv library",
                "libmpv runtime",
                "Filters and effects",
                "Decode self-check",
                "VideoToolbox support",
                "Settings file",
                "Logs folder",
                "Screenshots folder",
                "Free disk space",
            ]
        );
        assert!(plan.rows().iter().all(|(_, result)| result.is_none()));
        assert_eq!(plan.summary_line(), "All good");
    }

    #[test]
    fn a_runtime_probe_builds_the_rows_the_issue_asks_for() {
        let probe = RuntimeProbe {
            mpv_version: "mpv v0.42.0".to_owned(),
            ffmpeg_version: "N-1".to_owned(),
            client_api: "2.2".to_owned(),
            library_path: "/opt/homebrew/lib/libmpv.2.dylib".to_owned(),
            has_zimg: false,
            software_format: "bgr0".to_owned(),
            filters: vec!["hflip".to_owned()],
            demuxers: vec!["mp4".to_owned()],
            gpu_contexts: vec![],
            unavailable_deinterlace: vec!["yadif".to_owned()],
        };
        let runtime = runtime_check(&probe);
        assert_eq!(runtime.status, CheckStatus::Passed);
        assert!(runtime.summary.contains("mpv v0.42.0, FFmpeg N-1, API 2.2"), "{}", runtime.summary);

        let filters = filters_check(&probe);
        assert_eq!(filters.status, CheckStatus::Warning);
        assert!(filters.summary.contains("software frames are bgr0"), "{}", filters.summary);
        assert!(filters.hint.contains("sofalizer"), "{}", filters.hint);
        assert!(filters.hint.contains("yadif"), "{}", filters.hint);

        let empty = RuntimeProbe {
            mpv_version: String::new(),
            ..probe
        };
        assert_eq!(runtime_check(&empty).status, CheckStatus::Warning);
    }

    #[test]
    fn the_videotoolbox_row_distinguishes_none_from_one_codec() {
        let both = VideoToolboxSupport {
            h264: true,
            hevc: true,
        };
        assert_eq!(videotoolbox_check(&both, None).status, CheckStatus::Passed);
        assert!(
            videotoolbox_check(&both, Some("software"))
                .hint
                .contains("decoded in software")
        );
        let none = VideoToolboxSupport {
            h264: false,
            hevc: false,
        };
        assert_eq!(videotoolbox_check(&none, None).status, CheckStatus::Failed);
        let one = VideoToolboxSupport {
            h264: true,
            hevc: false,
        };
        assert_eq!(videotoolbox_check(&one, None).status, CheckStatus::Warning);
        assert!(videotoolbox_check(&one, None).summary.contains("H.264 true, HEVC false"));
    }

    #[test]
    fn a_self_check_run_that_never_loaded_names_the_loader_error() {
        let run = SelfCheckRun::failed(
            Path::new("/tmp/x.mp4"),
            "no such file",
            Duration::from_millis(3),
        );
        assert_eq!(run.result.status, CheckStatus::Failed);
        assert!(run.result.summary.contains("libmpv could not be loaded"), "{}", run.result.summary);
        assert!(run.error.as_deref().unwrap_or_default().contains("no such file"));
        assert_eq!(run.elapsed_ms, 3);
    }

    #[test]
    fn a_self_check_without_its_clip_fails_without_a_handle() {
        let library = match LoadedLibmpv::load() {
            Ok(library) => library,
            Err(error) => {
                eprintln!("SKIP a_self_check_without_its_clip_fails_without_a_handle: {error}");
                return;
            }
        };
        let run = run_self_check_with_library(
            &library,
            Path::new("/nonexistent/np-i30-self-check.mp4"),
            Duration::from_secs(1),
        );
        assert_eq!(run.result.status, CheckStatus::Failed);
        assert!(run.result.summary.contains("self-check clip is missing"), "{}", run.result.summary);
        assert!(run.elapsed_ms < 10_000);
    }

    #[test]
    fn default_self_check_clip_is_materialized_without_manifest_dir() {
        let path = default_self_check_clip();
        let text = path.display().to_string();
        assert!(
            !text.contains(env!("CARGO_MANIFEST_DIR")),
            "runtime clip path leaked CARGO_MANIFEST_DIR: {text}"
        );
        let bytes = std::fs::read(&path).expect("materialized clip exists");
        assert_eq!(bytes, EMBEDDED_SELF_CHECK_CLIP);
    }
}
