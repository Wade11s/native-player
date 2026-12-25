//! The numbers an action moves by (P1.7, issue #13): seek steps, playback
//! rate and volume, ported from upstream with its own defaults.
//!
//! - **Seek steps**: `settings.py:221-223` —
//!   `playlist/seek_step_short = 5.0`, `medium = 15.0`, `long = 30.0`
//!   seconds. The label formatting is `utils/step_sizes.py:38-64`
//!   (`seek_step_txt`): `"5s"`, `"1m 30s"`, `"500ms"`.
//! - **Rate**: `widgets/video_block.py:3176-3192` — up/down by `0.1`
//!   rounded to one decimal, clamped to `MIN_RATE = 0.2` and
//!   `MAX_RATE = 12` (`params/static.py:33-34`); reset is `1.0`.
//! - **Volume**: `widgets/video_block_audio.py:48` — `VOLUME_KEY_STEP =
//!   0.05` (five percentage points), clamped to `0..=volume_limit`, and a
//!   volume key unmutes first (`_step_volume`).
//! - **Maximum volume**: `params/static.py:181` — `VOLUME_MAXIMUMS =
//!   (100, 150, 200)`.
//!
//! Python's `round()` is half-to-even, so the rounding helpers here match
//! that (the same rule as [`crate::geometry::arith::round_i64`]); a naive
//! `f64::round` would disagree on values like `0.25`.

use crate::geometry::arith::round_i64;

/// The three seek slots, in upstream's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeekStep {
    /// `playlist/seek_step_short` (5 s).
    Short,
    /// `playlist/seek_step_medium` (15 s).
    Medium,
    /// `playlist/seek_step_long` (30 s).
    Long,
}

impl SeekStep {
    /// Every slot, shortest first.
    pub const ALL: [Self; 3] = [Self::Short, Self::Medium, Self::Long];

    /// The slot's name in the settings and the action arguments.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Short => "short",
            Self::Medium => "medium",
            Self::Long => "long",
        }
    }

    /// Upstream's default for the slot, in seconds (`settings.py:221-223`).
    pub fn default_seconds(self) -> f64 {
        match self {
            Self::Short => 5.0,
            Self::Medium => 15.0,
            Self::Long => 30.0,
        }
    }

    /// The slot a settings name asks for.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|step| step.as_str() == text)
    }
}

/// How far one seek press moves, in milliseconds (upstream
/// `PlaylistSettings.seek_step_ms`: seconds to the millisecond, Python
/// rounding).
pub fn seek_step_ms(seconds: f64) -> i64 {
    round_i64(seconds * 1000.0)
}

/// The label a seek menu item shows for `seconds` (upstream
/// `seek_step_txt`, `utils/step_sizes.py:38-64`).
pub fn seek_step_label(seconds: f64) -> String {
    let step_ms = seek_step_ms(seconds);

    if step_ms > 0 && step_ms < 1000 {
        return format!("{step_ms}ms");
    }

    let mut rest_ms = step_ms;
    let hours = rest_ms.div_euclid(3600 * 1000);
    rest_ms = rest_ms.rem_euclid(3600 * 1000);
    let minutes = rest_ms / (60 * 1000);
    rest_ms %= 60 * 1000;
    let secs = rest_ms / 1000;
    let ms = rest_ms % 1000;

    let mut parts = Vec::new();
    if hours != 0 {
        parts.push(format!("{hours}h"));
    }
    if minutes != 0 {
        parts.push(format!("{minutes}m"));
    }
    if secs != 0 || ms != 0 || parts.is_empty() {
        // As many decimals as there are milliseconds to show, none for none.
        let mut seconds_txt = format!("{secs}.{ms:03}");
        while seconds_txt.ends_with('0') {
            seconds_txt.pop();
        }
        if seconds_txt.ends_with('.') {
            seconds_txt.pop();
        }
        parts.push(format!("{seconds_txt}s"));
    }

    parts.join(" ")
}

/// The smallest and largest playback rate (`params/static.py:33-34`).
pub const MIN_RATE: f64 = 0.2;
/// The largest playback rate (`params/static.py:33-34`).
pub const MAX_RATE: f64 = 12.0;

