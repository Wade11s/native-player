//! The time labels of the timestamps, menus and the manager (P2.5, issue #20).
//!
//! A verbatim port of `gridplayer/utils/time_txt.py` at upstream commit
//! `0d395209d6a59a98c64019ab0fbe92d147602f83` (GPL-3.0-or-later,
//! vzhd1701/gridplayer). These functions take no translation, so every one of
//! them is pure and oracle-tested (`tests/fixtures/seek_bookmark/`, 398 cases).
//!
//! Two of them are worth reading twice, because they look like bugs:
//!
//! - [`get_time_txt`]'s `strip` **left-strips the *formatted* clock**, so an
//!   hour-long layout cut down to `:00:01` for one second — that is upstream's
//!   own output and the oracle's, and a menu column leans on it.
//! - [`timed_title`] puts the time after a **tab**, which is what lines a
//!   menu's times up down its right edge, and doubles `&` so macOS does not
//!   underline the letter after it.

/// Seconds in an hour (`time_txt.HOUR_SECONDS`).
pub const HOUR_SECONDS: i64 = 3_600;

/// Seconds in a day (`time_txt.DAY_SECONDS`).
pub const DAY_SECONDS: i64 = 86_400;

/// How short a video has to be for tenths (`time_txt.SHORT_VIDEO_MS`).
pub const SHORT_VIDEO_MS: i64 = 10_000;

/// `//` for a possibly negative dividend, as Python's `//` floors.
fn floor_div(value: i64, by: i64) -> i64 {
    let quotient = value / by;
    if value % by != 0 && (value < 0) != (by < 0) {
        quotient - 1
    } else {
        quotient
    }
}

/// The seconds a clock is laid out over: `max_seconds` when it is a real
/// bound, else the time itself (`get_time_txt`'s `seconds_cnt`).
fn seconds_count(seconds: i64, max_seconds: Option<i64>) -> i64 {
    match max_seconds {
        Some(max) if max > 0 && max >= seconds => max,
        _ => seconds,
    }
}

/// The clock layout of a time: `H:MM:SS`, `M:SS` or `0:SS`
/// (`_fmt_time`, `time.strftime` over `time.gmtime`).
fn fmt_time(seconds: i64, seconds_cnt: i64) -> String {
    let seconds = seconds.max(0);

    if seconds_cnt >= HOUR_SECONDS {
        return format!(
            "{:02}:{:02}:{:02}",
            (seconds / HOUR_SECONDS) % 24,
            (seconds / 60) % 60,
            seconds % 60
        );
    }

    if seconds_cnt >= 60 {
        return format!("{:02}:{:02}", (seconds / 60) % 60, seconds % 60);
    }

    format!("0:{:02}", seconds % 60)
}

/// A time as a clock: `03:27`, `1:02:03` once the video is an hour long, and
/// `1d 03:46:40` past a day (upstream `get_time_txt`).
///
/// `max_seconds` is the length the label is laid out for; `strip` left-strips
/// the formatted clock's zeros.
pub fn get_time_txt(seconds: i64, max_seconds: Option<i64>, strip: bool) -> String {
    let seconds = seconds.max(0);
    let seconds_cnt = seconds_count(seconds, max_seconds);

    let (days, seconds_cnt) = if seconds >= DAY_SECONDS {
        (seconds / DAY_SECONDS, seconds % DAY_SECONDS)
    } else {
        (0, seconds_cnt)
    };

    let mut clock = fmt_time(seconds, seconds_cnt);

    if strip && seconds_cnt >= 60 {
        clock = clock.trim_start_matches('0').to_owned();
    }

    if days != 0 {
        return format!("{days}d {clock}");
    }

    clock
}

/// A chapter's or a bookmark's name, with where it is where a shortcut would
/// go: `Intro\t0:10` (upstream `timed_title`).
///
/// Past the tab is the shortcut column, which lines the times up down the right
/// of a menu. An ampersand is doubled so it shows as one instead of
/// underlining the letter after it.
pub fn timed_title(name: &str, start_ms: i64, length_ms: i64) -> String {
    let start_txt = get_time_txt(
        floor_div(start_ms, 1000),
        Some(floor_div(length_ms, 1000)),
        false,
    );

    format!("{}\t{}", name.replace('&', "&&"), start_txt)
}

