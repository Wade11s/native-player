//! The rotating file log, its redaction rules and the panic hook (P3.6, issue
//! #30).
//!
//! The issue asks for three things of the log, and each is here as a piece
//! that can be tested without a process-wide logger:
//!
//! - **a file under the data directory** — `${dataDir}/logs/nativeplayer.log`,
//!   one line per record: `2026-12-26T01:30:00.123Z [INFO] [target] message`,
//!   written through the `log` facade ([`FileLogger`] implements `log::Log`);
//! - **rotation** — past [`LOG_MAX_BYTES`] the file becomes `.1`, `.1` becomes
//!   `.2`, and so on up to [`LOG_KEEP_ROTATED`] files, all inside the logger's
//!   own `logs` directory and all named from constants here, so no caller can
//!   point the rotation at anything else ([`RotatingFileWriter`]);
//! - **redaction** — a token, a password or an `Authorization` header that
//!   reaches a log line must not stay in it ([`redact_sensitive`]).
//!
//! Three process-wide things sit on top, each with the guard rails a desktop
//! app needs: [`init_file_logging`] is idempotent (`log::set_logger` may only
//! be called once per process, and a TSX hot reload or a second window must not
//! panic); [`install_panic_hook`] chains to whatever hook was there and puts it
//! back when its guard is dropped (the test form); and
//! [`ensure_panic_hook_installed`] installs the **one** process-lifetime hook the
//! app keeps ([`Once`], never restored, never doubled) — that is the hook
//! `Diagnostics::install_logging` wires in production.
//!
//! Threading: the writer is `Arc<Mutex<…>>`, and a poisoned lock is recovered
//! (`unwrap_or_else(PoisonError::into_inner)`) so a panic while holding it can
//! never wedge logging. `log::Log::log` returns `()`, so every failure inside
//! it — a removed directory, a full disk — is swallowed: logging may lose a
//! line, never the app.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use log::{Level, LevelFilter, Log, Metadata, Record};

/// The `logs` directory's name under the data directory.
pub const LOG_DIR_NAME: &str = "logs";

/// The current log file's name.
pub const LOG_FILE_NAME: &str = "nativeplayer.log";

/// The panic record's name, beside the log (the issue allows either this or an
/// `ERROR` line in the log; a separate file survives a rotation in the middle
/// of a panic, and the support bundle includes it when it is there).
pub const PANIC_FILE_NAME: &str = "panic.log";

/// The size a log file may reach before it rotates: 10 MB.
pub const LOG_MAX_BYTES: u64 = 10 * 1024 * 1024;

/// How many rotated files are kept (`nativeplayer.log.1` … `.3`).
pub const LOG_KEEP_ROTATED: usize = 3;

/// Keys whose values never reach a log line.
const SENSITIVE_KEYS: [&str; 14] = [
    "access_token",
    "api_key",
    "apikey",
    "authorization",
    "client_secret",
    "cookie",
    "credential",
    "credentials",
    "password",
    "refresh_token",
    "secret",
    "set-cookie",
    "token",
    "x-api-key",
];

/// The `logs` directory for a data directory.
pub fn logs_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(LOG_DIR_NAME)
}

/// The current log file's path for a data directory.
pub fn log_file_path(data_dir: &Path) -> PathBuf {
    logs_dir(data_dir).join(LOG_FILE_NAME)
}

/// The panic record's path for a data directory.
pub fn panic_file_path(data_dir: &Path) -> PathBuf {
    logs_dir(data_dir).join(PANIC_FILE_NAME)
}

/// A UTC timestamp as `2026-12-26T01:30:00.123Z` (ISO-8601, milliseconds).
///
/// Hand-rolled from `SystemTime` rather than a date crate: the log needs one
/// format, the crate has no date dependency, and the conversion is pure, so it
/// is unit-tested against fixed instants.
pub fn format_timestamp_utc(time: SystemTime) -> String {
    let duration = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let seconds = duration.as_secs();
    let millis = duration.subsec_millis();
    let days = i64::try_from(seconds / 86_400).unwrap_or(i64::MAX);
    let second_of_day = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    let hour = second_of_day / 3_600;
    let minute = (second_of_day % 3_600) / 60;
    let second = second_of_day % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

/// The civil date `days` after 1970-01-01 (Howard Hinnant's `civil_from_days`,
/// the algorithm every date library uses).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year, u32::try_from(m).unwrap_or(1), u32::try_from(d).unwrap_or(1))
}

/// The log line for one record, without its newline:
/// `2026-12-26T01:30:00.123Z [INFO] [target] message`, already redacted.
pub fn format_log_line(now_text: &str, level: Level, target: &str, message: &str) -> String {
    format!(
        "{now_text} [{}] [{target}] {}",
        level.as_str(),
        redact_sensitive(message)
    )
}

