//! Where a screenshot goes, what it is called, and putting it there.
//!
//! Port of upstream `gridplayer/utils/screenshots.py` at
//! `0d395209d6a59a98c64019ab0fbe92d147602f83` (GPL-3.0-or-later, see
//! `LICENSE`), which this module and its oracle fixtures follow line for
//! line: the template specifiers (`%f`, `%F`, `%p`, `%P`, `%n`, `%D`, `%T`,
//! `%tX`, `%%`), the sanitization order, the `%n` / " (N)" collision rules,
//! and the atomic `O_CREAT | O_EXCL` reservation.
//!
//! Two deliberate differences from the Python, both because the port is
//! honest about what it can do:
//!
//! - No Qt: a captured frame arrives as [`super::pixels::CapturedFrame`]
//!   instead of a `QImage` or a PNG file VLC wrote, so `save_screenshot`
//!   always encodes (there is no "copy the file through untouched" branch).
//! - Time is formatted from integer fields ([`LocalDateTime`]), so the
//!   filename rules are pure and pinned by the oracle. The one clock read
//!   is [`LocalDateTime::now`] (the local wall clock, as upstream's
//!   `datetime.now().astimezone()`) for the production save path.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::encode;
use super::error::SnapshotError;
use super::pixels::CapturedFrame;

/// The folder a screenshot goes in when the setting is empty.
pub const SCREENSHOTS_DIR_NAME: &str = "screenshots";

/// The name a template that sanitizes to nothing gets.
pub const DEFAULT_STEM: &str = "screenshot";

/// The `strftime` letters `%tX` accepts.
pub const TIME_SPECIFIERS: &str = "YymdHMS";

/// `%D`'s date format.
pub const DATE_FORMAT: &str = "%Y-%m-%d";

/// `%T`'s date-and-time format.
pub const DATE_TIME_FORMAT: &str = "%Y-%m-%d_%H-%M-%S";

/// Longer than any video extension, short enough that "Part.2 of 3" keeps its
/// tail.
pub const MAX_EXTENSION_LENGTH: usize = 5;

/// Well short of the 255 a name can have, leaving room for the extension and
/// a " (N)" suffix.
pub const MAX_STEM_LENGTH: usize = 150;

/// The video name is cut shorter still, so what the template puts after it
/// (the `%n` above all) is not the part that goes.
pub const MAX_TITLE_LENGTH: usize = 100;

/// How far `%n` counts, or " (N)" without it (upstream `MAX_NAME_TRIES`).
pub const MAX_NAME_TRIES: u32 = 100_000;

/// The image formats a screenshot can be saved as: upstream
/// `ScreenshotFormat`, which has **only** `png` and `jpg` (no webp).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenshotFormat {
    /// Lossless PNG (`"png"`).
    Png,
    /// JPEG at `screenshots/jpg_quality` (`"jpg"`).
    Jpg,
}

/// Every format, in enum order (for tests and the settings validation).
pub const SCREENSHOT_FORMATS: [ScreenshotFormat; 2] =
    [ScreenshotFormat::Png, ScreenshotFormat::Jpg];

impl ScreenshotFormat {
    /// The settings value (`"png"` / `"jpg"`).
    pub fn as_str(self) -> &'static str {
        match self {
            ScreenshotFormat::Png => "png",
            ScreenshotFormat::Jpg => "jpg",
        }
    }

    /// The file extension (upstream `FORMAT_EXTENSIONS`, identity for both).
    pub fn extension(self) -> &'static str {
        match self {
            ScreenshotFormat::Png => "png",
            ScreenshotFormat::Jpg => "jpg",
        }
    }

    /// The format a settings value means, `None` for anything else.
    pub fn parse(value: &str) -> Option<Self> {
        SCREENSHOT_FORMATS
            .into_iter()
            .find(|format| format.as_str() == value)
    }
}

/// The settings keys' default values, exactly as upstream `settings.py` has
/// them. The controller takes these when the store has no answer yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenshotDefaults;

impl ScreenshotDefaults {
    /// `screenshots/dir`: empty, meaning `app_data_dir()/screenshots`.
    pub const DIR: &'static str = "";
    /// `screenshots/filename_template`.
    pub const FILENAME_TEMPLATE: &'static str = "%F_%P";
    /// `screenshots/format`.
    pub const FORMAT: &'static str = "png";
    /// `screenshots/jpg_quality`.
    pub const JPG_QUALITY: i64 = 90;
}

