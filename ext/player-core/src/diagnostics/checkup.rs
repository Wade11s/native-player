//! What a checkup is, apart from whatever any one of them checks (P3.6, issue
//! #30).
//!
//! This is the pure half: the upstream GridPlayer rules of
//! `gridplayer/utils/checkup.py`, `gridplayer/dialogs/checkup.py`,
//! `gridplayer/main/self_check.py` and `gridplayer/mpv_player/abilities.py`,
//! ported without a single byte of I/O so every branch can be replayed against
//! `tests/fixtures/diagnostics/checkup_oracle.json` (640 cases, one per
//! upstream edge) and reused by the Checkup bridge unchanged.
//!
//! The four rules the issue turns on:
//!
//! - a check is a **diagnosis**, not a verdict: [`CheckStatus::Warning`] is
//!   the usual answer, and a check that never ran is `None`, which prints as
//!   `[ -- ] …: Not run` rather than pretending to be a result;
//! - the report is the same text the list shows, line for line
//!   ([`report_text`] is the only formatter, `Checkup` on the Rust side and the
//!   TSX copy button both call it);
//! - a check that panics, or returns an error, becomes
//!   `"<kind>: <message>"` — never a dead dialog ([`run_guarded_check`]);
//! - what a libmpv build can do is a set of names read out of its own log
//!   ([`names_under`]), and an empty set means "not known", not "nothing"
//!   ([`Abilities::has_filters`]).
//!
//! Untranslated on purpose: the report is copied into a support request, so it
//! stays in the English the oracle fixes (the same choice `report_text` makes
//! upstream). The UI's own strings go through `translate` in TSX.

use serde::{Deserialize, Serialize};

/// Seconds in a minute (`_elapsed_text`'s divisor upstream).
pub const SECONDS_IN_MINUTE: i64 = 60;

/// The heading libmpv prints before its lavfi filter list
/// (`_FILTERS_HEADING`).
pub const FILTERS_HEADING: &str = "Available libavfilter filters";

/// The heading libmpv prints before its GPU context list: newer builds (0.39
/// on) say the first, 0.37 the second (`_GPU_CONTEXTS_HEADING`).
pub const GPU_CONTEXTS_HEADINGS: [&str; 2] = ["Available GPU contexts", "GPU contexts (APIs)"];

/// The GPU context Direct draws a cell's own window into
/// (`OWN_WINDOW_GPU_CONTEXT`). Upstream picks `d3d11` on Windows and `x11egl`
/// everywhere else; this build is macOS-only and draws with the software
/// renderer, so the oracle's non-Windows value is the one the pure rules are
/// proved against and [`crate::diagnostics::probe`] reports the live decode
/// and render mode beside it instead of claiming a window context this build
/// never asks for.
pub const OWN_WINDOW_GPU_CONTEXT: &str = "x11egl";

/// A subtitle extension's demuxers, any one of them doing
/// (`_SUBTITLE_DEMUXERS`).
pub const SUBTITLE_DEMUXERS: [(&str, &[&str]); 16] = [
    ("aqt", &["aqtitle"]),
    ("ass", &["ass"]),
    ("ssa", &["ass"]),
    ("idx", &["vobsub"]),
    ("jss", &["jacosub"]),
    ("mks", &["matroska,webm"]),
    ("mpl2", &["mpl2"]),
    ("pjs", &["pjsub"]),
    ("rt", &["realtext"]),
    ("sami", &["sami"]),
    ("smi", &["sami"]),
    ("scc", &["scc"]),
    ("srt", &["srt"]),
    ("stl", &["stl"]),
    ("sub", &["microdvd", "subviewer", "subviewer1"]),
    ("vtt", &["webvtt"]),
];

/// How one check came out (`CheckStatus`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckStatus {
    /// It worked.
    Passed,
    /// Something worth knowing about, nothing broken.
    Warning,
    /// It did not work, and whatever it checked will not either.
    Failed,
    /// It does not apply here, and that is not a fault.
    Skipped,
}

impl CheckStatus {
    /// The string the oracle uses (`"passed"`, `"warning"`, …).
    pub fn as_str(self) -> &'static str {
        match self {
            CheckStatus::Passed => "passed",
            CheckStatus::Warning => "warning",
            CheckStatus::Failed => "failed",
            CheckStatus::Skipped => "skipped",
        }
    }

    /// The status a string names, or `None` for anything else.
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "passed" => CheckStatus::Passed,
            "warning" => CheckStatus::Warning,
            "failed" => CheckStatus::Failed,
            "skipped" => CheckStatus::Skipped,
            _ => return None,
        })
    }

    /// The badge the list and the report both show (`_status_tag`).
    pub fn tag(self) -> &'static str {
        match self {
            CheckStatus::Passed => "[ ok ]",
            CheckStatus::Warning => "[warn]",
            CheckStatus::Failed => "[fail]",
            CheckStatus::Skipped => "[skip]",
        }
    }
}

