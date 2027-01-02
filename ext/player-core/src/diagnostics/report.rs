//! The report the Checkup screen copies and puts in a support bundle (P3.6,
//! issue #30).
//!
//! One formatter builds it — [`super::checkup::report_text`], the oracle-proved
//! port of upstream's `report_text` — so the text on the clipboard, the text in
//! `report.txt` inside a bundle and the rows on screen cannot disagree. This
//! module adds only what a live run needs around that formatter:
//!
//! - **the clock**: upstream prints the local wall clock
//!   (`datetime.now(tz=UTC).astimezone().strftime("%Y-%m-%d %H:%M")`), so
//!   [`local_minutes`] reads the local offset from the C library. A fixed
//!   instant is a pure value, which is what the oracle replay passes.
//! - **the rows from the shell**: the TSX controller owns the run (it is the
//!   one with a reactive list), so the bridge hands it a JSON array of
//!   `[title, result|null]` pairs and gets the report back.
//! - **the pasteboard**: a helper that takes the `NSPasteboard` it is given.
//!   Production passes the app-wide pasteboard the shell owns; the test passes
//!   a **private, uniquely named** one (`pasteboardWithUniqueName`), so no
//!   automated test ever touches the user's real clipboard. That split is why
//!   the function takes the pasteboard as an argument instead of reaching for
//!   the app-wide one itself.
//!
//! [`checkup::report_text`]: super::checkup::report_text

use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::checkup::{CheckResult, report_text};

/// The report's title: the first line is `"<title> - <timestamp>"`.
pub const REPORT_TITLE: &str = super::probe::REPORT_TITLE;

/// A row as the shell hands it over: the check's title and its answer.
pub type ReportRow = (String, Option<CheckResult>);

/// The local wall clock as `%Y-%m-%d %H:%M` (upstream's report header).
///
/// `localtime_r` is the C library's own conversion, so the report shows the
/// clock in the Dock, not UTC; a machine whose time zone cannot be read falls
/// back to the UTC text rather than failing the export.
pub fn local_minutes(now: SystemTime) -> String {
    #[cfg(unix)]
    {
        let seconds = now
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs())
            .unwrap_or_default();
        let seconds = libc::time_t::try_from(seconds).unwrap_or(0);

        // SAFETY: `localtime_r` fills the `tm` it is given and returns a pointer to
        // it (or NULL); the struct is zeroed and owned by this frame.
        let mut parts: libc::tm = unsafe { std::mem::zeroed() };
        let converted = unsafe { libc::localtime_r(&seconds, &mut parts) };
        if !converted.is_null() {
            return format!(
                "{:04}-{:02}-{:02} {:02}:{:02}",
                parts.tm_year + 1900,
                parts.tm_mon + 1,
                parts.tm_mday,
                parts.tm_hour,
                parts.tm_min
            );
        }
    }

    let utc = super::logging::format_timestamp_utc(now);
    utc.get(0..16).unwrap_or_default().replace('T', " ")
}

/// The whole report at `now`.
pub fn build_report(rows: &[ReportRow], now: SystemTime) -> String {
    report_text(REPORT_TITLE, rows, &local_minutes(now))
}

/// The rows a shell hands over, as JSON.
///
/// Accepts the shape the TSX controller keeps (`[[title, result|null], …]`) and
/// a list of objects (`{"title": …, "result": …}`) for hand-written callers; an
/// unknown status is an error rather than a silently dropped row.
pub fn rows_from_json(json: &str) -> Result<Vec<ReportRow>, String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|error| format!("the rows are not JSON: {error}"))?;
    let Some(entries) = value.as_array() else {
        return Err("the rows must be an array".to_owned());
    };

    let mut rows = Vec::with_capacity(entries.len());
    for entry in entries {
        if let Some(pair) = entry.as_array() {
            if pair.len() != 2 {
                return Err(format!("a row is a (title, result) pair: {entry}"));
            }
            let title = pair[0]
                .as_str()
                .ok_or_else(|| format!("a row without a title: {entry}"))?
                .to_owned();
            rows.push((title, result_from_json(&pair[1])?));
            continue;
        }
        let title = entry
            .get("title")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| format!("a row without a title: {entry}"))?
            .to_owned();
        rows.push((title, result_from_json(&entry["result"])?));
    }
    Ok(rows)
}

