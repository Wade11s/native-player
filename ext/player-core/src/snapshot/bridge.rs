//! `Snapshot`, the `#[module]` TSX imports from `player-core` for issue #21.
//!
//! The split follows the issue's threading rule: the **capture** (mpv command,
//! pixel copy, encode, file write) happens only in Rust, on a worker thread,
//! and never crosses to TSX as pixels; TSX gets the pure naming rules plus the
//! two platform intents it must show feedback for:
//!
//! - **pure** — `renderFilename`, `screenshotsDir`, `unknownSpecifiers`,
//!   `hasCounter`, `positionTxt`, `defaults`, `constants`. No I/O, no clock
//!   (the caller passes `now`), so `nsh test` can call them directly and
//!   compare them with the TypeScript controller's own copies.
//! - **platform intents** — `writeClipboardFile` (a PNG file onto the general
//!   pasteboard), `revealInFinder`, `openFolder`. Production only: a test
//!   never calls them (the owner's rule against touching the user's clipboard
//!   or launching Finder), and each answers a JSON envelope instead of
//!   throwing.
//!
//! Answers are JSON strings (`{"ok": true, …}` / `{"ok": false, "error": …}`),
//! the same convention as `SettingsStore` and `PlaylistSettings`, so the shell
//! can show a toast and keep going.

use nsh_core::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};

use super::capture::{CAPTURE_BUDGET, SCREENSHOT_MODE_VIDEO};
use super::finder::{OpenCommandLauncher, open_folder, reveal_in_finder};
use super::naming::{
    DEFAULT_STEM, LocalDateTime, MAX_EXTENSION_LENGTH, MAX_NAME_TRIES, MAX_STEM_LENGTH,
    MAX_TITLE_LENGTH, SCREENSHOTS_DIR_NAME, SCREENSHOT_FORMATS, ScreenshotDefaults,
    ScreenshotFormat, has_counter, position_txt, render_filename, screenshots_dir,
    unknown_specifiers,
};
use super::pixels::{FORMAT_BGR0, FORMAT_BGRA, FORMAT_RGB0, FORMAT_RGBA};

#[cfg(target_os = "macos")]
use super::pasteboard_macos::write_png_to_general_pasteboard;

/// A failure envelope: never an exception across the bridge.
fn failure(error: impl Into<String>) -> String {
    json!({ "ok": false, "error": error.into() }).to_string()
}

/// A success envelope.
fn success(value: Value) -> String {
    json!({ "ok": true, "value": value }).to_string()
}

/// The `now` fields of a filename request: either explicit local-time fields
/// (what TSX passes) or Unix seconds (what a Rust caller has).
#[derive(Debug, Clone, Deserialize)]
struct NowFields {
    #[serde(default)]
    year: Option<i64>,
    #[serde(default)]
    month: Option<u32>,
    #[serde(default)]
    day: Option<u32>,
    #[serde(default)]
    hour: Option<u32>,
    #[serde(default)]
    minute: Option<u32>,
    #[serde(default)]
    second: Option<u32>,
    #[serde(default)]
    unix_seconds: Option<i64>,
}

impl NowFields {
    fn to_datetime(&self) -> LocalDateTime {
        if let Some(seconds) = self.unix_seconds {
            return LocalDateTime::from_unix_seconds(seconds);
        }

        LocalDateTime {
            year: self.year.unwrap_or(1970),
            month: self.month.unwrap_or(1),
            day: self.day.unwrap_or(1),
            hour: self.hour.unwrap_or(0),
            minute: self.minute.unwrap_or(0),
            second: self.second.unwrap_or(0),
        }
    }
}

/// One `renderFilename` request: the values a template is filled from.
#[derive(Debug, Clone, Deserialize)]
struct FilenameRequest {
    template: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    position_ms: i64,
    #[serde(default = "default_number")]
    number: u32,
    now: NowFields,
}

fn default_number() -> u32 {
    1
}

/// The TSX-facing module.
#[module]
pub struct Snapshot;