/// One check's answer (`CheckResult`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckResult {
    /// How it came out.
    pub status: CheckStatus,
    /// The one line that says what it found.
    pub summary: String,
    /// What to do about it, where there is something to do (may be empty, may
    /// be several lines).
    #[serde(default)]
    pub hint: String,
}

impl CheckResult {
    /// A result with a hint.
    pub fn new(status: CheckStatus, summary: impl Into<String>, hint: impl Into<String>) -> Self {
        CheckResult {
            status,
            summary: summary.into(),
            hint: hint.into(),
        }
    }

    /// A result with no hint.
    pub fn plain(status: CheckStatus, summary: impl Into<String>) -> Self {
        CheckResult::new(status, summary, "")
    }

    /// [`CheckStatus::Passed`] with no hint.
    pub fn passed(summary: impl Into<String>) -> Self {
        CheckResult::plain(CheckStatus::Passed, summary)
    }

    /// [`CheckStatus::Warning`] with no hint.
    pub fn warning(summary: impl Into<String>) -> Self {
        CheckResult::plain(CheckStatus::Warning, summary)
    }

    /// [`CheckStatus::Failed`] with no hint.
    pub fn failed(summary: impl Into<String>) -> Self {
        CheckResult::plain(CheckStatus::Failed, summary)
    }

    /// [`CheckStatus::Skipped`] with no hint.
    pub fn skipped(summary: impl Into<String>) -> Self {
        CheckResult::plain(CheckStatus::Skipped, summary)
    }
}

/// One row of the list: the check's name and what it said (`Check`).
///
/// `result` is `None` for a check that has not run yet — before the run, and
/// for every check after a run that was stopped early.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    /// The row's name, unique within a report (it is the report's row label).
    pub title: String,
    /// What it said, if it has run.
    #[serde(default)]
    pub result: Option<CheckResult>,
}

impl Check {
    /// A row that has not run.
    pub fn pending(title: impl Into<String>) -> Self {
        Check {
            title: title.into(),
            result: None,
        }
    }

    /// A row with an answer.
    pub fn with(title: impl Into<String>, result: CheckResult) -> Self {
        Check {
            title: title.into(),
            result: Some(result),
        }
    }
}

/// An ordered group of rows, for the list's headings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckGroup {
    /// The heading above its rows.
    pub title: String,
    /// Its rows, in run order.
    pub checks: Vec<Check>,
}

/// The whole list: the dialog's title, the line above it, and the groups in
/// run order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckupPlan {
    /// The dialog's title and the report's first line's subject.
    pub title: String,
    /// The line above the list, saying what is about to be tried.
    pub intro: String,
    /// The rows, grouped.
    pub groups: Vec<CheckGroup>,
}

impl CheckupPlan {
    /// Every row, in run order, flattened (`report_text`'s `rows`).
    pub fn rows(&self) -> Vec<(String, Option<CheckResult>)> {
        self.groups
            .iter()
            .flat_map(|group| group.checks.iter())
            .map(|check| (check.title.clone(), check.result.clone()))
            .collect()
    }

    /// The row titles, in run order: the run's schedule.
    pub fn check_titles(&self) -> Vec<String> {
        self.groups
            .iter()
            .flat_map(|group| group.checks.iter())
            .map(|check| check.title.clone())
            .collect()
    }

    /// The rows' answers, in run order (`_summary_line`'s input).
    pub fn results(&self) -> Vec<Option<CheckResult>> {
        self.groups
            .iter()
            .flat_map(|group| group.checks.iter())
            .map(|check| check.result.clone())
            .collect()
    }

    /// The run's one-line verdict (`_summary_line`).
    pub fn summary_line(&self) -> String {
        summary_line(&self.results())
    }

    /// How many rows have an answer.
    pub fn finished_count(&self) -> usize {
        self.groups
            .iter()
            .flat_map(|group| group.checks.iter())
            .filter(|check| check.result.is_some())
            .count()
    }

    /// This plan's plain-text report at `now_text` (`report_text`).
    pub fn report_text(&self, now_text: &str) -> String {
        report_text(&self.title, &self.rows(), now_text)
    }
}

/// The badge a row shows: `[ -- ]` for a check that never ran (`_status_tag`).
pub fn status_tag(result: Option<&CheckResult>) -> &'static str {
    match result {
        None => "[ -- ]",
        Some(result) => result.status.tag(),
    }
}