/// A text with the values of credential-shaped keys replaced by
/// `<redacted>`.
///
/// Redaction is deliberately blunt: it is better to lose the tail of a
/// diagnostic line than to publish a token into a support bundle. The shapes
/// it knows are the ones that reach a log:
///
/// - `token=abc123`, `api_key=…`, `password: …` — the value ends at whitespace,
///   at a `&`, `,` or `;`, or at the quote it started with;
/// - `Authorization: Bearer abc.def` — the header's whole value;
/// - a quoted JSON value, `"password": "hunter2"`.
pub fn redact_sensitive(text: &str) -> String {
    // ASCII-only lowercasing preserves exact UTF-8 byte lengths and char
    // boundaries (unlike `str::to_lowercase()`, which expands `İ`, `ẞ`, `K`).
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;

    while index < text.len() {
        let mut matched: Option<(usize, usize)> = None;
        for key in SENSITIVE_KEYS {
            if lower[index..].starts_with(key) {
                // The key must start a word, or `mytoken=` would be found in
                // the middle of a name and its value needlessly removed.
                let word_start = index == 0
                    || !lower[..index]
                        .chars()
                        .next_back()
                        .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-');
                if word_start {
                    matched = Some((index, index + key.len()));
                    break;
                }
            }
        }

        let Some((start, after_key)) = matched else {
            if let Some((next_index, replacement)) = bearer_at(index, &lower, text) {
                out.push_str(&replacement);
                index = next_index;
                continue;
            }
            if let Some((next_index, replacement)) = url_userinfo_at(index, text) {
                out.push_str(&replacement);
                index = next_index;
                continue;
            }
            let character = text[index..].chars().next().unwrap_or(' ');
            out.push(character);
            index += character.len_utf8();
            continue;
        };

        // A redaction only happens for a `key=value` or `key: value` shape:
        // "token" in ordinary prose keeps its word.
        let mut separator = after_key;
        if separator < text.len()
            && (text[separator..].starts_with('"') || text[separator..].starts_with('\''))
        {
            // A quoted key: `{"password": "…"}`.
            separator += 1;
        }
        while separator < text.len() && text[separator..].starts_with(' ') {
            separator += 1;
        }
        if !(separator < text.len()
            && (text[separator..].starts_with('=') || text[separator..].starts_with(':')))
        {
            out.push_str(&text[start..after_key]);
            index = after_key;
            continue;
        }
        out.push_str(&text[start..=separator]);
        let mut cursor = separator + 1;
        while cursor < text.len() && text[cursor..].starts_with(' ') {
            out.push(' ');
            cursor += 1;
        }

        // A `Bearer` token is two words: keep the scheme, drop the token.
        let mut scheme = "";
        if lower[cursor..].starts_with("bearer") {
            scheme = "Bearer ";
            cursor += "bearer".len();
            while cursor < text.len() && text[cursor..].starts_with(' ') {
                cursor += 1;
            }
        }

        let quote = if cursor < text.len() && (text[cursor..].starts_with('"') || text[cursor..].starts_with('\'')) {
            Some(&text[cursor..cursor + 1])
        } else {
            None
        };

        if let Some(quote) = quote {
            out.push_str(quote);
            cursor += 1;
            let quote_char = quote.chars().next().unwrap_or('"');
            while cursor < text.len() {
                let character = text[cursor..].chars().next().unwrap_or(' ');
                if character == '\\' {
                    cursor += character.len_utf8();
                    if cursor < text.len() {
                        let escaped = text[cursor..].chars().next().unwrap_or(' ');
                        cursor += escaped.len_utf8();
                    }
                    continue;
                }
                if character == quote_char {
                    break;
                }
                cursor += character.len_utf8();
            }
            out.push_str(scheme);
            out.push_str("<redacted>");
            if cursor < text.len() {
                out.push_str(quote);
                cursor += 1;
            }
        } else {
            out.push_str(scheme);
            out.push_str("<redacted>");
            while cursor < text.len() {
                let character = text[cursor..].chars().next().unwrap_or(' ');
                if character.is_whitespace() || matches!(character, '&' | ',' | ';' | ')' | ']' | '}') {
                    break;
                }
                cursor += character.len_utf8();
            }
        }

        index = cursor;
    }

    out
}