/// A wall-clock date and time, the fields `%D`, `%T` and `%tX` are made of.
///
/// Upstream formats a `datetime`; the port keeps the integer fields so the
/// specifier rules are pure (no chrono, no timezone database) and the oracle
/// can pin `2026-09-24 13:05:09` exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalDateTime {
    /// Four-digit year (`%tY`).
    pub year: i64,
    /// Month, `1..=12` (`%tm`).
    pub month: u32,
    /// Day of the month, `1..=31` (`%td`).
    pub day: u32,
    /// Hour, `0..=23` (`%tH`).
    pub hour: u32,
    /// Minute, `0..=59` (`%tM`).
    pub minute: u32,
    /// Second, `0..=59` (`%tS`).
    pub second: u32,
}

impl LocalDateTime {
    /// The local wall clock now, as upstream's `datetime.now().astimezone()`.
    ///
    /// The only clock read in this module; everything else formats an
    /// explicit value, so `cargo test` never depends on the machine's time.
    pub fn now() -> Self {
        #[cfg(unix)]
        {
            // SAFETY: `localtime_r` writes one `struct tm` into `time`'s
            // storage; both pointers are valid for the call.
            let mut time: libc::time_t = 0;
            unsafe { libc::time(&mut time) };
            let mut tm = std::mem::MaybeUninit::<libc::tm>::uninit();
            let filled = unsafe { libc::localtime_r(&time, tm.as_mut_ptr()) };
            if !filled.is_null() {
                // SAFETY: `localtime_r` initialized `tm` when it returned
                // non-NULL.
                let tm = unsafe { tm.assume_init() };
                return Self {
                    year: i64::from(tm.tm_year) + 1900,
                    month: u32::try_from(tm.tm_mon + 1).unwrap_or(1),
                    day: u32::try_from(tm.tm_mday).unwrap_or(1),
                    hour: u32::try_from(tm.tm_hour).unwrap_or(0),
                    minute: u32::try_from(tm.tm_min).unwrap_or(0),
                    second: u32::try_from(tm.tm_sec).unwrap_or(0),
                };
            }
        }

        Self::from_unix_seconds(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_secs() as i64)
                .unwrap_or(0),
        )
    }

    /// The UTC date and time `seconds` after the Unix epoch.
    ///
    /// Howard Hinnant's `civil_from_days`; the fallback when the platform
    /// clock is unavailable, and the arithmetic the tests pin.
    pub fn from_unix_seconds(seconds: i64) -> Self {
        let days = seconds.div_euclid(86_400);
        let of_day = seconds.rem_euclid(86_400);
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let of_era = z.rem_euclid(146_097);
        let year_of_era =
            (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
        let year = year_of_era + era * 400;
        let day_of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let shifted_month = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
        let month = if shifted_month < 10 {
            shifted_month + 3
        } else {
            shifted_month - 9
        };

        Self {
            year: if month <= 2 { year + 1 } else { year },
            month: u32::try_from(month).unwrap_or(1),
            day: u32::try_from(day).unwrap_or(1),
            hour: u32::try_from(of_day / 3600).unwrap_or(0),
            minute: u32::try_from((of_day % 3600) / 60).unwrap_or(0),
            second: u32::try_from(of_day % 60).unwrap_or(0),
        }
    }

    /// Upstream `now.strftime("%Y-%m-%d")` (`%D`).
    pub fn date_txt(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// Upstream `now.strftime("%Y-%m-%d_%H-%M-%S")` (`%T`).
    pub fn date_time_txt(&self) -> String {
        format!(
            "{}_{:02}-{:02}-{:02}",
            self.date_txt(),
            self.hour,
            self.minute,
            self.second
        )
    }

    /// One `%tX` letter, `None` for a letter `TIME_SPECIFIERS` does not list.
    pub fn time_txt(&self, specifier: char) -> Option<String> {
        let text = match specifier {
            'Y' => format!("{:04}", self.year),
            'y' => format!("{:02}", self.year.rem_euclid(100)),
            'm' => format!("{:02}", self.month),
            'd' => format!("{:02}", self.day),
            'H' => format!("{:02}", self.hour),
            'M' => format!("{:02}", self.minute),
            'S' => format!("{:02}", self.second),
            _ => return None,
        };
        Some(text)
    }
}

/// What a file name is made from, before the number in it is known
/// (upstream `ScreenshotName`).
#[derive(Debug, Clone, PartialEq)]
pub struct ScreenshotName {
    /// The `screenshots/filename_template` setting.
    pub template: String,
    /// The video's title, as the player shows it.
    pub title: String,
    /// The position in the video, in milliseconds.
    pub position_ms: i64,
    /// When the screenshot was taken.
    pub now: LocalDateTime,
}

impl ScreenshotName {
    /// Whether the template has a `%n` (`has_counter`): the counter template
    /// has no " (N)" suffix, and a template without it counts up instead.
    pub fn has_counter(&self) -> bool {
        has_counter(&self.template)
    }

    /// The stem (name without extension) for candidate `number`.
    pub fn stem(&self, number: u32) -> String {
        render_filename(
            &self.template,
            &self.title,
            self.position_ms,
            self.now,
            number,
        )
    }
}

/// One `%…` match of upstream's `_SPECIFIER_RE = r"%(t.?|.?)"` (DOTALL),
/// as character indices into the template.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Specifier {
    /// Index of the `%`.
    start: usize,
    /// Index one past the last consumed character.
    end: usize,
    /// The group: `""`, one character, or `"t"` plus one character.
    group: String,
}