/// One step of the playback rate: `direction` is `1` (faster), `-1`
/// (slower) or `0` (normal, `1.0`). Mirrors upstream
/// `rate_increase`/`rate_decrease`/`rate_reset`.
pub fn next_rate(current: f64, direction: i32) -> f64 {
    match direction {
        0 => 1.0,
        direction if direction > 0 => clamp_rate(round_to(current + 0.1, 1)),
        _ => clamp_rate(round_to(current - 0.1, 1)),
    }
}

fn clamp_rate(rate: f64) -> f64 {
    rate.min(MAX_RATE).max(MIN_RATE)
}

/// Python's `round(value, decimals)`: half-to-even on the scaled value.
fn round_to(value: f64, decimals: i32) -> f64 {
    let factor = 10f64.powi(decimals);
    let scaled = value * factor;
    let floor = scaled.floor();
    let fraction = scaled - floor;
    let rounded = if fraction == 0.5 {
        // Halfway: to the even neighbour.
        if (floor as i64) % 2 == 0 { floor } else { floor + 1.0 }
    } else {
        scaled.round()
    };
    rounded / factor
}

/// The volume step of one volume key, in percentage points
/// (`video_block_audio.py:48`, `0.05`).
pub const VOLUME_STEP_PERCENT: f64 = 5.0;

/// The volume caps upstream offers (`params/static.py:181`).
pub const VOLUME_MAXIMUMS: [u32; 3] = [100, 150, 200];

/// One step of the volume: `direction` is `1` or `-1`, clamped to
/// `0..=maximum` (upstream `_step_volume`).
pub fn next_volume_percent(current: f64, direction: i32, maximum: f64) -> f64 {
    let step = VOLUME_STEP_PERCENT * f64::from(direction.signum());
    let scaled = ((current + step) * 100.0).round() / 100.0;
    scaled.max(0.0).min(maximum)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_seek_steps_are_upstreams_defaults() {
        assert_eq!(SeekStep::Short.default_seconds(), 5.0);
        assert_eq!(SeekStep::Medium.default_seconds(), 15.0);
        assert_eq!(SeekStep::Long.default_seconds(), 30.0);
        assert_eq!(seek_step_ms(5.0), 5000);
        assert_eq!(seek_step_ms(1.5), 1500);
    }

    #[test]
    fn seek_labels_follow_upstreams_formatting() {
        assert_eq!(seek_step_label(5.0), "5s");
        assert_eq!(seek_step_label(15.0), "15s");
        assert_eq!(seek_step_label(30.0), "30s");
        assert_eq!(seek_step_label(0.5), "500ms");
        assert_eq!(seek_step_label(90.0), "1m 30s");
        assert_eq!(seek_step_label(3600.0), "1h");
        assert_eq!(seek_step_label(3601.5), "1h 1.5s");
        assert_eq!(seek_step_label(0.0), "0s");
    }

    #[test]
    fn the_rate_steps_up_and_down_by_a_tenth_with_the_caps() {
        assert_eq!(next_rate(1.0, 1), 1.1);
        assert_eq!(next_rate(1.0, -1), 0.9);
        assert_eq!(next_rate(1.0, 0), 1.0);
        assert_eq!(next_rate(MIN_RATE, -1), MIN_RATE);
        assert_eq!(next_rate(MAX_RATE, 1), MAX_RATE);
        // Rounded to one decimal each press, like upstream.
        assert_eq!(next_rate(0.25, 1), 0.4);
        assert_eq!(next_rate(0.25, -1), 0.2);
    }

    #[test]
    fn the_volume_steps_by_five_points_and_clamps_to_the_cap() {
        assert_eq!(next_volume_percent(50.0, 1, 100.0), 55.0);
        assert_eq!(next_volume_percent(50.0, -1, 100.0), 45.0);
        assert_eq!(next_volume_percent(0.0, -1, 150.0), 0.0);
        assert_eq!(next_volume_percent(100.0, 1, 100.0), 100.0);
        assert_eq!(next_volume_percent(100.0, 1, 150.0), 105.0);
        assert_eq!(next_volume_percent(148.0, 1, 150.0), 150.0);
    }

    #[test]
    fn python_half_to_even_rounding_is_matched() {
        // Python: round(0.25, 1) == 0.2, round(0.35, 1) == 0.3 (binary
        // representation), while a naive f64::round gives 0.3 and 0.4.
        assert_eq!(round_to(0.25, 1), 0.2);
        assert_eq!(round_to(0.75, 1), 0.8);
    }
}
