//! Time text (P1.6, issue #12): a port of upstream
//! `gridplayer/utils/time_txt.py:8-31` (`get_time_txt`) and `121-137`
//! (`timestamp_txt`), the two the cell overlay prints.
//!
//! The rule that matters is the hour: seconds are laid out `M:SS` unless the
//! *longer* of the position and the length reaches an hour, in which case both
//! are `H:MM:SS` — so a 2-minute position in a 90-minute film does not jump
//! between formats as it plays. Under a minute it is `0:SS`.

/// One hour in seconds (`time_txt.py:4`).
pub const HOUR_SECONDS: i64 = 3_600;

/// Upstream `get_time_txt(seconds, max_seconds, strip)`: a position, laid out
/// against the video's length.
///
/// - negative positions read `0:00` (`time_txt.py:11`);
/// - `max_seconds` smaller than the position is ignored (`13-14`);
/// - `H:MM:SS` when the longer of the two is an hour or more, `M:SS` when it
///   is a minute or more, `0:SS` under a minute (`_fmt_time`, `140-146`);
/// - `strip` drops leading zeros of the minutes (`25-26`), which upstream
///   uses for a timed title, not for the overlay.
pub fn get_time_txt(seconds: i64, max_seconds: Option<i64>, strip: bool) -> String {
    let seconds = seconds.max(0);

    let max_seconds = match max_seconds {
        Some(max) if max < seconds => None,
        other => other,
    };

    let seconds_cnt = max_seconds.unwrap_or(seconds);

    // Days are named and the day's own remainder shown. (Upstream's branch
    // formats the whole span against the remainder's length, which only
    // differs past a day — a length no cell overlay shows; the golden cases
    // do not cover it.)
    let (days, clock) = if seconds >= DAY_SECONDS {
        (
            seconds / DAY_SECONDS,
            format_clock(seconds % DAY_SECONDS, DAY_SECONDS),
        )
    } else {
        (0, format_clock(seconds, seconds_cnt))
    };

    let clock = if strip && seconds_cnt >= 60 {
        clock.trim_start_matches('0').to_owned()
    } else {
        clock
    };

    if days > 0 {
        format!("{days}d {clock}")
    } else {
        clock
    }
}

/// One day in seconds (`time_txt.py:5`).
pub const DAY_SECONDS: i64 = HOUR_SECONDS * 24;

/// Upstream `_fmt_time` (`time_txt.py:140-146`): the clock, from the longer
/// of the two lengths.
fn format_clock(seconds: i64, seconds_cnt: i64) -> String {
    if seconds_cnt >= HOUR_SECONDS {
        let hours = seconds / HOUR_SECONDS;
        let minutes = seconds % HOUR_SECONDS / 60;
        let rest = seconds % 60;
        format!("{hours:02}:{minutes:02}:{rest:02}")
    } else if seconds_cnt >= 60 {
        let minutes = seconds / 60;
        let rest = seconds % 60;
        format!("{minutes:02}:{rest:02}")
    } else {
        format!("0:{:02}", seconds % 60)
    }
}

/// Upstream `timestamp_txt(time_ms, length_ms, is_precise)`
/// (`time_txt.py:121-137`): a time a video's description lists, `M:SS` or
/// `H:MM:SS` by the *length*, to the millisecond when `is_precise`.
pub fn timestamp_txt(time_ms: i64, length_ms: i64, is_precise: bool) -> String {
    let whole_seconds = time_ms.max(0) / 1000;
    let hours = whole_seconds / HOUR_SECONDS;
    let minutes = whole_seconds % HOUR_SECONDS / 60;
    let seconds = whole_seconds % 60;

    let text = if hours > 0 || length_ms >= HOUR_SECONDS * 1000 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    };

    if is_precise {
        format!("{text}.{:03}", time_ms.max(0) % 1000)
    } else {
        text
    }
}

/// What the overlay's time part reads: `current / duration`, both laid out
/// against the duration (`video_overlay.py` `_sync_progress_label`).
pub fn progress_txt(position_ms: i64, length_ms: i64) -> String {
    if length_ms <= 0 {
        return get_time_txt(position_ms / 1000, None, false);
    }

    format!(
        "{} / {}",
        get_time_txt(position_ms / 1000, Some(length_ms / 1000), false),
        get_time_txt(length_ms / 1000, None, false)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_videos_read_minutes_and_seconds() {
        // Under a minute upstream writes `0:SS`, not `00:SS`.
        assert_eq!(get_time_txt(0, None, false), "0:00");
        assert_eq!(get_time_txt(9, None, false), "0:09");
        assert_eq!(get_time_txt(61, None, false), "01:01");
        assert_eq!(get_time_txt(3_599, None, false), "59:59");
    }

    #[test]
    fn an_hour_long_video_keeps_the_hours_everywhere() {
        // A 2-minute position in a 90-minute film is `0:02:00`, not `02:00`.
        assert_eq!(get_time_txt(120, Some(5_400), false), "00:02:00");
        assert_eq!(get_time_txt(5_400, Some(5_400), false), "01:30:00");
        // The same position with no length to compare against is minutes.
        assert_eq!(get_time_txt(120, None, false), "02:00");
    }

    #[test]
    fn under_a_minute_reads_zero_colon_seconds() {
        assert_eq!(get_time_txt(5, Some(30), false), "0:05");
    }

    #[test]
    fn a_negative_position_reads_zero() {
        assert_eq!(get_time_txt(-5, None, false), "0:00");
    }

    #[test]
    fn a_shorter_maximum_is_ignored() {
        assert_eq!(get_time_txt(120, Some(30), false), "02:00");
    }

    #[test]
    fn days_are_named() {
        assert_eq!(get_time_txt(DAY_SECONDS + 60, None, false), "1d 00:01:00");
        assert_eq!(get_time_txt(2 * DAY_SECONDS + 3_723, None, false), "2d 01:02:03");
    }

    #[test]
    fn strip_drops_leading_zeros_of_the_minutes() {
        assert_eq!(get_time_txt(65, None, true), "1:05");
        assert_eq!(get_time_txt(5, None, true), "0:05");
    }

    #[test]
    fn timestamps_follow_the_length() {
        assert_eq!(timestamp_txt(207_000, 600_000, false), "3:27");
        assert_eq!(timestamp_txt(207_000, 3_600_000, false), "0:03:27");
        assert_eq!(timestamp_txt(207_400, 600_000, true), "3:27.400");
    }

    #[test]
    fn progress_reads_current_over_duration() {
        assert_eq!(progress_txt(0, 0), "0:00");
        assert_eq!(progress_txt(0, 60_000), "00:00 / 01:00");
        assert_eq!(progress_txt(30_000, 60_000), "00:30 / 01:00");
        assert_eq!(progress_txt(3_600_000, 5_400_000), "01:00:00 / 01:30:00");
    }
}