/// The message a check that went wrong in a way it had no answer for gets
/// (`_crashed`, `self_check._run`): `"<type>: <message>"`.
///
/// The type name and the message come from the caller rather than from a Rust
/// error's `Display`, because upstream's text is Python's
/// (`"ValueError: bad path"`, `"SystemExit: 2"`, `"[Errno 2] No such file or
/// directory"`): formatting a Rust `io::Error` would produce the same meaning
/// in different words, and the report is compared verbatim.
pub fn format_crashed_summary(type_name: &str, message: &str) -> CheckResult {
    CheckResult::failed(format!("{type_name}: {message}"))
}

/// A check that returned an error instead of a result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckError {
    /// The error's type name as it is reported (`"ValueError"`).
    pub kind: String,
    /// What it said (`"bad path"`).
    pub message: String,
}

impl CheckError {
    /// An error of `kind` with `message`.
    pub fn new(kind: impl Into<String>, message: impl Into<String>) -> Self {
        CheckError {
            kind: kind.into(),
            message: message.into(),
        }
    }
}

/// Runs one check behind the boundary every check crosses: an `Err` becomes a
/// failed row in upstream's own words, and a **panic** becomes one too instead
/// of taking the run (and the dialog) down with it.
///
/// Production calls this for every check it runs on the blocking pool; the
/// oracle replays its `raise_*` cases through it unchanged.
pub fn run_guarded_check<F>(check: F) -> CheckResult
where
    F: FnOnce() -> Result<CheckResult, CheckError> + std::panic::UnwindSafe,
{
    match std::panic::catch_unwind(check) {
        Ok(Ok(result)) => result,
        Ok(Err(error)) => format_crashed_summary(&error.kind, &error.message),
        Err(payload) => {
            let message = panic_message(&payload);
            CheckResult::failed(format!("panic: {message}"))
        }
    }
}

/// A panic payload as text (`&str` and `String` are what Rust panics with).
fn panic_message(payload: &Box<dyn std::any::Any + Send>) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_owned()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "<non-string panic payload>".to_owned()
    }
}

/// A check's summary, or `"Not run"` for one that never ran (`_summary_of`).
pub fn summary_or_not_run(result: Option<&CheckResult>) -> &str {
    match result {
        None => "Not run",
        Some(result) => result.summary.as_str(),
    }
}

/// The whole run as plain text, for pasting where it can be read
/// (`report_text`).
///
/// `rows` are `(title, result)` with `None` for a check that never ran, so an
/// abandoned run reports as much as it got through. `now_text` is the run's
/// timestamp as `"%Y-%m-%d %H:%M"`: production passes the local clock's, the
/// oracle replay passes its fixed `"2026-12-26 14:05"`.
pub fn report_text(title: &str, rows: &[(String, Option<CheckResult>)], now_text: &str) -> String {
    let mut lines = vec![format!("{title} - {now_text}"), String::new()];

    for (row_title, result) in rows {
        lines.push(format!(
            "{} {}: {}",
            status_tag(result.as_ref()),
            row_title,
            summary_or_not_run(result.as_ref())
        ));

        if let Some(result) = result {
            if !result.hint.is_empty() {
                // `f"    {line}".rstrip()`: a hint with a gap in it must not
                // leave a line of trailing spaces where the gap is.
                lines.extend(
                    python_splitlines(&result.hint)
                        .into_iter()
                        .map(|line| format!("    {line}").trim_end().to_owned()),
                );
            }
        }
    }

    lines.join("\n")
}

/// How far along a run is and how long it has taken, as the progress bar
/// spells it (`_elapsed_text`).
///
/// The literal `%v/%m - ` prefix is upstream's own (the bar substitutes the
/// counts into `%v`/`%m`); it is kept verbatim so the two dialogs read
/// identically. Python's `divmod` floors, so this does too: `-5` seconds is
/// `-1:55`, which `seconds / 60` alone would report as `0:05`.
pub fn elapsed_text(seconds: i64) -> String {
    let minutes = seconds.div_euclid(SECONDS_IN_MINUTE);
    let remainder = seconds.rem_euclid(SECONDS_IN_MINUTE);
    format!("%v/%m - {minutes}:{remainder:02}")
}