/// Every specifier match of `template`, left to right, non-overlapping —
/// Python's `re.finditer` over the upstream pattern.
///
/// Scans by code point (Python 3 strings and `re` are indexed by code point;
/// `.` matches one code point under DOTALL).
fn scan_specifiers(template: &str) -> Vec<Specifier> {
    let chars: Vec<char> = template.chars().collect();
    let mut found = Vec::new();
    let mut index = 0;

    while index < chars.len() {
        if chars[index] != '%' {
            index += 1;
            continue;
        }

        let mut end = index + 1;
        let mut group = String::new();

        if end < chars.len() {
            if chars[end] == 't' {
                group.push('t');
                end += 1;
                if end < chars.len() {
                    group.push(chars[end]);
                    end += 1;
                }
            } else {
                group.push(chars[end]);
                end += 1;
            }
        }

        found.push(Specifier {
            start: index,
            end,
            group,
        });
        index = end;
    }

    found
}

/// Upstream `_is_known`.
fn is_known(specifier: &str) -> bool {
    if matches!(specifier, "f" | "F" | "p" | "P" | "n" | "D" | "T" | "%") {
        return true;
    }

    let mut chars = specifier.chars();
    matches!(chars.next(), Some('t'))
        && matches!(chars.next(), Some(letter) if TIME_SPECIFIERS.contains(letter))
        && chars.next().is_none()
}

/// Upstream `unknown_specifiers`: the specifiers nothing fills in, as written.
pub fn unknown_specifiers(template: &str) -> Vec<String> {
    scan_specifiers(template)
        .into_iter()
        .filter(|specifier| !is_known(&specifier.group))
        .map(|specifier| format!("%{}", specifier.group))
        .collect()
}

/// Upstream `has_counter`: whether the template has a `%n`.
pub fn has_counter(template: &str) -> bool {
    scan_specifiers(template)
        .iter()
        .any(|specifier| specifier.group == "n")
}

/// A video position as it can go into a file name: `01-02-03.456`.
pub fn position_txt(position_ms: i64, with_ms: bool) -> String {
    let clamped = position_ms.max(0);
    let seconds = clamped / 1000;
    let milliseconds = clamped % 1000;
    let minutes = seconds / 60;
    let hours = minutes / 60;

    let position = format!(
        "{:02}-{:02}-{:02}",
        hours,
        minutes % 60,
        seconds % 60
    );

    if with_ms {
        format!("{position}.{milliseconds:03}")
    } else {
        position
    }
}

/// Upstream `_without_extension`: the title short of what looks like a file
/// extension on the end of it.
///
/// Not `Path`'s idea of one: a title is as often a URL, and the slashes in
/// that are no folders.
fn without_extension(title: &str) -> String {
    let Some(dot) = title.rfind('.') else {
        return title.to_owned();
    };

    let stem = &title[..dot];
    let extension = &title[dot + 1..];
    let is_extension = !stem.is_empty()
        && !extension.is_empty()
        && extension.chars().all(char::is_alphanumeric)
        && extension.chars().count() <= MAX_EXTENSION_LENGTH;

    if is_extension {
        stem.to_owned()
    } else {
        title.to_owned()
    }
}