/// A `CheckResult` from its JSON form (`null` when it never ran).
fn result_from_json(value: &serde_json::Value) -> Result<Option<CheckResult>, String> {
    if value.is_null() {
        return Ok(None);
    }
    serde_json::from_value(value.clone())
        .map(Some)
        .map_err(|error| format!("a row's result is not a check result: {error}"))
}

/// A summary a bundle or a test writes next to the report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportSummary {
    /// How many rows the report had.
    pub rows: usize,
    /// How many of them ran.
    pub ran: usize,
    /// The one-line verdict (`summary_line`).
    pub summary: String,
}

/// The report and its summary together, as the shell asks for it.
pub fn build_report_with_summary(rows: &[ReportRow], now: SystemTime) -> (String, ReportSummary) {
    let results: Vec<Option<CheckResult>> = rows.iter().map(|(_, result)| result.clone()).collect();
    let summary = ReportSummary {
        rows: rows.len(),
        ran: results.iter().filter(|result| result.is_some()).count(),
        summary: super::checkup::summary_line(&results),
    };
    (build_report(rows, now), summary)
}

// -- the pasteboard ------------------------------------------------------

/// Put `text` on `pasteboard` as `public.utf8-plain-text`, clearing what was
/// there first.
///
/// The pasteboard is an argument on purpose: production passes the app-wide
/// pasteboard from the shell's own copy action, and the test passes a private
/// one (`pasteboardWithUniqueName`), so the same code path is proved without
/// the user's clipboard being read or written. No automated test ever calls
/// this with the app-wide pasteboard.
#[cfg(target_os = "macos")]
pub fn write_text_to_pasteboard(
    pasteboard: &objc2_app_kit::NSPasteboard,
    text: &str,
) -> Result<(), String> {
    use objc2_foundation::NSString;

    pasteboard.clearContents();
    let string = NSString::from_str(text);
    // SAFETY: `NSPasteboardTypeString` is an AppKit constant string valid for
    // the process's lifetime.
    let string_type = unsafe { objc2_app_kit::NSPasteboardTypeString };
    if pasteboard.setString_forType(&string, string_type) {
        Ok(())
    } else {
        Err("the pasteboard refused the text".to_owned())
    }
}