/// How the run came out, in the one line under the list (`_summary_line`).
///
/// A `None` row (never ran) and a [`CheckStatus::Skipped`] row are counted in
/// neither total: the line says what is worth looking at, and a check that
/// does not apply is not.
pub fn summary_line(results: &[Option<CheckResult>]) -> String {
    let counted = results.iter().flatten();
    let mut failed = 0usize;
    let mut warned = 0usize;
    for result in counted {
        match result.status {
            CheckStatus::Failed => failed += 1,
            CheckStatus::Warning => warned += 1,
            CheckStatus::Passed | CheckStatus::Skipped => {}
        }
    }

    match (failed, warned) {
        (0, 0) => "All good".to_owned(),
        (0, warned) => format!("Nothing failed, {warned} to look at"),
        (failed, 0) => format!("{failed} failed"),
        (failed, warned) => format!("{failed} failed, {warned} to look at"),
    }
}

/// Whether a decode self-check saw a picture and a sound (`_decoded`).
///
/// Upstream's truthiness rule is kept exactly, including its odd-looking
/// `"0 frames, sound decoded"` (a sound and no picture): the summary is read
/// against the log, so it says exactly what was and was not there.
pub fn decoded_verdict(frames: i64, has_audio: bool) -> CheckResult {
    if frames != 0 && has_audio {
        return CheckResult::passed("picture and sound decoded");
    }

    let sound = if has_audio { "" } else { "no " };
    CheckResult::failed(format!("{frames} frames, {sound}sound decoded"))
}

/// The names listed under each time one of `headings` was printed
/// (`_names_under`).
///
/// The list ends at the first line after a heading that is not a listed name —
/// after the filters, mpv prints its own lavfi options, and those must not be
/// read as filters. `headings` is a list because libmpv has printed the GPU
/// context list under two different titles; upstream's `str.startswith` with a
/// one-element tuple and with a string are the same test, so "starts with any
/// heading" is exact for both.
pub fn names_under(headings: &[String], lines: &[String]) -> Vec<String> {
    let mut names = Vec::new();
    let mut in_list = false;

    for line in lines {
        if headings
            .iter()
            .any(|heading| line.starts_with(heading.as_str()))
        {
            in_list = true;
            continue;
        }

        if !in_list {
            continue;
        }

        match listed_name(line) {
            Some(name) => names.push(name),
            None => in_list = false,
        }
    }

    names
}

/// The name on one listed line, as `_LISTED_NAME` reads it
/// (`r" {2,}(\S+)\s"`, matched at the start of the line).
///
/// Two or more spaces, then the name, then a whitespace character: a line that
/// merely *is* an indented name (`"  name"`) has no such character after it and
/// is not a listed name, which is exactly how upstream ends a block.
fn listed_name(line: &str) -> Option<String> {
    let mut spaces = 0usize;
    for character in line.chars() {
        if character == ' ' {
            spaces += 1;
        } else {
            break;
        }
    }
    if spaces < 2 {
        return None;
    }

    let rest = &line[spaces..];
    let end = rest
        .char_indices()
        .find(|(_, character)| character.is_whitespace())
        .map(|(index, _)| index)?;
    if end == 0 {
        return None;
    }

    Some(rest[..end].to_owned())
}

/// `str.splitlines()`: split on every separator Python accepts — `\n`, `\r`,
/// `\r\n` (one break), `\v`, `\f`, `\x1c`, `\x1d`, `\x1e`, `\x85`,
/// `\u{2028}` and `\u{2029}` — with a trailing separator not producing a
/// final empty line and an empty string splitting to nothing.
///
/// The full set (not just `\n`/`\r`) so an exotic hint cannot split differently
/// in Rust than in upstream's producer, which uses `str.splitlines()`.
fn python_splitlines(text: &str) -> Vec<&str> {
    fn is_separator(character: char) -> bool {
        matches!(
            character,
            '\n' | '\r'
                | '\u{000b}'
                | '\u{000c}'
                | '\u{001c}'
                | '\u{001d}'
                | '\u{001e}'
                | '\u{0085}'
                | '\u{2028}'
                | '\u{2029}'
        )
    }

    let mut lines = Vec::new();
    let mut start = 0usize;
    let mut characters = text.char_indices().peekable();
    while let Some((index, character)) = characters.next() {
        if !is_separator(character) {
            continue;
        }
        lines.push(&text[start..index]);
        let mut end = index + character.len_utf8();
        // `\r\n` is a single break in Python, not two.
        if character == '\r' && let Some((next_index, '\n')) = characters.peek().copied() {
            characters.next();
            end = next_index + 1;
        }
        start = end;
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

/// A media library upstream can find on disk (`MediaLib`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaLib {
    /// libVLC, which this build does not ship (out of scope).
    Vlc,
    /// libmpv, the one engine this build has.
    Mpv,
}

impl MediaLib {
    /// The name the messages use (`"VLC"`, `"MPV"`).
    pub fn name(self) -> &'static str {
        match self {
            MediaLib::Vlc => "VLC",
            MediaLib::Mpv => "MPV",
        }
    }
}