/// The file name (without extension) a template gives for a frame.
///
/// A specifier nothing fills in is left the way it was written, the same as a
/// percent sign at the very end. The substituted name is sanitized afterwards,
/// so a `%` in a title is sanitized with the rest (upstream's order).
pub fn render_filename(
    template: &str,
    title: &str,
    position_ms: i64,
    now: LocalDateTime,
    number: u32,
) -> String {
    let title: String = title.chars().take(MAX_TITLE_LENGTH).collect();
    let chars: Vec<char> = template.chars().collect();

    let mut rendered = String::with_capacity(template.len() + 16);
    let mut cursor = 0;

    for specifier in scan_specifiers(template) {
        rendered.extend(&chars[cursor..specifier.start]);
        cursor = specifier.end;

        let replacement = match specifier.group.as_str() {
            "f" => Some(title.clone()),
            "F" => Some(without_extension(&title)),
            "p" => Some(position_txt(position_ms, false)),
            "P" => Some(position_txt(position_ms, true)),
            "n" => Some(format!("{number:04}")),
            "D" => Some(now.date_txt()),
            "T" => Some(now.date_time_txt()),
            "%" => Some("%".to_owned()),
            group if group.starts_with('t') => group
                .chars()
                .nth(1)
                .and_then(|letter| now.time_txt(letter)),
            _ => None,
        };

        match replacement {
            Some(text) => rendered.push_str(&text),
            None => rendered.extend(&chars[specifier.start..specifier.end]),
        }
    }

    rendered.extend(&chars[cursor..]);

    sanitize_filename(&rendered)
}

/// Whether a character cannot be in a file name on every platform
/// (upstream's `_UNSAFE_CHARS_RE` and Windows' own rules).
fn is_unsafe(character: char) -> bool {
    matches!(
        character,
        '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
    ) || character.is_control()
        || character == '\u{7f}'
}

/// Names Windows refuses whatever the extension (upstream
/// `_WINDOWS_RESERVED_NAMES`).
const WINDOWS_RESERVED_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Make a name that can be a file name on every platform.
///
/// The order is upstream's and matters: whitespace runs collapse **before**
/// the unsafe characters (which would take a tab or a line break too), the
/// name is truncated to [`MAX_STEM_LENGTH`] code points before the strip, and
/// a Windows reserved name gets a leading `_`.
pub fn sanitize_filename(name: &str) -> String {
    let mut collapsed = String::with_capacity(name.len());
    let mut in_space = false;
    for character in name.chars() {
        if character.is_whitespace() {
            if !in_space {
                collapsed.push(' ');
                in_space = true;
            }
        } else {
            collapsed.push(character);
            in_space = false;
        }
    }

    let replaced: String = collapsed
        .chars()
        .map(|character| {
            if is_unsafe(character) {
                '_'
            } else {
                character
            }
        })
        .collect();

    let truncated: String = replaced.chars().take(MAX_STEM_LENGTH).collect();
    let stripped = truncated
        .trim()
        .trim_end_matches(|character| character == '.' || character == ' ');

    if stripped.is_empty() {
        return DEFAULT_STEM.to_owned();
    }

    let first_segment = stripped.split('.').next().unwrap_or("");
    if WINDOWS_RESERVED_NAMES.contains(&first_segment.to_uppercase().as_str()) {
        return format!("_{stripped}");
    }

    stripped.to_owned()
}

/// The folder a screenshot is saved in, for the folder setting as stored.
///
/// Empty (or whitespace) means the default, looked up now rather than stored,
/// so it goes where the data folder is on the day.
pub fn screenshots_dir(setting_value: &str, default_base: &Path) -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    screenshots_dir_with(setting_value, default_base, home.as_deref())
}

/// [`screenshots_dir`] with the home folder supplied.
///
/// The `~` expansion is upstream's `Path(value).expanduser()`; the tests pass
/// their own `home` so no test ever reads the user's real one.
pub fn screenshots_dir_with(
    setting_value: &str,
    default_base: &Path,
    home: Option<&Path>,
) -> PathBuf {
    let trimmed = setting_value.trim();

    if trimmed.is_empty() {
        return default_base.join(SCREENSHOTS_DIR_NAME);
    }

    expand_user(trimmed, home)
}

