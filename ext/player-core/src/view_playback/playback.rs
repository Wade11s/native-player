//! Playback values the panel shows and sends: the rate, the loop's timecodes,
//! the Go-to box, the zoom ladder and the seek-step labels.
//!
//! Ports of upstream `gridplayer/utils/step_sizes.py`,
//! `gridplayer/utils/time_txt.py` and the two pure helpers in
//! `gridplayer/dialogs/video_parameters_playback.py` (`go_to_of`,
//! `loop_time_txt`) at commit `0d39520`, with `translate` identity (English
//! strings, `format` placeholders filled the same way). The oracle fixture
//! records every case these functions are tested against.
//!
//! Settings are injected: the zoom step and whether it is proportional come
//! from `playlist/zoom_step` / `playlist/zoom_proportional`, and the seek steps
//! from `playlist/seek_step_{short,medium,long}` — the shell wires those from
//! `#15`'s `SettingsStore` (ADR `0014`).

use crate::geometry::arith::round_i64;

/// The slowest playback rate (upstream `MIN_RATE`).
pub const MIN_RATE: f64 = 0.2;
/// The fastest playback rate (upstream `MAX_RATE`).
pub const MAX_RATE: f64 = 12.0;
/// The smallest zoom scale (upstream `MIN_SCALE`).
pub const MIN_SCALE: f64 = 1.0;
/// The largest zoom scale (upstream `MAX_SCALE`).
pub const MAX_SCALE: f64 = 10.0;
/// The longest list-failure wait (upstream `MAX_LIST_FAIL_WAIT_SEC`).
pub const MAX_LIST_FAIL_WAIT_SEC: i64 = 300;
/// How far a shift stepper goes in one press (upstream `SHIFT_STEP`).
pub const SHIFT_STEP: f64 = 0.05;
/// The shape presets the View tab offers (upstream `ASPECT_RATIO_PRESETS`).
pub const ASPECT_RATIO_PRESETS: [&str; 8] =
    ["16:9", "4:3", "1:1", "16:10", "2.21:1", "2.35:1", "2.39:1", "5:4"];
/// The crop presets `CropRatioDialog` offers (upstream `CROP_RATIO_PRESETS`).
pub const CROP_RATIO_PRESETS: [&str; 10] =
    ["16:10", "16:9", "4:3", "1.85:1", "2.21:1", "2.35:1", "2.39:1", "5:3", "5:4", "1:1"];
/// The rate preset chips (issue #18's list; upstream only steps the manual
/// rate — `params/actions.py:742-756`).
pub const RATE_PRESETS: [f64; 7] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0];

/// How a seek is aimed (upstream `SeekPrecision`, a **global** setting:
/// `settings.py:99` `"player/mpv_seek_precision"`, not a `.gpls` field —
/// ADR `0014`).
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
)]
pub enum SeekPrecision {
    /// Land on the exact time.
    #[serde(rename = "exact")]
    Exact,
    /// Exact for bookmarks and chapters, fast elsewhere.
    #[serde(rename = "exact_marks")]
    ExactMarks,
    /// Land on the nearest keyframe.
    #[serde(rename = "fast")]
    Fast,
}

impl SeekPrecision {
    /// The exact upstream value.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::ExactMarks => "exact_marks",
            Self::Fast => "fast",
        }
    }

    /// Every value, in upstream's declaration order.
    pub const ALL: [Self; 3] = [Self::Exact, Self::ExactMarks, Self::Fast];

    /// The value a string names.
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.as_str() == value)
    }
}

/// Scales are kept to hundredths (upstream `_SCALE_DECIMALS`: two places).
/// How far past a rung, in rungs, a scale has to be not to count as on it.
const OFF_RUNG: f64 = 1e-6;

/// `clamp_rate`: the nearest rate within mpv's range.
pub fn clamp_rate(rate: f64) -> f64 {
    if !rate.is_finite() {
        return 1.0;
    }
    rate.clamp(MIN_RATE, MAX_RATE)
}

/// Clamp a loop time into the file's length; `None` stays the file's own end.
pub fn clamp_loop_time(time_ms: i64, length_ms: Option<i64>) -> i64 {
    let time_ms = time_ms.max(0);
    match length_ms {
        Some(length) if length > 0 => time_ms.min(length),
        _ => time_ms,
    }
}