/// Why a library is unusable (`LibProblem`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibProblem {
    /// It is not on disk anywhere the loader looks.
    Missing,
    /// It is on disk and `dlopen` refused it.
    WontLoad,
    /// It loaded and its client API is below the minimum.
    TooOld,
}

impl LibProblem {
    /// The problem upstream's numeric `LibProblem` value names, or `None` for
    /// a value this build does not know.
    pub fn from_upstream(value: i64) -> Option<Self> {
        Some(match value {
            1 => LibProblem::Missing,
            2 => LibProblem::WontLoad,
            3 => LibProblem::TooOld,
            _ => return None,
        })
    }
}

/// What to tell the user about a library that will not do (`lib_problem_text`).
///
/// `Ok(None)` means "nothing to say: it is there and it loaded". `Err` is the
/// one unmapped pair upstream raises `KeyError` for — (VLC, [`LibProblem::TooOld`]),
/// which its table simply has no line for. This build ships no VLC, so the pair
/// is unreachable in production; it is modelled rather than papered over
/// because a wrong message is worse than a missing one.
pub fn lib_problem_text(
    lib: MediaLib,
    loaded_problem: Option<LibProblem>,
    find_returns: bool,
) -> Result<Option<String>, String> {
    let problem = match loaded_problem {
        Some(problem) => Some(problem),
        None if find_returns => None,
        None => Some(LibProblem::Missing),
    };

    let Some(problem) = problem else {
        return Ok(None);
    };

    let text = match (lib, problem) {
        (MediaLib::Vlc, LibProblem::Missing) => "VLC not found",
        (MediaLib::Vlc, LibProblem::WontLoad) => "VLC won't load",
        (MediaLib::Mpv, LibProblem::Missing) => "libmpv not found",
        (MediaLib::Mpv, LibProblem::WontLoad) => "libmpv won't load",
        (MediaLib::Mpv, LibProblem::TooOld) => "libmpv is too old",
        (MediaLib::Vlc, LibProblem::TooOld) => {
            return Err(format!(
                "KeyError: no message for ({}, TooOld) in upstream's table",
                lib.name()
            ));
        }
    };

    Ok(Some(text.to_owned()))
}

/// The message for a libmpv problem, as the Checkup row shows it.
///
/// This is the production-facing half of [`lib_problem_text`]: the library this
/// build ships is libmpv, so the VLC pairs never come up.
pub fn libmpv_problem_text(problem: Option<LibProblem>, find_returns: bool) -> Option<String> {
    match lib_problem_text(MediaLib::Mpv, problem, find_returns) {
        Ok(text) => text,
        // Unreachable for libmpv (every pair is in the table); a failure here
        // would be a bug in the table, and the row says so rather than lying.
        Err(error) => Some(error),
    }
}

/// What of a libmpv build's FFmpeg this app can ask for (`Abilities`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Abilities {
    /// The lavfi filters it lists (empty: not known, so everything).
    pub filters: Vec<String>,
    /// Its `demuxer-lavf-list` (empty: not known, so everything).
    pub demuxers: Vec<String>,
    /// Whether it has zimg (which decides the software render format).
    pub has_zimg: bool,
    /// The GPU contexts it lists (empty: not known, so everything).
    pub gpu_contexts: Vec<String>,
}

impl Abilities {
    /// Nothing known: every ask is offered (upstream's own default).
    pub fn unknown() -> Self {
        Abilities {
            filters: Vec::new(),
            demuxers: Vec::new(),
            has_zimg: false,
            gpu_contexts: Vec::new(),
        }
    }

    /// `Abilities::unknown()` with zimg known.
    pub fn with_zimg(has_zimg: bool) -> Self {
        Abilities {
            filters: Vec::new(),
            demuxers: Vec::new(),
            has_zimg,
            gpu_contexts: Vec::new(),
        }
    }

    /// Whether every one of `names` is available; an empty filter set means
    /// "not known", so anything is (`Abilities.has_filters`).
    pub fn has_filters(&self, names: &[String]) -> bool {
        if self.filters.is_empty() {
            return true;
        }
        names.iter().all(|name| self.filters.contains(name))
    }