/// Upstream's `expanduser` for the only forms a setting is written in.
///
/// Two forms expand, exactly as the oracle's four folder rows require:
///
/// - `~` alone becomes the home folder, and
/// - `~/…` becomes the home folder joined with the rest.
///
/// **`~someone/…` is deliberately left literal.** Python's
/// `Path.expanduser()` also resolves another user's home by asking the
/// password database (`getpwnam`); this port adds no `libc` call for that,
/// because the only shape the `screenshots/dir` setting takes is the user's
/// own folder. An exotic value therefore stays a path under `~`, which is a
/// visible, harmless divergence rather than a silent one — and
/// `another_users_tilde_stays_literal` pins it.
///
/// A path that is not `~`-prefixed at all is the path as written.
fn expand_user(value: &str, home: Option<&Path>) -> PathBuf {
    if value == "~" {
        if let Some(home) = home {
            return home.to_path_buf();
        }
    }

    if let Some(rest) = value.strip_prefix("~/") {
        if let Some(home) = home {
            return home.join(rest);
        }
    }

    PathBuf::from(value)
}

/// Upstream `_candidate_paths`: the names to try, in order.
///
/// A `%n` template counts `0001` up; a template without it gets the bare stem
/// first and then " (2)", " (3)", … (never " (1)").
pub struct CandidatePaths {
    directory: PathBuf,
    name: ScreenshotName,
    extension: String,
    next: u32,
}

impl Iterator for CandidatePaths {
    type Item = PathBuf;

    fn next(&mut self) -> Option<PathBuf> {
        if self.next > MAX_NAME_TRIES {
            return None;
        }

        let number = self.next;
        self.next += 1;

        let stem = if self.name.has_counter() {
            self.name.stem(number)
        } else if number == 1 {
            self.name.stem(1)
        } else {
            format!("{} ({number})", self.name.stem(1))
        };

        Some(
            self.directory
                .join(format!("{stem}.{}", self.extension)),
        )
    }
}

/// The candidate paths for `name` in `directory`, in the order upstream tries
/// them.
pub fn candidate_paths(
    directory: &Path,
    name: &ScreenshotName,
    extension: &str,
) -> CandidatePaths {
    CandidatePaths {
        directory: directory.to_path_buf(),
        name: name.clone(),
        extension: extension.to_owned(),
        next: 1,
    }
}

/// Make an empty file under a name not taken yet, and return its path.
///
/// The name is taken by **creating** the file (`O_CREAT | O_EXCL`), not by
/// looking for it, so two screenshots saved at once can never settle on the
/// same one.
pub fn reserve_path(
    directory: &Path,
    name: &ScreenshotName,
    extension: &str,
) -> Result<PathBuf, SnapshotError> {
    for path in candidate_paths(directory, name, extension) {
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(_file) => return Ok(path),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(SnapshotError::io(&path, error));
            }
        }
    }

    Err(SnapshotError::NoFreeName {
        stem: name.stem(1),
        directory: directory.display().to_string(),
    })
}

/// What `save_screenshot` was asked for: the folder, the name, the format and
/// the view the frame is cut to.
#[derive(Debug, Clone, PartialEq)]
pub struct SaveRequest {
    /// The folder the screenshot goes in (created if missing).
    pub directory: PathBuf,
    /// The name to reserve.
    pub name: ScreenshotName,
    /// PNG or JPEG.
    pub format: ScreenshotFormat,
    /// The JPEG quality (`screenshots/jpg_quality`), clamped to 1..=100.
    pub jpg_quality: i64,
    /// How the frame is on show, or `None` for the frame as it is.
    pub view: Option<super::cut::ScreenshotView>,
}

/// A saved screenshot: the path, and the size of what was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedScreenshot {
    /// The absolute path of the new file.
    pub path: PathBuf,
    /// The written image's width in pixels.
    pub width: u32,
    /// The written image's height in pixels.
    pub height: u32,
    /// The written format.
    pub format: ScreenshotFormat,
}