#[module]
impl Snapshot {
    /// The file name (without extension) a template gives for a frame, as
    /// JSON: `{"ok": true, "value": "clip_01-02-03.456"}`.
    ///
    /// The request is `{template, title, position_ms, number, now}` with
    /// `now` carrying `year, month, day, hour, minute, second` (or
    /// `unix_seconds`).
    pub fn render_filename(request: String) -> String {
        let request: FilenameRequest = match serde_json::from_str(&request) {
            Ok(request) => request,
            Err(error) => return failure(format!("the request is not valid JSON: {error}")),
        };

        let stem = render_filename(
            &request.template,
            &request.title,
            request.position_ms,
            request.now.to_datetime(),
            request.number,
        );

        success(Value::String(stem))
    }

    /// The folder a screenshot goes in, for the `screenshots/dir` setting and
    /// the data folder to fall back on: `{"ok": true, "value": "…/screenshots"}`.
    pub fn screenshots_dir(setting_value: String, default_base: String) -> String {
        if default_base.is_empty() {
            return failure("the data folder is empty");
        }

        let path = screenshots_dir(&setting_value, std::path::Path::new(&default_base));
        success(Value::String(path.display().to_string()))
    }

    /// The specifiers a template leaves unfilled, as written (`["%x", "%tQ"]`).
    pub fn unknown_specifiers(template: String) -> Vec<String> {
        unknown_specifiers(&template)
    }

    /// Whether a template counts with `%n`.
    pub fn has_counter(template: String) -> bool {
        has_counter(&template)
    }

    /// A position as a filename spells it: `01-02-03.456` (`with_ms`) or
    /// `01-02-03`.
    pub fn position_txt(position_ms: i64, with_ms: bool) -> String {
        position_txt(position_ms, with_ms)
    }

    /// The settings defaults, as JSON.
    pub fn defaults() -> String {
        json!({
            "dir": ScreenshotDefaults::DIR,
            "filenameTemplate": ScreenshotDefaults::FILENAME_TEMPLATE,
            "format": ScreenshotDefaults::FORMAT,
            "jpgQuality": ScreenshotDefaults::JPG_QUALITY,
        })
        .to_string()
    }

    /// The rules the filename and collision behaviour are made of, as JSON
    /// (the TS side asserts against the same numbers, never against guesses).
    pub fn constants() -> String {
        json!({
            "screenshotsDirName": SCREENSHOTS_DIR_NAME,
            "defaultStem": DEFAULT_STEM,
            "maxExtensionLength": MAX_EXTENSION_LENGTH,
            "maxStemLength": MAX_STEM_LENGTH,
            "maxTitleLength": MAX_TITLE_LENGTH,
            "maxNameTries": MAX_NAME_TRIES,
            "formats": SCREENSHOT_FORMATS
                .iter()
                .map(|format| format.as_str())
                .collect::<Vec<_>>(),
            "formatExtensions": {
                ScreenshotFormat::Png.as_str(): ScreenshotFormat::Png.extension(),
                ScreenshotFormat::Jpg.as_str(): ScreenshotFormat::Jpg.extension(),
            },
            "pixelFormats": [FORMAT_BGR0, FORMAT_BGRA, FORMAT_RGB0, FORMAT_RGBA],
            "captureMode": SCREENSHOT_MODE_VIDEO,
            "captureBudgetMs": u64::try_from(CAPTURE_BUDGET.as_millis()).unwrap_or(10_000),
        })
        .to_string()
    }

    /// Put the PNG at `path` on the general pasteboard (production; no test
    /// calls this — the private-pasteboard test proves the same code path).
    ///
    /// A JPEG is decoded and re-encoded as PNG first, because the pasteboard
    /// item is `public.png`.
    #[cfg(target_os = "macos")]
    pub fn write_clipboard_file(path: String) -> String {
        let png = match read_png(&path) {
            Ok(png) => png,
            Err(error) => return failure(error),
        };

        match write_png_to_general_pasteboard(&png) {
            Ok(()) => json!({ "ok": true, "bytes": png.len() }).to_string(),
            Err(error) => failure(error),
        }
    }

    /// Show `path` in a Finder window (production; no test calls this).
    pub fn reveal_in_finder(path: String) -> String {
        match reveal_in_finder(&OpenCommandLauncher, std::path::Path::new(&path)) {
            Ok(()) => json!({ "ok": true }).to_string(),
            Err(error) => failure(error),
        }
    }