/// The text on `pasteboard`, or `None` when it has none.
#[cfg(target_os = "macos")]
pub fn read_text_from_pasteboard(
    pasteboard: &objc2_app_kit::NSPasteboard,
) -> Option<String> {
    // SAFETY: as above, the AppKit constant string is valid for the process.
    let string_type = unsafe { objc2_app_kit::NSPasteboardTypeString };
    pasteboard
        .stringForType(string_type)
        .map(|string| string.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::checkup::CheckStatus;
    use std::time::Duration;

    fn fixed(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    #[test]
    fn the_local_clock_is_a_report_header_stamp() {
        let text = local_minutes(fixed(1_800_000_000));
        assert_eq!(text.len(), 16, "{text}");
        let (date, time) = text.split_once(' ').expect("a date and a time");
        let date_parts: Vec<&str> = date.split('-').collect();
        assert_eq!(date_parts.len(), 3);
        assert_eq!(date_parts[0].len(), 4);
        assert_eq!(date_parts[1].len(), 2);
        assert_eq!(date_parts[2].len(), 2);
        let time_parts: Vec<&str> = time.split(':').collect();
        assert_eq!(time_parts.len(), 2);
        assert!(time_parts[0].parse::<u32>().expect("hours") < 24);
        assert!(time_parts[1].parse::<u32>().expect("minutes") < 60);
    }

    #[test]
    fn the_report_is_the_row_list_under_the_title_and_the_local_clock() {
        let rows = vec![
            ("App and hardware".to_owned(), Some(CheckResult::passed("0.1.0"))),
            ("libmpv library".to_owned(), None),
        ];
        let report = build_report(&rows, fixed(1_800_000_000));
        let mut lines = report.lines();
        let header = lines.next().expect("a header");
        assert_eq!(
            header,
            format!("{REPORT_TITLE} - {}", local_minutes(fixed(1_800_000_000)))
        );
        assert_eq!(lines.next(), Some(""));
        assert_eq!(lines.next(), Some("[ ok ] App and hardware: 0.1.0"));
        assert_eq!(lines.next(), Some("[ -- ] libmpv library: Not run"));
    }

    #[test]
    fn the_rows_come_back_from_the_shape_the_shell_keeps() {
        let json = r#"[
            ["App and hardware", {"status":"passed","summary":"0.1.0","hint":""}],
            ["libmpv library", null],
            {"title":"Self-check","result":{"status":"warning","summary":"slow","hint":"try again"}}
        ]"#;
        let rows = rows_from_json(json).expect("the rows");
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].0, "App and hardware");
        assert_eq!(rows[0].1.as_ref().map(|r| r.status), Some(CheckStatus::Passed));
        assert_eq!(rows[1].1, None);
        assert_eq!(rows[2].1.as_ref().map(|r| r.hint.clone()), Some("try again".to_owned()));

        assert!(rows_from_json("{\"a\":1}").is_err());
        assert!(rows_from_json(r#"[["only a title"]]"#).is_err());
        assert!(rows_from_json(r#"[["x", {"status":"exploded"}]]"#).is_err());
    }

    #[test]
    fn the_summary_counts_the_rows_that_ran() {
        let rows = vec![
            ("a".to_owned(), Some(CheckResult::passed("fine"))),
            ("b".to_owned(), Some(CheckResult::failed("no"))),
            ("c".to_owned(), None),
        ];
        let (report, summary) = build_report_with_summary(&rows, fixed(1_800_000_000));
        assert_eq!(summary.rows, 3);
        assert_eq!(summary.ran, 2);
        assert_eq!(summary.summary, "1 failed");
        assert!(report.contains("[fail] b: no"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_report_round_trips_through_a_private_pasteboard() {
        // The user's clipboard is never read or written: the pasteboard object
        // here is created for this test and released at the end.
        static PASTEBOARD_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _serial = PASTEBOARD_LOCK.lock().expect("the pasteboard lock");

        let pasteboard = objc2_app_kit::NSPasteboard::pasteboardWithUniqueName();
        let rows = vec![
            ("App and hardware".to_owned(), Some(CheckResult::passed("0.1.0 on macOS"))),
            ("Decode self-check".to_owned(), Some(CheckResult::failed("0 frames"))),
        ];
        let report = build_report(&rows, fixed(1_800_000_000));

        write_text_to_pasteboard(&pasteboard, &report).expect("the pasteboard takes the text");
        let read_back = read_text_from_pasteboard(&pasteboard).expect("the text is there");
        assert_eq!(read_back, report, "a multi-line report round-trips exactly");
        assert!(read_back.contains("[ ok ] App and hardware: 0.1.0 on macOS"));
        assert!(read_back.contains("[fail] Decode self-check: 0 frames"));
        assert!(read_back.contains('\n'));

        // Release this test's own pasteboard object from the pasteboard server.
        // `objc2-app-kit` 0.3.2 does not generate `releaseGlobally`.
        // SAFETY: the selector takes no arguments and the receiver is a live
        // pasteboard this test created.
        unsafe {
            let _: () = objc2::msg_send![&pasteboard, releaseGlobally];
        }
    }
}