/// A bare `Bearer <token>` at `index`: the replacement text and where the
/// token ends.
///
/// An `Authorization` header that reached a log may be logged without its
/// header name (`"Bearer eyJ…"` in a request line), so the scheme is redacted
/// wherever it starts a word and is followed by a token.
fn bearer_at(index: usize, lower: &str, text: &str) -> Option<(usize, String)> {
    const SCHEME: &str = "bearer";
    if !lower[index..].starts_with(SCHEME) {
        return None;
    }
    let word_start = index == 0
        || !lower[..index]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_');
    if !word_start {
        return None;
    }

    let mut cursor = index + SCHEME.len();
    if !(cursor < text.len() && text[cursor..].starts_with(' ')) {
        return None;
    }
    let spaces_start = cursor;
    while cursor < text.len() && text[cursor..].starts_with(' ') {
        cursor += 1;
    }
    let token_start = cursor;
    while cursor < text.len() {
        let character = text[cursor..].chars().next().unwrap_or(' ');
        if character.is_whitespace() || matches!(character, '&' | ',' | ';' | ')' | ']' | '}') {
            break;
        }
        cursor += character.len_utf8();
    }
    if cursor == token_start {
        return None;
    }

    let scheme = &text[index..index + SCHEME.len()];
    let gap = &text[spaces_start..token_start];
    Some((cursor, format!("{scheme}{gap}<redacted>")))
}

/// Redacts `scheme://user:pass@host` to `scheme://<redacted>@host`.
fn url_userinfo_at(index: usize, text: &str) -> Option<(usize, String)> {
    let rest = &text[index..];
    if !rest.starts_with("://") {
        return None;
    }
    let after = index + 3;
    let authority = &text[after..];
    let authority_end = authority
        .find(|c: char| c.is_whitespace() || matches!(c, '/' | '?' | '#' | '"' | '\'' | ',' | ';' | ')'))
        .unwrap_or(authority.len());
    let at_offset = authority[..authority_end].rfind('@')?;
    Some((after + at_offset + 1, "://<redacted>@".to_owned()))
}

/// The rotating writer: one directory, one file name, a size and a count.
///
/// Everything it will ever rename or remove is built from [`LOG_FILE_NAME`]
/// here, so a caller cannot pass a path this writer would delete: the only
/// files it touches are `nativeplayer.log` and `nativeplayer.log.<n>` inside
/// the directory it was constructed with.
#[derive(Debug, Clone)]
pub struct RotatingFileWriter {
    dir: PathBuf,
    max_bytes: u64,
    keep_rotated: usize,
    lock: Arc<Mutex<()>>,
}

impl RotatingFileWriter {
    /// A writer for `logs_dir`, rotating past `max_bytes` and keeping
    /// `keep_rotated` files.
    pub fn new(logs_dir: impl Into<PathBuf>, max_bytes: u64, keep_rotated: usize) -> Self {
        RotatingFileWriter {
            dir: logs_dir.into(),
            max_bytes,
            keep_rotated,
            lock: Arc::new(Mutex::new(())),
        }
    }

    /// The production writer: [`LOG_MAX_BYTES`] and [`LOG_KEEP_ROTATED`].
    pub fn with_defaults(logs_dir: impl Into<PathBuf>) -> Self {
        RotatingFileWriter::new(logs_dir, LOG_MAX_BYTES, LOG_KEEP_ROTATED)
    }

    /// The directory it writes into.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The current file's path.
    pub fn log_path(&self) -> PathBuf {
        self.dir.join(LOG_FILE_NAME)
    }

    /// The `n`-th rotated file's path (`nativeplayer.log.1` is the newest).
    pub fn rotated_path(&self, n: usize) -> PathBuf {
        self.dir.join(format!("{LOG_FILE_NAME}.{n}"))
    }

    /// Append one record, rotating first when the record would take the file
    /// past its limit.
    ///
    /// The newline is added here so a message can never inject a fake record's
    /// level prefix without its own line.
    pub fn write_line(&self, line: &str) -> std::io::Result<()> {
        let guard = self.lock.lock().unwrap_or_else(|poison| poison.into_inner());
        self.write_locked(&format!("{line}\n"))?;
        drop(guard);
        Ok(())
    }

    /// Append already-terminated text.
    fn write_locked(&self, text: &str) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let path = self.log_path();
        let existing = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
        if existing > 0 && existing + text.len() as u64 > self.max_bytes {
            self.rotate()?;
        }
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.log_path())?;
        file.write_all(text.as_bytes())
    }

    /// Shift the files up one: `.n` → `.n+1` from the oldest, then the current
    /// file → `.1`, then a fresh current file.
    fn rotate(&self) -> std::io::Result<()> {
        if self.keep_rotated == 0 {
            return std::fs::remove_file(self.log_path()).or(Ok(()));
        }
        for n in (1..self.keep_rotated).rev() {
            let from = self.rotated_path(n);
            if from.exists() {
                // `rename` replaces the destination, so the oldest file simply
                // goes away — that is the rotation, and it is the only file
                // this code ever discards.
                std::fs::rename(&from, self.rotated_path(n + 1))?;
            }
        }
        std::fs::rename(self.log_path(), self.rotated_path(1))?;
        Ok(())
    }

    /// Every file in the directory that belongs to this logger, current first.
    pub fn files(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        if self.log_path().exists() {
            paths.push(self.log_path());
        }
        for n in 1..=self.keep_rotated {
            let path = self.rotated_path(n);
            if path.exists() {
                paths.push(path);
            }
        }
        paths
    }
}