    /// Whether Direct could draw into a window it is given
    /// (`Abilities.draws_into_windows`), with the GPU context to look for.
    ///
    /// An empty context set means "not known", so yes; macOS never asks mpv to
    /// draw into the cell's own window (the software renderer draws it), so
    /// production reports this as information only.
    pub fn draws_into_windows_for(&self, own_context: &str) -> bool {
        self.gpu_contexts.is_empty() || self.gpu_contexts.iter().any(|name| name == own_context)
    }

    /// The same with [`OWN_WINDOW_GPU_CONTEXT`].
    pub fn draws_into_windows(&self) -> bool {
        self.draws_into_windows_for(OWN_WINDOW_GPU_CONTEXT)
    }

    /// Whether this build can read a subtitle file of that extension
    /// (`Abilities.reads_subtitle_file`).
    pub fn reads_subtitle_file(&self, path: &str) -> bool {
        let Some(needed) = subtitle_demuxers_for(path) else {
            return true;
        };
        if self.demuxers.is_empty() {
            return true;
        }
        needed.iter().any(|name| self.demuxers.contains(name))
    }
}

/// The demuxers that read a subtitle file of this path's extension, or `None`
/// when the extension is unknown (so the file is offered, like upstream).
///
/// The extension is the last component's after the final `.`, lowercased
/// (`Path.suffix[1:].casefold()`): `dir.srt/file` has none, because the last
/// component has no dot.
fn subtitle_demuxers_for(path: &str) -> Option<Vec<String>> {
    let last = path.rsplit('/').next().unwrap_or(path);
    let (stem, extension) = last.rsplit_once('.')?;
    if stem.is_empty() && !extension.is_empty() {
        // `.srt` is a hidden file with no extension upstream (`Path('.srt')`
        // has no suffix), so nothing is needed.
        return None;
    }
    let extension = extension.to_lowercase();
    let needed = SUBTITLE_DEMUXERS
        .iter()
        .find(|(name, _)| *name == extension)
        .map(|(_, needed)| needed.iter().map(|name| (*name).to_owned()).collect())?;
    Some(needed)
}