/// Save a captured frame in the folder, as the format asked for.
///
/// The folder is created first, then a name is reserved atomically, then the
/// encoded bytes are written. A failure after the reservation unlinks the
/// empty placeholder, so a failed screenshot leaves no file behind
/// (upstream's `try/except: path.unlink(missing_ok=True); raise`).
pub fn save_screenshot(
    frame: &CapturedFrame,
    request: &SaveRequest,
) -> Result<SavedScreenshot, SnapshotError> {
    save_screenshot_with(frame, request, encode::write_frame_file)
}

/// [`save_screenshot`] with the writer injected, so a failing write can be
/// proved to clean up after itself.
pub fn save_screenshot_with<F>(
    frame: &CapturedFrame,
    request: &SaveRequest,
    write: F,
) -> Result<SavedScreenshot, SnapshotError>
where
    F: FnOnce(&Path, &CapturedFrame, ScreenshotFormat, i64) -> Result<(), SnapshotError>,
{
    fs::create_dir_all(&request.directory).map_err(|error| {
        SnapshotError::Io {
            path: request.directory.display().to_string(),
            message: error.to_string(),
        }
    })?;

    let path = reserve_path(
        &request.directory,
        &request.name,
        request.format.extension(),
    )?;

    let shown = encode::apply_view(frame, request.view.as_ref());

    if let Err(error) = write(&path, &shown, request.format, request.jpg_quality) {
        // The reservation left an empty file; a failed screenshot leaves
        // nothing, exactly as upstream's cleanup does.
        let _ = fs::remove_file(&path);
        return Err(error);
    }

    Ok(SavedScreenshot {
        path,
        width: shown.width,
        height: shown.height,
        format: request.format,
    })
}