/// Whether a loop range may be set: upstream `set_loop` ignores one that would
/// end before it starts (`None` is the video's own end).
pub fn is_loop_range_valid(start_ms: Option<i64>, end_ms: Option<i64>) -> bool {
    match (start_ms, end_ms) {
        (Some(start), Some(end)) => start < end,
        _ => true,
    }
}

/// Clamp the list-failure wait into `0..=300` seconds.
pub fn clamp_list_fail_wait(seconds: i64) -> i64 {
    seconds.clamp(0, MAX_LIST_FAIL_WAIT_SEC)
}

/// `_clamped`: the scale rounded to hundredths, within the zoom's range.
fn clamped(scale: f64) -> f64 {
    if !scale.is_finite() {
        return 1.0;
    }
    let rounded: f64 = format!("{scale:.2}").parse().unwrap_or(scale);
    rounded.clamp(MIN_SCALE, MAX_SCALE)
}

/// `zoom_stepped`: where one zoom press takes the scale from where it is.
///
/// `percent` is `playlist/zoom_step`, `proportional` is
/// `playlist/zoom_proportional`, `direction` is 1 for in and -1 for out.
pub fn zoom_stepped(scale: f64, direction: i64, percent: f64, proportional: bool) -> f64 {
    if !scale.is_finite() || scale <= 0.0 || !percent.is_finite() || percent <= 0.0 {
        return clamped(scale);
    }
    let (rungs, rung_scale): (f64, Box<dyn Fn(f64) -> f64>) = if proportional {
        let ratio = 1.0 + percent / 100.0;
        let rungs = scale.ln() / ratio.ln();
        (rungs, Box::new(move |n: f64| ratio.powf(n)))
    } else {
        let step = percent / 100.0;
        let rungs = scale / step;
        (rungs, Box::new(move |n: f64| n * step))
    };

    let mut rung = if direction < 0 && scale >= MAX_SCALE {
        // the top rung is only as far as the zoom goes, short of a whole step,
        // and out from it is the rung it was zoomed in from
        (rungs - OFF_RUNG).floor()
    } else {
        round_i64(rungs) as f64 + direction as f64
    };

    let mut stepped = clamped(rung_scale(rung));

    // a rung that close to the one it is on that the rounding puts it back
    // there is no press at all; on to the next one
    let mut guard = 0;
    while stepped == scale && MIN_SCALE < stepped && stepped < MAX_SCALE {
        rung += direction as f64;
        stepped = clamped(rung_scale(rung));
        guard += 1;
        if guard > 10_000 {
            break;
        }
    }

    stepped
}

/// `seek_step_ms`: a seek step stored in seconds, to the millisecond.
pub fn seek_step_ms(seconds: f64) -> i64 {
    round_i64(seconds * 1000.0)
}

/// `seek_step_txt`: `250ms`, `5s`, `1m 30s`, `1h` — as the menu names a step.
pub fn seek_step_txt(step_ms: i64) -> String {
    // short of a second, a part of one reads better in milliseconds
    if 0 < step_ms && step_ms < 1000 {
        return format!("{step_ms}ms");
    }

    let hours = step_ms.div_euclid(3600 * 1000);
    let mut rest_ms = step_ms.rem_euclid(3600 * 1000);
    let minutes = rest_ms.div_euclid(60 * 1000);
    rest_ms = rest_ms.rem_euclid(60 * 1000);
    let seconds = rest_ms.div_euclid(1000);
    let ms = rest_ms.rem_euclid(1000);

    let mut parts: Vec<String> = Vec::new();
    if hours != 0 {
        parts.push(format!("{hours}h"));
    }
    if minutes != 0 {
        parts.push(format!("{minutes}m"));
    }
    if seconds != 0 || ms != 0 || parts.is_empty() {
        // as many places as there are milliseconds to show, and none for none
        let seconds_txt = format!("{seconds}.{ms:03}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned();
        parts.push(format!("{seconds_txt}s"));
    }

    parts.join(" ")
}

/// `parse_time_txt`: a time typed as the times are shown, in ms; `None` for
/// anything else.
pub fn parse_time_txt(text: &str) -> Option<i64> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }

    // the fraction: after the last '.' or ',', digits only
    let (time_part, fraction) = match text.rfind(['.', ',']) {
        Some(index) => {
            let fraction = &text[index + 1..];
            if fraction.is_empty() || !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            (&text[..index], Some(fraction))
        }
        None => (text, None),
    };

    let mut units: Vec<i64> = Vec::new();
    for part in time_part.split(':') {
        if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        units.push(part.parse::<i64>().ok()?);
    }
    if units.is_empty() || units.len() > 3 {
        return None;
    }

    // a minute or a second past a larger unit is under 60 of it, as on a clock
    if units[1..].iter().any(|unit| *unit >= 60) {
        return None;
    }

    let mut seconds = 0i64;
    for unit in &units {
        seconds = seconds.checked_mul(60)?.checked_add(*unit)?;
    }

    let fraction_ms: i64 = {
        let digits = fraction.unwrap_or("0");
        let mut padded = digits.chars().take(3).collect::<String>();
        while padded.len() < 3 {
            padded.push('0');
        }
        padded.parse().unwrap_or(0)
    };

    seconds.checked_mul(1000)?.checked_add(fraction_ms)
}