/// A `log::Log` that writes [`format_log_line`] records into a
/// [`RotatingFileWriter`].
///
/// Every failure is swallowed: `log::Log::log` has no way to report one, and a
/// diagnostics log may never take the app down.
#[derive(Debug)]
pub struct FileLogger {
    writer: RotatingFileWriter,
    now: fn() -> SystemTime,
}

impl FileLogger {
    /// A logger writing into `logs_dir`.
    pub fn new(logs_dir: impl Into<PathBuf>) -> Self {
        FileLogger {
            writer: RotatingFileWriter::with_defaults(logs_dir),
            now: SystemTime::now,
        }
    }

    /// The same with an explicit clock (a test's fixed timestamps).
    pub fn with_clock(logs_dir: impl Into<PathBuf>, now: fn() -> SystemTime) -> Self {
        FileLogger {
            writer: RotatingFileWriter::with_defaults(logs_dir),
            now,
        }
    }

    /// The writer underneath.
    pub fn writer(&self) -> &RotatingFileWriter {
        &self.writer
    }

    /// One record's line, as the file gets it.
    pub fn line_for(&self, level: Level, target: &str, message: &str) -> String {
        format_log_line(&format_timestamp_utc((self.now)()), level, target, message)
    }
}

impl Log for FileLogger {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
        // The `log` facade filters by `log::max_level()` before it calls a
        // logger; answering `true` here keeps a directly driven logger (a
        // test, or `log::logger().log(...)`) writing what it is given.
        true
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = self.line_for(record.level(), record.target(), &record.args().to_string());
        // Never `?`: a log line is not worth a panic, and the file may have
        // been removed (a temporary directory, a user cleaning up).
        let _ = self.writer.write_line(&line);
    }

    fn flush(&self) {
        // Every record opens, appends and closes, so there is nothing held.
    }
}

/// What [`init_file_logging`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogInitOutcome {
    /// The process-wide logger is now this crate's, at `Info`.
    Initialized,
    /// A previous call in this process already installed it; nothing changed.
    AlreadyInitialized,
}

/// The process's logger, once (the writer lives as long as the process).
static LOGGER: OnceLock<FileLogger> = OnceLock::new();

/// Runs the install exactly once.
static INSTALL: Once = Once::new();

/// The install's result, which every later call re-reads.
static INSTALL_RESULT: OnceLock<Result<(), String>> = OnceLock::new();

/// Whether a call has already reported [`LogInitOutcome::Initialized`].
static INSTALLED_HERE: AtomicBool = AtomicBool::new(false);

/// Install the file logger for `data_dir`, or report that it is already
/// installed.
///
/// `log::set_logger` may only be called once in a process, and the shell may
/// call this from a window's mount and again after a hot reload: the second
/// call must be an `Ok(AlreadyInitialized)`, never an error and never a panic.
pub fn init_file_logging(data_dir: &Path) -> Result<LogInitOutcome, String> {
    let dir = logs_dir(data_dir);
    std::fs::create_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;

    let logger = LOGGER.get_or_init(|| FileLogger::new(dir));

    INSTALL.call_once(|| {
        let result = log::set_logger(logger).map_err(|error| {
            format!("another logger is already installed in this process: {error}")
        });
        match result {
            Ok(()) => {
                log::set_max_level(LevelFilter::Info);
                let _ = INSTALL_RESULT.set(Ok(()));
            }
            Err(error) => {
                let _ = INSTALL_RESULT.set(Err(error));
            }
        }
    });

    match INSTALL_RESULT.get() {
        Some(Ok(())) => {
            if INSTALLED_HERE.swap(true, Ordering::SeqCst) {
                Ok(LogInitOutcome::AlreadyInitialized)
            } else {
                Ok(LogInitOutcome::Initialized)
            }
        }
        Some(Err(error)) => Err(error.clone()),
        None => Err("the logger install did not run".to_owned()),
    }
}

/// The directory the installed logger writes into, if one is installed.
pub fn installed_logs_dir() -> Option<PathBuf> {
    LOGGER.get().map(|logger| logger.writer.dir().to_path_buf())
}

/// Whether debug records are written (`log::set_max_level`).
pub fn set_debug_logging(enabled: bool) {
    log::set_max_level(if enabled {
        LevelFilter::Debug
    } else {
        LevelFilter::Info
    });
}

/// The current level filter.
pub fn log_level_filter() -> LevelFilter {
    log::max_level()
}