/// A file name as an `OsString`, for the Finder argv (paths are never
/// re-quoted or joined into one string).
pub fn path_argument(path: &Path) -> OsString {
    path.as_os_str().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> LocalDateTime {
        LocalDateTime {
            year: 2026,
            month: 9,
            day: 24,
            hour: 13,
            minute: 5,
            second: 9,
        }
    }

    #[test]
    fn the_upstream_hard_sanity_names_render() {
        // The four assertions `generate.py` makes before it records anything.
        assert_eq!(
            render_filename("%f", "clip.mkv", 3_723_456, now(), 1),
            "clip.mkv"
        );
        assert_eq!(
            render_filename("%F_%P", "clip.mkv", 3_723_456, now(), 1),
            "clip_01-02-03.456"
        );
        assert_eq!(render_filename("shot%n", "", 0, now(), 42), "shot0042");
        assert_eq!(
            render_filename("%f", "https://example.com/live?id=1", 0, now(), 1),
            "https___example.com_live_id=1"
        );
        assert_eq!(position_txt(36_000_001, true), "10-00-00.001");
    }

    #[test]
    fn a_percent_at_the_end_is_left_and_a_double_percent_collapses() {
        assert_eq!(unknown_specifiers("%"), vec!["%".to_owned()]);
        assert_eq!(render_filename("%", "x", 0, now(), 1), "%");
        assert_eq!(render_filename("%%%", "x", 0, now(), 1), "%%");
        assert_eq!(render_filename("100%%", "x", 0, now(), 1), "100%");
    }

    #[test]
    fn long_titles_are_cut_by_code_point_not_byte() {
        let title = "🎬".repeat(120);
        assert_eq!(
            render_filename("%f", &title, 0, now(), 1)
                .chars()
                .count(),
            MAX_TITLE_LENGTH
        );
    }

    #[test]
    fn a_title_that_looks_like_a_file_name_loses_its_extension() {
        assert_eq!(without_extension("clip.mkv"), "clip");
        assert_eq!(without_extension("Part.2 of 3"), "Part.2 of 3");
        assert_eq!(without_extension("clip."), "clip.");
        assert_eq!(without_extension("NUL.tar.gz"), "NUL.tar");
        assert_eq!(without_extension("a.b.c.d.e.f"), "a.b.c.d.e");
    }

    #[test]
    fn sanitization_follows_upstreams_order() {
        assert_eq!(
            sanitize_filename("  leading and   double\ttab\nnewline  "),
            "leading and double tab newline"
        );
        assert_eq!(sanitize_filename("a/b:c"), "a_b_c");
        assert_eq!(sanitize_filename("..."), DEFAULT_STEM);
        assert_eq!(sanitize_filename("   "), DEFAULT_STEM);
        assert_eq!(sanitize_filename("con.txt"), "_con.txt");
        assert_eq!(sanitize_filename("AUX"), "_AUX");
        assert_eq!(sanitize_filename("console"), "console");
        // Truncation is by code point, to MAX_STEM_LENGTH.
        assert_eq!(
            sanitize_filename(&"y".repeat(400)).chars().count(),
            MAX_STEM_LENGTH
        );
    }

    #[test]
    fn screenshots_dir_defaults_and_expands() {
        let base = Path::new("/mock/appdata");
        assert_eq!(
            screenshots_dir_with("", base, None),
            PathBuf::from("/mock/appdata/screenshots")
        );
        assert_eq!(
            screenshots_dir_with("   ", base, None),
            PathBuf::from("/mock/appdata/screenshots")
        );
        assert_eq!(
            screenshots_dir_with(" /shots ", base, None),
            PathBuf::from("/shots")
        );
        assert_eq!(
            screenshots_dir_with("~/Shots", base, Some(Path::new("/home/me"))),
            PathBuf::from("/home/me/Shots")
        );
    }

    #[test]
    fn another_users_tilde_stays_literal() {
        // Documented divergence from Python's `Path.expanduser()`, which would
        // ask `getpwnam` for another user's home. No `libc` lookup is added:
        // the setting is the user's own folder, and a literal path is visible.
        let base = Path::new("/mock/appdata");
        assert_eq!(
            screenshots_dir_with("~someone/Shots", base, Some(Path::new("/home/me"))),
            PathBuf::from("~someone/Shots")
        );
        assert_eq!(
            screenshots_dir_with("~", base, Some(Path::new("/home/me"))),
            PathBuf::from("/home/me")
        );
    }

    #[test]
    fn the_counter_template_has_no_suffix_and_the_plain_one_starts_at_two() {
        let name = ScreenshotName {
            template: "shot".to_owned(),
            title: "clip.mkv".to_owned(),
            position_ms: 0,
            now: now(),
        };
        let first_five: Vec<String> = candidate_paths(Path::new("/out"), &name, "png")
            .take(5)
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            first_five,
            ["shot.png", "shot (2).png", "shot (3).png", "shot (4).png", "shot (5).png"]
        );

        let counted = ScreenshotName {
            template: "shot%n".to_owned(),
            ..name
        };
        let first_three: Vec<String> = candidate_paths(Path::new("/out"), &counted, "png")
            .take(3)
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(first_three, ["shot0001.png", "shot0002.png", "shot0003.png"]);
    }

    #[test]
    fn the_local_clock_fields_round_trip() {
        // 2026-09-24T13:05:09Z is 1790255109 seconds after the epoch.
        let date = LocalDateTime::from_unix_seconds(1_790_255_109);
        assert_eq!(date.year, 2026);
        assert_eq!(date.month, 9);
        assert_eq!(date.day, 24);
        assert_eq!(date.hour, 13);
        assert_eq!(date.minute, 5);
        assert_eq!(date.second, 9);
        assert_eq!(date.date_txt(), "2026-09-24");
        assert_eq!(date.date_time_txt(), "2026-09-24_13-05-09");
        assert_eq!(date.time_txt('y'), Some("26".to_owned()));
        assert_eq!(date.time_txt('Q'), None);
    }

    #[test]
    fn every_format_round_trips_its_settings_value() {
        for format in SCREENSHOT_FORMATS {
            assert_eq!(ScreenshotFormat::parse(format.as_str()), Some(format));
            assert_eq!(format.as_str(), format.extension());
        }
        assert_eq!(ScreenshotFormat::parse("webp"), None);
    }

    #[test]
    fn a_reserved_name_is_taken_by_creating_it() {
        let holder = tempfile::tempdir().expect("a temp dir");
        let directory = holder.path().to_path_buf();
        let name = ScreenshotName {
            template: "shot".to_owned(),
            title: "clip.mkv".to_owned(),
            position_ms: 0,
            now: now(),
        };

        let first = reserve_path(&directory, &name, "png").expect("first");
        fs::write(&first, b"first-payload").expect("write");
        let second = reserve_path(&directory, &name, "png").expect("second");

        assert_eq!(first.file_name().unwrap(), "shot.png");
        assert_eq!(second.file_name().unwrap(), "shot (2).png");
        assert_eq!(fs::read(&first).expect("read"), b"first-payload");
        assert_eq!(fs::read(&second).expect("read"), b"");
    }
}