/// `timestamp_txt`: a time as a video's description lists one.
pub fn timestamp_txt(time_ms: i64, length_ms: i64, is_precise: bool) -> String {
    const HOUR_SECONDS: i64 = 3600;

    let mut seconds = time_ms.div_euclid(1000);
    let hours = seconds.div_euclid(HOUR_SECONDS);
    seconds = seconds.rem_euclid(HOUR_SECONDS);
    let minutes = seconds / 60;
    let seconds = seconds % 60;

    let time_txt = if hours != 0 || length_ms >= HOUR_SECONDS * 1000 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    };

    if is_precise {
        return format!("{time_txt}.{:03}", time_ms.rem_euclid(1000));
    }

    time_txt
}

/// `loop_time_txt`: a loop's end as its box shows it, blank for the video's own.
pub fn loop_time_txt(time_ms: Option<i64>) -> String {
    let Some(time_ms) = time_ms else {
        return String::new();
    };

    let is_precise = time_ms % 1000 != 0;
    let text = timestamp_txt(time_ms, 0, is_precise);
    // the milliseconds without their trailing zeros: .5, not .500
    if is_precise {
        return text.trim_end_matches('0').to_owned();
    }
    text
}

/// Where a Go to text sends the video.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GoTo {
    /// A share of the length, 0 to 1.
    Percent(f64),
    /// A time, in milliseconds.
    Time(i64),
}

impl GoTo {
    /// The wire shape: `["percent", 0.5]`, `["time", 65000]`.
    pub fn to_json(self) -> serde_json::Value {
        match self {
            Self::Percent(fraction) => serde_json::json!(["percent", fraction]),
            Self::Time(ms) => serde_json::json!(["time", ms]),
        }
    }
}

/// `go_to_of`: where a text typed in Go to is.
pub fn go_to_of(text: &str) -> Option<GoTo> {
    let text = text.trim();

    if let Some(without_percent) = text.strip_suffix('%') {
        let number = without_percent.trim().replace(',', ".");
        let percent: f64 = number.parse().ok()?;
        if !(0.0..=100.0).contains(&percent) {
            return None;
        }
        return Some(GoTo::Percent(percent / 100.0));
    }

    parse_time_txt(text).map(GoTo::Time)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_zoom_ladder_moves_one_rung_and_holds_the_bounds() {
        assert_eq!(zoom_stepped(1.0, 1, 10.0, false), 1.1);
        assert_eq!(zoom_stepped(1.0, -1, 10.0, false), MIN_SCALE);
        assert_eq!(zoom_stepped(MAX_SCALE, 1, 10.0, false), MAX_SCALE);
    }

    #[test]
    fn the_seek_labels_read_as_times() {
        assert_eq!(seek_step_txt(250), "250ms");
        assert_eq!(seek_step_txt(1500), "1.5s");
        assert_eq!(seek_step_txt(90_000), "1m 30s");
        assert_eq!(seek_step_txt(3_600_000), "1h");
    }

    #[test]
    fn a_typed_time_is_the_shown_time() {
        assert_eq!(parse_time_txt("1:05"), Some(65_000));
        assert_eq!(parse_time_txt("0:30.5"), Some(30_500));
        assert_eq!(parse_time_txt("1:70"), None);
        assert_eq!(loop_time_txt(Some(65_500)), "1:05.5");
        assert_eq!(loop_time_txt(None), "");
    }

    #[test]
    fn go_to_reads_a_percentage_or_a_time() {
        assert_eq!(go_to_of("50%"), Some(GoTo::Percent(0.5)));
        assert_eq!(go_to_of("1:05"), Some(GoTo::Time(65_000)));
        assert_eq!(go_to_of("101%"), None);
    }
}