/// A time to the millisecond, laid out as [`get_time_txt`] lays out the
/// seconds: `03:27.412`, or `3:27.412` stripped; to the tenth with `digits` 1
/// (upstream `ms_time_txt`).
pub fn ms_time_txt(time_ms: i64, length_ms: Option<i64>, strip: bool, digits: u32) -> String {
    let time_ms = time_ms.max(0);
    let length_s = length_ms.map(|length| floor_div(length, 1000));

    let whole_txt = get_time_txt(floor_div(time_ms, 1000), length_s, strip);
    let divisor = 10_i64.pow(3 - digits);
    let part = (time_ms % 1000) / divisor;

    format!("{whole_txt}.{part:0width$}", width = digits as usize)
}

/// Whether a video is short enough to show tenths (upstream
/// `is_short_video`).
pub fn is_short_video(length_ms: i64) -> bool {
    length_ms > 0 && length_ms < SHORT_VIDEO_MS
}

/// A time to the tenth of a second, for a short video: `00:03.4` (upstream
/// `tenths_time_txt`).
pub fn tenths_time_txt(time_ms: i64, length_ms: Option<i64>) -> String {
    ms_time_txt(time_ms, length_ms, false, 1)
}

/// A time the way a video's description lists one: `3:27`, or `1:02:03` in a
/// video an hour long, in whole seconds; or precisely, to the millisecond
/// (upstream `timestamp_txt`).
pub fn timestamp_txt(time_ms: i64, length_ms: i64, is_precise: bool) -> String {
    // Python's `divmod`, which floors: a negative time (a sync offset, a
    // misreported position) is laid out the way upstream lays it out, hours
    // and all.
    let whole_seconds = floor_div(time_ms, 1000);
    let quarters = floor_div(whole_seconds, HOUR_SECONDS);
    let hours = quarters;
    let rest = whole_seconds - quarters * HOUR_SECONDS;
    let minutes_of_hour = floor_div(rest, 60);
    let minutes = minutes_of_hour;
    let seconds = rest - minutes_of_hour * 60;

    let time_txt = if hours != 0 || length_ms >= HOUR_SECONDS * 1000 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    };

    if is_precise {
        return format!("{time_txt}.{:03}", time_ms - whole_seconds * 1000);
    }

    time_txt
}

/// An offset as it reads, signed, since which way it goes is the point:
/// `+0:03`, `-1:00`, `+0:00.100` (upstream `offset_txt`).
pub fn offset_txt(offset_ms: i64) -> String {
    if offset_ms == 0 {
        return "0:00".to_owned();
    }

    let sign = if offset_ms > 0 { "+" } else { "-" };
    let whole_ms = offset_ms.abs();

    let mut text = timestamp_txt(whole_ms, 0, whole_ms % 1000 != 0);
    if text.starts_with('-') {
        // `abs` of `i64::MIN` cannot be negative here, but the text is rebuilt
        // anyway so the sign is never doubled.
        text = text.trim_start_matches('-').to_owned();
    }

    format!("{sign}{text}")
}