/// Log one event through the facade (redaction happens in the writer).
pub fn log_event(level: Level, target: &str, message: &str) {
    log::logger().log(
        &Record::builder()
            .level(level)
            .target(target)
            .args(format_args!("{}", redact_sensitive(message)))
            .build(),
    );
}

/// The startup summary's lines: what the log says a bug report needs, each
/// already redacted.
///
/// Pure so the strings are testable; [`log_startup_summary`] writes them.
pub fn startup_summary_lines(
    app_version: &str,
    nsh_version: &str,
    libmpv: Option<(&str, &str)>,
    decode_mode: &str,
    decode_backend: &str,
    data_dir: &Path,
) -> Vec<(String, String)> {
    let (libmpv_path, libmpv_version) = match libmpv {
        Some((path, version)) => (path, version),
        None => ("not loaded", "unknown"),
    };
    vec![
        (
            "diagnostics".to_owned(),
            format!("NativePlayer {app_version} (NSH {nsh_version}) starting"),
        ),
        (
            "diagnostics".to_owned(),
            format!("libmpv {libmpv_version} at {libmpv_path}"),
        ),
        (
            "diagnostics".to_owned(),
            format!("decode mode {decode_mode}, active backend {decode_backend}"),
        ),
        (
            "diagnostics".to_owned(),
            format!("data directory {}", data_dir.display()),
        ),
    ]
}

/// Write [`startup_summary_lines`] at `Info`.
pub fn log_startup_summary(
    app_version: &str,
    nsh_version: &str,
    libmpv: Option<(&str, &str)>,
    decode_mode: &str,
    decode_backend: &str,
    data_dir: &Path,
) {
    for (target, line) in startup_summary_lines(
        app_version,
        nsh_version,
        libmpv,
        decode_mode,
        decode_backend,
        data_dir,
    ) {
        log_event(Level::Info, &target, &line);
    }
}

/// A panic payload as text (`&str` and `String` are what Rust panics with).
fn payload_text(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_owned()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "<non-string panic payload>".to_owned()
    }
}

/// Append one panic record to `panic.log` in `logs_dir`.
///
/// One line per panic: the timestamp, the thread, the message and the
/// location, all redacted. A second panic appends rather than replacing, so a
/// crash loop leaves its trail.
pub fn write_panic_record(
    logs_dir: &Path,
    now_text: &str,
    thread: &str,
    payload: &str,
    location: Option<(&str, u32)>,
) -> std::io::Result<()> {
    std::fs::create_dir_all(logs_dir)?;
    let where_text = match location {
        Some((file, line)) => format!("{file}:{line}"),
        None => "<unknown location>".to_owned(),
    };
    let line = format!(
        "{now_text} [PANIC] [{thread}] {} (at {where_text})\n",
        redact_sensitive(payload)
    );
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(logs_dir.join(PANIC_FILE_NAME))?;
    file.write_all(line.as_bytes())
}

/// Restores the hook that was installed before [`install_panic_hook`] when it
/// is dropped (dropping the guard is the only way back, so a test cannot leave
/// a hook behind).
pub struct PanicHookGuard {
    previous: Arc<Mutex<Option<Box<dyn Fn(&std::panic::PanicHookInfo<'_>) + Send + Sync>>>>,
}

impl PanicHookGuard {
    /// Trigger the previous hook by hand (tests and diagnostics only).
    pub fn previous(&self) -> Arc<Mutex<Option<Box<dyn Fn(&std::panic::PanicHookInfo<'_>) + Send + Sync>>>> {
        Arc::clone(&self.previous)
    }
}

impl Drop for PanicHookGuard {
    fn drop(&mut self) {
        // Take *our* hook out first, so nothing can fire between the two
        // installs, then put the original back.
        let _ours = std::panic::take_hook();
        let previous = self
            .previous
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .take();
        if let Some(previous) = previous {
            std::panic::set_hook(previous);
        }
    }
}

/// Runs the production panic-hook install exactly once per process.
static PRODUCTION_PANIC_HOOK: Once = Once::new();

/// Install the **process-lifetime** panic hook for `data_dir`, or report that
/// it is already installed (`false`).
///
/// This is the production twin of [`install_panic_hook`]: it never restores the
/// previous hook (a crash hook that goes away when a dialog closes is not a
/// crash hook), and a second call — `install_logging` after a hot reload or in
/// a second window — returns `false` instead of chaining a second writer, so
/// one panic is exactly one record. The record goes to [`panic_file_path`]'s
/// own file, which is the path the bridge reports as `panicFile` and the one
/// the support bundle includes as `panic.log`.
///
/// Like the guard form, the hook chains to whatever hook was installed before,
/// so the default stderr message and `cargo test`'s panic output still happen.
pub fn ensure_panic_hook_installed(data_dir: &Path) -> bool {
    let mut target = Some(logs_dir(data_dir));
    let mut installed_now = false;
    PRODUCTION_PANIC_HOOK.call_once(|| {
        let logs = target.take().unwrap_or_default();
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let thread = std::thread::current()
                .name()
                .unwrap_or("<unnamed>")
                .to_owned();
            let payload = payload_text(info.payload());
            let location = info.location().map(|place| (place.file(), place.line()));
            // The writer ignores its own I/O errors (`write_panic_record`
            // returns `Result` and is never unwrapped here): a panic while
            // logging a panic must not abort the process.
            let _ = write_panic_record(
                &logs,
                &format_timestamp_utc(SystemTime::now()),
                &thread,
                &payload,
                location,
            );
            previous(info);
        }));
        installed_now = true;
    });
    installed_now
}