/// The decode self-check's summary, as Checkup shows it: upstream's
/// picture-and-sound verdict plus the numbers the issue asks for (position
/// reached, duration, frames, elapsed).
pub fn self_check_summary(
    verdict: &CheckResult,
    position_seconds: f64,
    duration_seconds: f64,
    frames: i64,
    elapsed_ms: u128,
) -> String {
    format!(
        "{} (position {position_seconds:.2}s of {duration_seconds:.2}s, {frames} frames, {elapsed_ms} ms)",
        verdict.summary
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_status_tags_are_upstreams_own_strings() {
        assert_eq!(CheckStatus::Passed.tag(), "[ ok ]");
        assert_eq!(CheckStatus::Warning.tag(), "[warn]");
        assert_eq!(CheckStatus::Failed.tag(), "[fail]");
        assert_eq!(CheckStatus::Skipped.tag(), "[skip]");
        assert_eq!(status_tag(None), "[ -- ]");
        for status in [
            CheckStatus::Passed,
            CheckStatus::Warning,
            CheckStatus::Failed,
            CheckStatus::Skipped,
        ] {
            assert_eq!(CheckStatus::parse(status.as_str()), Some(status));
        }
        assert_eq!(CheckStatus::parse("TimedOut"), None);
    }

    #[test]
    fn elapsed_text_floors_negative_seconds_as_python_divmod_does() {
        assert_eq!(elapsed_text(0), "%v/%m - 0:00");
        assert_eq!(elapsed_text(59), "%v/%m - 0:59");
        assert_eq!(elapsed_text(60), "%v/%m - 1:00");
        assert_eq!(elapsed_text(125), "%v/%m - 2:05");
        assert_eq!(elapsed_text(-1), "%v/%m - -1:59");
        assert_eq!(elapsed_text(-5), "%v/%m - -1:55");
    }

    #[test]
    fn the_summary_line_counts_failures_and_warnings_only() {
        assert_eq!(summary_line(&[]), "All good");
        assert_eq!(
            summary_line(&[Some(CheckResult::passed("ok")), None]),
            "All good"
        );
        assert_eq!(
            summary_line(&[
                Some(CheckResult::warning("meh")),
                Some(CheckResult::skipped("n/a")),
                None,
            ]),
            "Nothing failed, 1 to look at"
        );
        assert_eq!(
            summary_line(&[
                Some(CheckResult::failed("no")),
                Some(CheckResult::failed("no")),
                Some(CheckResult::warning("meh")),
            ]),
            "2 failed, 1 to look at"
        );
        assert_eq!(
            summary_line(&[Some(CheckResult::failed("no"))]),
            "1 failed"
        );
    }

    #[test]
    fn a_listed_name_needs_two_spaces_and_a_trailing_space() {
        assert_eq!(listed_name("  yadif            Deinterlace"), Some("yadif".to_owned()));
        assert_eq!(listed_name("    x11egl   X11/EGL"), Some("x11egl".to_owned()));
        assert_eq!(listed_name(" yadif   one space"), None);
        assert_eq!(listed_name("  name"), None, "no whitespace after the name");
        assert_eq!(listed_name("\tname  tab"), None, "a tab is not two leading spaces");
        assert_eq!(listed_name("  hflip  "), Some("hflip".to_owned()));
    }

    #[test]
    fn a_block_ends_at_the_first_line_that_is_not_a_name() {
        let headings = vec!["Available libavfilter filters".to_owned()];
        let lines: Vec<String> = [
            "mpv log line",
            "Available libavfilter filters",
            "  yadif            Deinterlace the input image.",
            "  bwdif            Deinterlace the input image.",
            "End of filters",
            "  hflip            Not in a list any more.",
        ]
        .iter()
        .map(|line| (*line).to_owned())
        .collect();
        assert_eq!(
            names_under(&headings, &lines),
            vec!["yadif".to_owned(), "bwdif".to_owned()]
        );
    }

    #[test]
    fn abilities_offer_everything_until_they_know() {
        let unknown = Abilities::unknown();
        assert!(unknown.has_filters(&["yadif".to_owned()]));
        assert!(unknown.draws_into_windows());
        assert!(unknown.reads_subtitle_file("a.srt"));

        let known = Abilities {
            filters: vec!["yadif".to_owned()],
            demuxers: vec!["srt".to_owned()],
            has_zimg: true,
            gpu_contexts: vec!["vulkan".to_owned()],
        };
        assert!(known.has_filters(&["yadif".to_owned()]));
        assert!(!known.has_filters(&["yadif".to_owned(), "bwdif".to_owned()]));
        assert!(!known.draws_into_windows());
        assert!(known.draws_into_windows_for("vulkan"));
        assert!(known.reads_subtitle_file("a.SRT"));
        assert!(known.reads_subtitle_file("f.txt"), "an unknown extension is offered");
        assert!(known.reads_subtitle_file("dir.srt/file"), "no extension on the last component");
    }

    #[test]
    fn subtitle_demuxers_ignore_a_dot_in_a_directory_name() {
        assert_eq!(subtitle_demuxers_for("a.srt"), Some(vec!["srt".to_owned()]));
        assert_eq!(
            subtitle_demuxers_for("x/h.sub"),
            Some(vec![
                "microdvd".to_owned(),
                "subviewer".to_owned(),
                "subviewer1".to_owned()
            ])
        );
        assert_eq!(subtitle_demuxers_for("noext"), None);
        assert_eq!(subtitle_demuxers_for("dir.srt/file"), None);
    }

    #[test]
    fn the_decoded_verdict_is_upstreams_truthiness_rule() {
        assert_eq!(decoded_verdict(90, true).summary, "picture and sound decoded");
        assert_eq!(decoded_verdict(0, false).summary, "0 frames, no sound decoded");
        assert_eq!(
            decoded_verdict(0, true).summary,
            "0 frames, sound decoded",
            "upstream's literal quirk is kept"
        );
        assert_eq!(decoded_verdict(12, false).status, CheckStatus::Failed);
    }

    #[test]
    fn a_panicking_check_becomes_a_failed_row() {
        let result = run_guarded_check(|| -> Result<CheckResult, CheckError> {
            panic!("intentional: the guard test");
        });
        assert_eq!(result.status, CheckStatus::Failed);
        assert!(
            result.summary.starts_with("panic: intentional: the guard test"),
            "{}",
            result.summary
        );
    }

    #[test]
    fn an_errored_check_is_reported_in_upstreams_words() {
        let result = run_guarded_check(|| {
            Err(CheckError::new("PermissionError", "[Errno 13] Permission denied"))
        });
        assert_eq!(result.summary, "PermissionError: [Errno 13] Permission denied");
        assert_eq!(check_with_hint().hint, "hint");
    }

    fn check_with_hint() -> CheckResult {
        run_guarded_check(|| Ok(CheckResult::new(CheckStatus::Warning, "meh", "hint")))
    }

    #[test]
    fn the_report_is_the_row_list_with_its_hints_indented() {
        let rows = vec![
            ("Library".to_owned(), Some(CheckResult::passed("found"))),
            ("Version".to_owned(), None),
            (
                "Decode".to_owned(),
                Some(CheckResult::new(
                    CheckStatus::Warning,
                    "older than baseline",
                    "Upgrade libmpv\n\n  or use MPVKit  ",
                )),
            ),
        ];
        assert_eq!(
            report_text("Checkup", &rows, "2026-12-26 14:05"),
            "Checkup - 2026-12-26 14:05\n\
             \n\
             [ ok ] Library: found\n\
             [ -- ] Version: Not run\n\
             [warn] Decode: older than baseline\n    \
             Upgrade libmpv\n\
             \n      \
             or use MPVKit"
        );
    }

    #[test]
    fn python_splitlines_drops_one_trailing_separator() {
        assert_eq!(python_splitlines("a\nb"), vec!["a", "b"]);
        assert_eq!(python_splitlines("a\nb\n"), vec!["a", "b"]);
        assert_eq!(python_splitlines("a\r\nb\rc"), vec!["a", "b", "c"]);
        assert_eq!(python_splitlines(""), Vec::<&str>::new());
        assert_eq!(python_splitlines("\n"), vec![""]);
    }

    #[test]
    fn python_splitlines_matches_the_full_python_separator_set() {
        // Expected values generated by Python 3's own `str.splitlines()`: every
        // separator, `\r\n` as one break, and the trailing-line rule.
        let cases: &[(&str, &[&str])] = &[
            ("a\u{000b}b", &["a", "b"]),
            ("a\u{000c}b", &["a", "b"]),
            ("a\u{001c}b\u{001d}c\u{001e}d", &["a", "b", "c", "d"]),
            ("a\u{0085}b", &["a", "b"]),
            ("a\u{2028}b\u{2029}c", &["a", "b", "c"]),
            ("\r\n", &[""]),
            ("\u{2028}", &[""]),
            ("a\u{2028}", &["a"]),
            ("", &[]),
            ("a\n", &["a"]),
            ("a\n\n", &["a", ""]),
            ("a\r\nb\rc\n", &["a", "b", "c"]),
            (
                "a\u{000b}b\u{000c}c\u{001c}d\u{001d}e\u{001e}f\u{0085}g\u{2028}h\u{2029}i",
                &["a", "b", "c", "d", "e", "f", "g", "h", "i"],
            ),
            ("a\u{2028}\u{2029}\r\nb", &["a", "", "", "b"]),
            ("x\r\r\n\ny", &["x", "", "", "y"]),
        ];
        for (text, expected) in cases {
            assert_eq!(
                python_splitlines(text),
                expected.to_vec(),
                "splitlines({text:?})"
            );
        }
    }

    #[test]
    fn the_lib_problem_table_matches_upstream() {
        assert_eq!(
            lib_problem_text(MediaLib::Mpv, None, false),
            Ok(Some("libmpv not found".to_owned()))
        );
        assert_eq!(lib_problem_text(MediaLib::Mpv, None, true), Ok(None));
        assert_eq!(
            lib_problem_text(MediaLib::Mpv, Some(LibProblem::TooOld), true),
            Ok(Some("libmpv is too old".to_owned()))
        );
        assert!(lib_problem_text(MediaLib::Vlc, Some(LibProblem::TooOld), true).is_err());
        assert_eq!(LibProblem::from_upstream(4), None);
        assert_eq!(
            libmpv_problem_text(Some(LibProblem::WontLoad), true),
            Some("libmpv won't load".to_owned())
        );
    }

    #[test]
    fn a_plan_flattens_its_groups_in_order() {
        let plan = CheckupPlan {
            title: "Checkup".to_owned(),
            intro: "intro".to_owned(),
            groups: vec![
                CheckGroup {
                    title: "App".to_owned(),
                    checks: vec![
                        Check::with("Version", CheckResult::passed("0.1.0")),
                        Check::pending("Data directory"),
                    ],
                },
                CheckGroup {
                    title: "Playback".to_owned(),
                    checks: vec![Check::with("Self-check", CheckResult::failed("no picture"))],
                },
            ],
        };
        assert_eq!(
            plan.check_titles(),
            vec!["Version", "Data directory", "Self-check"]
        );
        assert_eq!(plan.finished_count(), 2);
        assert_eq!(plan.summary_line(), "1 failed");
        assert!(plan.report_text("2026-12-26 14:05").contains("[ -- ] Data directory: Not run"));
    }

    #[test]
    fn the_self_check_summary_carries_the_numbers_the_issue_asks_for() {
        let verdict = decoded_verdict(30, true);
        let summary = self_check_summary(&verdict, 1.0, 1.0, 30, 412);
        assert!(summary.starts_with("picture and sound decoded (position 1.00s of 1.00s"));
        assert!(summary.contains("30 frames, 412 ms"), "{summary}");
    }
}