    /// Open the folder `path` in Finder (production; no test calls this).
    pub fn open_folder(path: String) -> String {
        match open_folder(&OpenCommandLauncher, std::path::Path::new(&path)) {
            Ok(()) => json!({ "ok": true }).to_string(),
            Err(error) => failure(error),
        }
    }
}

/// The PNG bytes of the image at `path` (a JPEG is converted).
#[cfg(target_os = "macos")]
fn read_png(path: &str) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("{path}: {error}"))?;

    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return Ok(bytes);
    }

    let image = image::load_from_memory(&bytes)
        .map_err(|error| format!("{path} is not an image this build reads: {error}"))?;
    let rgba = image.to_rgba8();
    super::encode::encode_png(&super::pixels::CapturedFrame::from_rgba(
        rgba.width(),
        rgba.height(),
        rgba.into_raw(),
    ).map_err(|error| error.to_string())?)
    .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_match_upstreams_settings() {
        let defaults: Value = serde_json::from_str(&Snapshot::defaults()).expect("json");
        assert_eq!(defaults["dir"], "");
        assert_eq!(defaults["filenameTemplate"], "%F_%P");
        assert_eq!(defaults["format"], "png");
        assert_eq!(defaults["jpgQuality"], 90);
    }

    #[test]
    fn the_constants_are_the_upstream_numbers() {
        let constants: Value = serde_json::from_str(&Snapshot::constants()).expect("json");
        assert_eq!(constants["screenshotsDirName"], "screenshots");
        assert_eq!(constants["defaultStem"], "screenshot");
        assert_eq!(constants["maxExtensionLength"], 5);
        assert_eq!(constants["maxStemLength"], 150);
        assert_eq!(constants["maxTitleLength"], 100);
        assert_eq!(constants["maxNameTries"], 100_000);
        assert_eq!(constants["formats"], json!(["png", "jpg"]));
        assert_eq!(constants["formatExtensions"]["jpg"], "jpg");
        assert_eq!(constants["captureMode"], "video");
        assert_eq!(constants["pixelFormats"][0], "bgr0");
    }

    #[test]
    fn render_filename_fills_a_template_from_its_request() {
        let request = json!({
            "template": "%F_%P",
            "title": "clip.mkv",
            "position_ms": 3_723_456,
            "number": 1,
            "now": { "year": 2026, "month": 9, "day": 24, "hour": 13, "minute": 5, "second": 9 },
        })
        .to_string();

        let answer: Value =
            serde_json::from_str(&Snapshot::render_filename(request)).expect("json");
        assert_eq!(answer["ok"], true);
        assert_eq!(answer["value"], "clip_01-02-03.456");
    }

    #[test]
    fn a_malformed_request_is_a_failure_envelope() {
        let answer: Value =
            serde_json::from_str(&Snapshot::render_filename("{".to_owned())).expect("json");
        assert_eq!(answer["ok"], false);
        assert!(answer["error"].as_str().is_some_and(|error| !error.is_empty()));
    }

    #[test]
    fn the_screenshots_dir_answers_the_default_and_a_setting() {
        let answer: Value = serde_json::from_str(&Snapshot::screenshots_dir(
            "  ".to_owned(),
            "/mock/appdata".to_owned(),
        ))
        .expect("json");
        assert_eq!(answer["value"], "/mock/appdata/screenshots");

        let answer: Value = serde_json::from_str(&Snapshot::screenshots_dir(
            "/shots".to_owned(),
            "/mock/appdata".to_owned(),
        ))
        .expect("json");
        assert_eq!(answer["value"], "/shots");
    }

    #[test]
    fn the_pure_helpers_answer_their_parts() {
        assert_eq!(
            Snapshot::unknown_specifiers("a%xb%tQc".to_owned()),
            vec!["%x".to_owned(), "%tQ".to_owned()]
        );
        assert!(Snapshot::has_counter("shot%n".to_owned()));
        assert!(!Snapshot::has_counter("shot".to_owned()));
        assert_eq!(Snapshot::position_txt(3_723_456, true), "01-02-03.456");
        assert_eq!(Snapshot::position_txt(3_723_456, false), "01-02-03");
    }
}