/// Install a panic hook that records the panic into `logs_dir/panic.log` and
/// then calls the hook that was installed before.
///
/// Chaining (not replacing) means the default hook's stderr message, and
/// `cargo test`'s panic output, still happen: this adds a file record, it does
/// not take the crash away.
pub fn install_panic_hook(logs_dir: impl Into<PathBuf>) -> PanicHookGuard {
    let logs_dir = logs_dir.into();
    let previous: Arc<Mutex<Option<Box<dyn Fn(&std::panic::PanicHookInfo<'_>) + Send + Sync>>>> =
        Arc::new(Mutex::new(Some(std::panic::take_hook())));
    let chained = Arc::clone(&previous);

    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current()
            .name()
            .unwrap_or("<unnamed>")
            .to_owned();
        let payload = payload_text(info.payload());
        let location = info.location().map(|place| (place.file(), place.line()));
        let _ = write_panic_record(
            &logs_dir,
            &format_timestamp_utc(SystemTime::now()),
            &thread,
            &payload,
            location,
        );
        let guard = chained.lock().unwrap_or_else(|poison| poison.into_inner());
        if let Some(previous) = guard.as_ref() {
            previous(info);
        }
    }));

    PanicHookGuard { previous }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn fixed(seconds: u64, millis: u32) -> SystemTime {
        UNIX_EPOCH + Duration::new(seconds, millis * 1_000_000)
    }

    #[test]
    fn timestamps_are_iso_8601_utc_with_milliseconds() {
        assert_eq!(
            format_timestamp_utc(fixed(0, 0)),
            "1970-01-01T00:00:00.000Z"
        );
        assert_eq!(
            format_timestamp_utc(fixed(1_800_000_000, 123)),
            "2027-01-15T08:00:00.123Z"
        );
        // A leap day, and the last second of a year.
        assert_eq!(
            format_timestamp_utc(fixed(1_709_164_800, 0)),
            "2024-02-29T00:00:00.000Z"
        );
        assert_eq!(
            format_timestamp_utc(fixed(1_735_689_599, 999)),
            "2024-12-31T23:59:59.999Z"
        );
    }

    #[test]
    fn a_log_line_carries_its_time_level_target_and_message() {
        let line = format_log_line(
            "2026-12-26T01:30:00.123Z",
            Level::Info,
            "diagnostics",
            "NativePlayer 0.1.0 starting",
        );
        assert_eq!(
            line,
            "2026-12-26T01:30:00.123Z [INFO] [diagnostics] NativePlayer 0.1.0 starting"
        );
        assert_eq!(Level::Warn.as_str(), "WARN");
        assert_eq!(Level::Error.as_str(), "ERROR");
    }

    #[test]
    fn secrets_never_reach_a_log_line() {
        let redacted = redact_sensitive("start token=zzTop1 api_key=zzKey9 password: hunter2 end");
        assert!(!redacted.contains("zzTop1"), "{redacted}");
        assert!(!redacted.contains("zzKey9"), "{redacted}");
        assert!(!redacted.contains("hunter2"), "{redacted}");
        assert!(redacted.contains("token=<redacted>"), "{redacted}");
        assert!(redacted.contains("api_key=<redacted>"), "{redacted}");
        assert!(redacted.contains("password: <redacted>"), "{redacted}");
        assert!(redacted.contains("start") && redacted.contains("end"));

        let bearer = redact_sensitive("Authorization: Bearer secretvalue");
        assert!(!bearer.contains("secretvalue"), "{bearer}");
        assert!(bearer.contains("Bearer <redacted>"), "{bearer}");

        let quoted = redact_sensitive(r#"{"password": "hunter2", "rate": 1.5}"#);
        assert!(!quoted.contains("hunter2"), "{quoted}");
        assert!(quoted.contains("\"rate\": 1.5"), "{quoted}");

        let token_word = redact_sensitive("Bearer secretvalue");
        assert!(!token_word.contains("secretvalue"), "{token_word}");

        // Ordinary prose keeps its words: only a `key=value` shape redacts.
        assert_eq!(redact_sensitive("token budget is fine"), "token budget is fine");
        assert_eq!(redact_sensitive("a token"), "a token");
    }

    #[test]
    fn a_writer_rotates_at_the_boundary_and_keeps_the_newest_content() {
        let dir = tempfile::tempdir().expect("a temp dir");
        // Each line is 46 bytes with its newline; 100 holds two of them.
        let line = "01234567890123456789012345678901234567890123";
        let writer = RotatingFileWriter::new(dir.path(), 100, 3);
        let line_bytes = (line.len() + 1) as u64;
        assert!(2 * line_bytes <= 100 && 3 * line_bytes > 100, "the boundary");
        writer.write_line(line).expect("write 1");
        writer.write_line(line).expect("write 2");
        assert_eq!(
            std::fs::metadata(writer.log_path()).expect("size").len(),
            2 * line_bytes
        );
        assert!(!writer.rotated_path(1).exists(), "two lines still fit");

        writer.write_line(line).expect("write 3");
        assert_eq!(
            std::fs::metadata(writer.log_path()).expect("size").len(),
            line_bytes,
            "the third line starts a fresh file"
        );
        let rotated = std::fs::read_to_string(writer.rotated_path(1)).expect("rotated");
        assert_eq!(rotated, format!("{line}\n{line}\n"));
        assert_eq!(writer.files().len(), 2);
    }

    #[test]
    fn rotation_shifts_three_files_and_never_leaves_a_fourth() {
        let dir = tempfile::tempdir().expect("a temp dir");
        // Each line is 11 bytes with its newline, so 20 bytes holds one line.
        // `line-0000` with its newline is 10 bytes, so 15 holds one line and
        // the second one rotates.
        let writer = RotatingFileWriter::new(dir.path(), 15, 3);
        for n in 0..10 {
            writer.write_line(&format!("line-{n:04}")).expect("a line");
        }

        let files = writer.files();
        assert_eq!(files.len(), 4, "current plus three rotated: {files:?}");
        assert_eq!(files[1], writer.rotated_path(1));

        // Each file has exactly one line, and `nativeplayer.log` has the last.
        let current = std::fs::read_to_string(writer.log_path()).expect("current");
        assert_eq!(current, "line-0009\n");
        let newest = std::fs::read_to_string(writer.rotated_path(1)).expect(".1");
        assert_eq!(newest, "line-0008\n");
        let oldest = std::fs::read_to_string(writer.rotated_path(3)).expect(".3");
        assert_eq!(oldest, "line-0006\n", "the fourth file is gone, not kept");

        // Nothing outside the writer's own file family is ever created.
        let mut names: Vec<String> = std::fs::read_dir(dir.path())
            .expect("the logs dir")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            vec![
                "nativeplayer.log".to_owned(),
                "nativeplayer.log.1".to_owned(),
                "nativeplayer.log.2".to_owned(),
                "nativeplayer.log.3".to_owned(),
            ]
        );
    }

    #[test]
    fn eight_threads_writing_two_hundred_lines_stay_within_the_bound() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let writer = Arc::new(RotatingFileWriter::new(dir.path(), 4 * 1024, 3));
        let mut threads = Vec::new();
        for thread_index in 0..8 {
            let writer = Arc::clone(&writer);
            threads.push(std::thread::spawn(move || {
                for line_index in 0..200 {
                    writer
                        .write_line(&format!(
                            "2026-12-26T01:30:00.123Z [INFO] [t{thread_index}] line {line_index} {}",
                            "x".repeat(20)
                        ))
                        .expect("a line");
                }
            }));
        }
        for thread in threads {
            assert!(thread.join().is_ok(), "no writer thread may panic");
        }

        let files = writer.files();
        assert!(files.len() <= 4, "current plus three rotated: {files:?}");
        for file in &files {
            let size = std::fs::metadata(file).expect("size").len();
            assert!(size <= 4 * 1024 + 200, "{} is {size} bytes", file.display());
            assert!(size > 0, "{} is empty", file.display());
        }
        // Every retained line is a whole record, and the files hold what four
        // 4 KB files can hold (the older writes are the rotation's cost).
        let mut total = 0usize;
        for file in &files {
            for line in std::fs::read_to_string(file).expect("read").lines() {
                assert!(
                    line.starts_with("2026-12-26T01:30:00.123Z [INFO] [t")
                        && line.contains("] line "),
                    "a whole record, never half of one: {line}"
                );
                total += 1;
            }
        }
        assert!(total >= 40, "the retained records: {total}");
    }

    #[test]
    fn a_file_logger_writes_the_line_and_swallows_a_vanished_directory() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let logger = FileLogger::with_clock(dir.path(), || fixed(1_800_000_000, 7));
        logger.log(
            &Record::builder()
                .level(Level::Info)
                .target("diagnostics")
                .args(format_args!("hello token=abc123"))
                .build(),
        );
        let text = std::fs::read_to_string(dir.path().join(LOG_FILE_NAME)).expect("the log");
        assert_eq!(
            text,
            "2027-01-15T08:00:00.007Z [INFO] [diagnostics] hello token=<redacted>\n"
        );

        std::fs::remove_dir_all(dir.path()).expect("remove the directory");
        // No panic, no error: a logger for a directory that is gone is silent.
        logger.log(
            &Record::builder()
                .level(Level::Error)
                .target("diagnostics")
                .args(format_args!("still alive"))
                .build(),
        );
    }

    #[test]
    fn the_startup_summary_names_the_versions_and_the_backend() {
        let lines = startup_summary_lines(
            "0.1.0",
            "0.12.0",
            Some(("/opt/homebrew/lib/libmpv.2.dylib", "mpv 0.42.0")),
            "auto",
            "videotoolbox-copy",
            Path::new("/tmp/np-data"),
        );
        let joined = lines
            .iter()
            .map(|(_, line)| line.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined.contains("NativePlayer 0.1.0 (NSH 0.12.0) starting"), "{joined}");
        assert!(joined.contains("libmpv mpv 0.42.0 at /opt/homebrew/lib/libmpv.2.dylib"), "{joined}");
        assert!(joined.contains("decode mode auto, active backend videotoolbox-copy"), "{joined}");
        assert!(joined.contains("data directory /tmp/np-data"), "{joined}");

        let without = startup_summary_lines("0.1.0", "0.12.0", None, "software", "software", Path::new("/tmp/x"));
        assert!(without[1].1.contains("libmpv unknown at not loaded"), "{:?}", without[1].1);
    }

    #[test]
    fn a_panic_record_is_one_redacted_line() {
        let dir = tempfile::tempdir().expect("a temp dir");
        write_panic_record(
            dir.path(),
            "2026-12-26T01:30:00.123Z",
            "np-panic-probe",
            "boom token=abc123",
            Some(("tests/diagnostics_logging.rs", 42)),
        )
        .expect("a record");
        write_panic_record(
            dir.path(),
            "2026-12-26T01:30:01.000Z",
            "<unnamed>",
            "second",
            None,
        )
        .expect("a second record");

        let text = std::fs::read_to_string(dir.path().join(PANIC_FILE_NAME)).expect("the file");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "one line per panic: {text}");
        assert_eq!(
            lines[0],
            "2026-12-26T01:30:00.123Z [PANIC] [np-panic-probe] boom token=<redacted> (at tests/diagnostics_logging.rs:42)"
        );
        assert_eq!(
            lines[1],
            "2026-12-26T01:30:01.000Z [PANIC] [<unnamed>] second (at <unknown location>)"
        );
    }

    #[test]
    fn redact_sensitive_handles_unicode_escapes_headers_and_url_userinfo() {
        // Length-changing Unicode under `str::to_lowercase()`: must never panic.
        for sample in [
            "İsmail token=secret123",
            "ẞ foo api_key=key456",
            "Kelvin password: pw789",
        ] {
            let redacted = redact_sensitive(sample);
            assert!(redacted.contains("<redacted>"), "{sample:?} -> {redacted:?}");
            assert!(!redacted.contains("secret123"), "{redacted:?}");
            assert!(!redacted.contains("key456"), "{redacted:?}");
            assert!(!redacted.contains("pw789"), "{redacted:?}");
        }

        // Escaped quotes inside a JSON secret must not terminate redaction early.
        let json_secret = r#"{"password": "abc\"def", "ok": true}"#;
        let redacted_json = redact_sensitive(json_secret);
        assert!(
            redacted_json.contains(r#""password": "<redacted>""#),
            "{redacted_json}"
        );
        assert!(!redacted_json.contains("def"), "{redacted_json}");
        assert!(redacted_json.contains(r#""ok": true"#), "{redacted_json}");

        // Hyphenated and cookie headers.
        assert_eq!(
            redact_sensitive("x-api-key: s3cr3t"),
            "x-api-key: <redacted>"
        );
        assert_eq!(
            redact_sensitive("Cookie: session=xyz"),
            "Cookie: <redacted>"
        );
        assert_eq!(
            redact_sensitive("Set-Cookie: sid=abc"),
            "Set-Cookie: <redacted>"
        );

        // URL userinfo.
        assert_eq!(
            redact_sensitive("fetch https://user:pass@example.com/path"),
            "fetch https://<redacted>@example.com/path"
        );
    }
}