/// A time typed the way the times are shown, in ms: `1:02:03`, `03:27.4`, or
/// plain seconds, `45`; `None` for anything else (upstream `parse_time_txt`).
///
/// A minute or a second past a larger unit is under 60 of it, as on a clock;
/// seconds alone can run on.
pub fn parse_time_txt(text: &str) -> Option<i64> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }

    // The fraction, if any: a `.` or `,` with digits after it, to the end.
    let (whole, fraction) = match text.rfind(['.', ',']) {
        Some(index) => {
            let fraction = &text[index + 1..];
            if fraction.is_empty() || !fraction.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            (&text[..index], Some(fraction))
        }
        None => (text, None),
    };

    let parts: Vec<&str> = whole.split(':').collect();
    if parts.len() > 3 {
        return None;
    }

    let mut units = Vec::with_capacity(parts.len());
    for part in &parts {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        // Python's `int()` takes any length; a value past i64 is no time.
        units.push(part.parse::<i64>().ok()?);
    }

    if units[1..].iter().any(|unit| *unit >= 60) {
        return None;
    }

    let mut seconds: i64 = 0;
    for unit in units {
        seconds = seconds.checked_mul(60)?.checked_add(unit)?;
    }

    let fraction_txt = fraction.unwrap_or("0");
    let mut padded = fraction_txt.to_owned();
    while padded.len() < 3 {
        padded.push('0');
    }
    let fraction_ms: i64 = padded[..3].parse().ok()?;

    seconds.checked_mul(1000)?.checked_add(fraction_ms)
}

/// An offset typed the way [`offset_txt`] shows one, in ms: `+0:03`,
/// `-1:00.5`, or `3` for `+0:03` (upstream `parse_offset_txt`).
pub fn parse_offset_txt(text: &str) -> Option<i64> {
    let text = text.trim();
    let mut rest = text;
    let sign = match rest.chars().next() {
        Some('-') | Some('\u{2212}') => {
            rest = &rest[rest.chars().next().map_or(0, char::len_utf8)..];
            -1
        }
        Some('+') => {
            rest = &rest[1..];
            1
        }
        _ => 1,
    };

    parse_time_txt(rest).map(|time_ms| sign * time_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_strips_only_the_formatted_zeros() {
        // The oracle's own oddity: an hour layout cut down for one second is
        // `:00:01` once stripped.
        assert_eq!(get_time_txt(1, Some(3_600), true), ":00:01");
        assert_eq!(get_time_txt(1, None, false), "0:01");
        assert_eq!(get_time_txt(3_661, None, false), "01:01:01");
        assert_eq!(get_time_txt(90_061, None, true), "1d 1:01:01");
    }

    #[test]
    fn a_typed_time_takes_a_colon_and_a_comma() {
        assert_eq!(parse_time_txt("0:00"), Some(0));
        assert_eq!(parse_time_txt("1:02:03"), Some(3_723_000));
        assert_eq!(parse_time_txt("03:27,4"), Some(207_400));
        assert_eq!(parse_time_txt(" 45 "), Some(45_000));
        assert_eq!(parse_time_txt("1:99"), None);
        assert_eq!(parse_time_txt("bad line"), None);
        assert_eq!(parse_time_txt("1:02:03.4567"), Some(3_723_456));
    }

    #[test]
    fn an_offset_keeps_its_sign_and_only_shows_milliseconds_when_there_are_some() {
        assert_eq!(offset_txt(0), "0:00");
        assert_eq!(offset_txt(3_000), "+0:03");
        assert_eq!(offset_txt(-60_500), "-1:00.500");
        assert_eq!(parse_offset_txt("+0:03"), Some(3_000));
        assert_eq!(parse_offset_txt("\u{2212}1:00.5"), Some(-60_500));
        assert_eq!(parse_offset_txt("3"), Some(3_000));
        assert_eq!(parse_offset_txt(""), None);
    }

    #[test]
    fn a_menu_title_puts_the_time_after_a_tab_and_doubles_an_ampersand() {
        assert_eq!(timed_title("Rock & Roll", 65_000, 120_000), "Rock && Roll\t01:05");
        assert_eq!(timed_title("Chapter 1", 65_000, 0), "Chapter 1\t01:05");
    }

    #[test]
    fn a_timestamp_is_laid_out_for_the_length_it_is_in() {
        assert_eq!(timestamp_txt(207_400, 120_000, false), "3:27");
        assert_eq!(timestamp_txt(207_400, 120_000, true), "3:27.400");
        assert_eq!(timestamp_txt(3_723_000, 3_600_000, false), "1:02:03");
        assert_eq!(timestamp_txt(0, 0, false), "0:00");
    }
}
