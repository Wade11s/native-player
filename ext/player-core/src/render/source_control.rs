//! Pure control-plane rules for one [`super::source::VideoSource`]: the
//! options a playback handle opens with, the property/command allowlists the
//! shell may reach, and the A-B loop timing decision.
//!
//! Everything here is pure and unit-tested on every machine: no mpv, no
//! threads, no files. That is deliberate — the parts that decide *whether* and
//! *when* to talk to libmpv are the parts a test can pin down, and the
//! `VideoSource` methods that actually send `command_async` are then a thin
//! mechanical layer over them.
//!
//! # The A-B loop (ADR `0002`)
//!
//! libmpv's own `ab-loop-a`/`ab-loop-b` is **never** set (see
//! `crate::looping`'s module docs and ADR `0002`): a loop jump is an exact
//! timed seek sent from a background worker thread that reads the cached
//! `time-pos` atomic. This module owns the pure decision
//! ([`decide_loop`]) that worker repeats — jump, or wait this long.
//!
//! The rules mirror upstream's `loop_control` behaviour without ever
//! spinning:
//!
//! - Past the end (within [`LOOP_LOOKAHEAD_MS`] of it): jump back to the
//!   start.
//! - Before the range by more than [`LOOP_RESTART_BACK_MS`] (a loop set while
//!   the file plays outside it): jump forward to the start.
//! - Otherwise: sleep until either the end or [`LOOP_MAX_WAIT_MS`], whichever
//!   comes first, so a seek that lands anywhere still re-evaluates promptly.
//! - After a jump, [`LOOP_JUMP_COOLDOWN_MS`] must pass before the next one: a
//!   single end position can never fire a burst of seeks.

use serde::Deserialize;

/// How close to the loop's end a position counts as "the end".
pub const LOOP_LOOKAHEAD_MS: i64 = 40;
/// How far before the range's start a position may be before the worker seeks
/// forward into the range.
pub const LOOP_RESTART_BACK_MS: i64 = 500;
/// The minimum time between two loop jumps: one end position, one seek.
pub const LOOP_JUMP_COOLDOWN_MS: i64 = 250;
/// The longest a loop worker sleeps between checks.
pub const LOOP_MAX_WAIT_MS: i64 = 100;
/// The shortest sleep, so a decision is never a busy loop.
pub const LOOP_MIN_WAIT_MS: i64 = 10;

/// The options a playback source opens with, from the shell's JSON.
///
/// Every field is optional and absent ones leave `playback_options`'s values
/// alone, so `VideoGrid.open_source(path, silent)` keeps opening a source with
/// exactly the option set it always did.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PlaybackOpenOptions {
    /// `ao=null` + `mute=yes`: required for every automated run.
    pub silent: Option<bool>,
    /// `hwdec`: the decode policy (`no` for the software baseline).
    pub hwdec: Option<String>,
    /// `hwdec-extra-frames`: the decoder's lookahead pool (`0` or `1`–`16`).
    pub hwdec_extra_frames: Option<String>,
    /// `loop-file`: `inf`/`no`/`force`/`yes`, or a repeat count.
    pub loop_file: Option<String>,
    /// The initial volume in percent (clamped to `0..=200`).
    pub volume_percent: Option<f64>,
    /// The initial mute flag.
    pub muted: Option<bool>,
    /// `volume-max`: the cap the volume may reach (clamped to `100..=200`).
    pub volume_max_percent: Option<i64>,
}

impl PlaybackOpenOptions {
    /// Read the shell's JSON. `None` and an empty string are the defaults.
    ///
    /// Malformed JSON, a non-object value and any documented field carrying an
    /// unsupported value are errors (never silently ignored: the caller asked
    /// for something specific). **Unknown keys are ignored** — serde's default,
    /// with no `deny_unknown_fields` — so a newer shell may send an option this
    /// build does not know yet and still open its sources.
    pub fn from_json(json: Option<&str>) -> Result<Self, String> {
        let Some(text) = json.map(str::trim).filter(|text| !text.is_empty()) else {
            return Ok(Self::default());
        };
        let options: Self = serde_json::from_str(text)
            .map_err(|error| format!("invalid playback options: {error}"))?;
        options.validate()?;
        Ok(options)
    }

    /// Whether a source opened with these options is inaudible.
    pub fn is_silent(&self) -> bool {
        self.silent.unwrap_or(false)
    }

    /// Reject a value the option set must never carry into libmpv.
    fn validate(&self) -> Result<(), String> {
        if let Some(hwdec) = self.hwdec.as_deref()
            && !ALLOWED_HWDEC.contains(&hwdec)
        {
            return Err(format!("unsupported hwdec value: {hwdec}"));
        }
        if let Some(frames) = self.hwdec_extra_frames.as_deref() {
            let frames: i64 = frames
                .trim()
                .parse()
                .map_err(|_| format!("hwdec-extra-frames must be a number: {frames}"))?;
            if !(0..=16).contains(&frames) {
                return Err(format!("hwdec-extra-frames must be 0..=16: {frames}"));
            }
        }
        if let Some(loop_file) = self.loop_file.as_deref()
            && !is_valid_loop_file(loop_file)
        {
            return Err(format!("unsupported loop-file value: {loop_file}"));
        }
        if let Some(volume) = self.volume_percent
            && !volume.is_finite()
        {
            return Err("volume must be a finite number".to_owned());
        }
        Ok(())
    }

    /// The overrides these options ask for, by mpv option name.
    fn overrides(&self) -> Vec<(&'static str, String)> {
        let mut overrides: Vec<(&'static str, String)> = Vec::new();
        if let Some(hwdec) = self.hwdec.clone() {
            overrides.push(("hwdec", hwdec));
        }
        if let Some(frames) = self.hwdec_extra_frames.clone() {
            overrides.push(("hwdec-extra-frames", frames));
        }
        if let Some(loop_file) = self.loop_file.clone() {
            overrides.push(("loop-file", loop_file));
        }
        if let Some(muted) = self.muted {
            overrides.push(("mute", if muted { "yes" } else { "no" }.to_owned()));
        }
        overrides
    }

    /// `(name, value)` options for one handle: the base playback set with
    /// these options applied (an override replaces the base value rather than
    /// adding a second one for the same name).
    pub fn options(&self, has_zimg: bool) -> Vec<(String, String)> {
        let mut options: Vec<(String, String)> = super::source::playback_options(
            self.is_silent(),
            has_zimg,
        )
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect();

        let mut apply = |name: &str, value: String| {
            if let Some(slot) = options.iter_mut().find(|(key, _)| key == name) {
                slot.1 = value;
            } else {
                options.push((name.to_owned(), value));
            }
        };

        for (name, value) in self.overrides() {
            apply(name, value);
        }

        if let Some(volume) = self.volume_percent {
            let percent = volume.clamp(0.0, MAX_VOLUME_PERCENT as f64);
            apply("volume", format!("{percent:.2}"));
        }
        if let Some(max) = self.volume_max_percent {
            let max = max.clamp(MIN_VOLUME_MAX_PERCENT, MAX_VOLUME_PERCENT);
            apply("volume-max", max.to_string());
        }

        options
    }
}

/// The highest volume percent the app ever allows (`volume_max`'s ceiling).
pub const MAX_VOLUME_PERCENT: i64 = 200;
/// The smallest cap `volume-max` may be set to (mpv's own lower bound is 10;
/// upstream's playlist never goes below 100).
pub const MIN_VOLUME_MAX_PERCENT: i64 = 100;

/// The `hwdec` values a **software render context** can consume.
///
/// Only the policies that copy decoded frames back to system memory: `vo=libmpv`
/// with `mpv_render_*` draws from a CPU buffer, so a GPU-resident decoder
/// (`videotoolbox` without `-copy`, `vaapi`, `cuda`, an unfiltered `auto`) can
/// never feed it and would black-screen a cell. Narrowed here, at the module
/// boundary, and not only in the shell that happens to clamp it today.
pub const ALLOWED_HWDEC: [&str; 4] = ["no", "auto-safe", "auto-copy", "videotoolbox-copy"];

/// Whether `loop-file` is a value libmpv accepts.
pub fn is_valid_loop_file(value: &str) -> bool {
    matches!(value, "inf" | "no" | "force" | "yes")
        || value.trim().parse::<u32>().is_ok_and(|count| count <= 1000)
}

/// One step of the A-B loop worker's decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopDecision {
    /// Nothing to do yet: sleep this long (milliseconds) and look again.
    Wait { timeout_ms: u64 },
    /// Seek exactly to this position.
    Jump { target_ms: i64 },
}

/// What the A-B loop worker should do, from the cached position atomics.
///
/// `now_ms` is the worker's own monotonic clock; `next_allowed_jump_ms` is the
/// earliest time the next jump may fire (0 for none). Both are in the same
/// clock's units.
pub fn decide_loop(
    position_ms: i64,
    start_ms: i64,
    end_ms: i64,
    now_ms: i64,
    next_allowed_jump_ms: i64,
) -> LoopDecision {
    if start_ms < 0 || end_ms <= start_ms {
        // Not a range: never seek, and never spin on a bad window.
        return LoopDecision::Wait {
            timeout_ms: LOOP_MAX_WAIT_MS as u64,
        };
    }

    if next_allowed_jump_ms > now_ms {
        return LoopDecision::Wait {
            timeout_ms: (next_allowed_jump_ms - now_ms) as u64,
        };
    }

    // A window shorter than the lookahead still jumps at its own end.
    let lookahead = LOOP_LOOKAHEAD_MS.min(end_ms - start_ms);
    if position_ms >= end_ms - lookahead {
        return LoopDecision::Jump { target_ms: start_ms };
    }

    // Playing before the loop: seek forward into it (upstream enforces the
    // range). `position_ms > 0` keeps a freshly opened source that has not
    // reported a position yet from seeking at once.
    if position_ms > 0 && position_ms + LOOP_RESTART_BACK_MS < start_ms {
        return LoopDecision::Jump { target_ms: start_ms };
    }

    let remaining = (end_ms - lookahead - position_ms).max(LOOP_MIN_WAIT_MS);
    LoopDecision::Wait {
        timeout_ms: remaining.clamp(LOOP_MIN_WAIT_MS, LOOP_MAX_WAIT_MS) as u64,
    }
}

/// The mpv properties the shell may write through `VideoGrid.set_source_property`.
///
/// A tight allowlist on purpose: the shell forwards a *named* picture property,
/// never an arbitrary string from outside the app, so nothing here can become
/// `script-message` or a file-writing option.
pub const ALLOWED_PROPERTIES: [&str; 13] = [
    "video-aspect-override",
    "keepaspect",
    "panscan",
    "video-align-x",
    "video-align-y",
    "video-pan-x",
    "video-pan-y",
    "video-zoom",
    "video-rotate",
    "vf",
    "brightness",
    "contrast",
    "loop-file",
];

/// Whether `name` is a property the shell may set.
pub fn is_allowed_property(name: &str) -> bool {
    ALLOWED_PROPERTIES.contains(&name)
}

/// The one command the shell may run through `VideoGrid.run_source_command`.
///
/// Its JSON is an argument array (`["sub-add", "/path/to.srt"]`); anything
/// else is refused, so no arbitrary command can be smuggled into libmpv.
pub fn parse_sub_add(args_json: &str) -> Result<Vec<String>, String> {
    let args: Vec<String> = serde_json::from_str(args_json)
        .map_err(|error| format!("invalid command arguments: {error}"))?;
    if args.len() != 2 {
        return Err("only [\"sub-add\", path] is allowed".to_owned());
    }
    if args[0] != "sub-add" {
        return Err(format!("only sub-add is allowed, not {}", args[0]));
    }
    if args[1].is_empty() {
        return Err("sub-add needs a path".to_owned());
    }
    crate::engine::model::MediaSource::local(&args[1])
        .map_err(|error| format!("sub-add requires a local file path: {error}"))?;
    Ok(args)
}

/// Upstream's default `loop-file` for a playback cell (its end action loops the
/// file; SPEC §5.4).
pub const DEFAULT_LOOP_FILE: &str = "inf";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_options_keep_the_exact_legacy_option_set() {
        // `open_source(path, silent)` must keep opening with the option vector
        // it always had: no `volume`, no `volume-max`, nothing new.
        let options = PlaybackOpenOptions::default();
        let rendered = options.options(true);
        let legacy: Vec<(String, String)> =
            super::super::source::playback_options(false, true)
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .collect();
        assert_eq!(rendered, legacy);
        assert!(!options.is_silent(), "the default is audible");
    }

    #[test]
    fn options_replace_rather_than_duplicate_a_base_option() {
        let options = PlaybackOpenOptions::from_json(Some(
            r#"{"silent":true,"hwdec":"videotoolbox-copy","hwdecExtraFrames":"0","loopFile":"no","muted":true,"volumePercent":42.5,"volumeMaxPercent":200}"#,
        ))
        .expect("valid options");
        let rendered = options.options(false);
        let value = |name: &str| {
            rendered
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
        };
        assert_eq!(value("hwdec").as_deref(), Some("videotoolbox-copy"));
        assert_eq!(value("hwdec-extra-frames").as_deref(), Some("0"));
        assert_eq!(value("loop-file").as_deref(), Some("no"));
        assert_eq!(value("mute").as_deref(), Some("yes"));
        assert_eq!(value("ao").as_deref(), Some("null"), "silent is ao=null");
        assert_eq!(value("volume").as_deref(), Some("42.50"));
        assert_eq!(value("volume-max").as_deref(), Some("200"));
        // One entry per name, whatever the override order was.
        for name in ["hwdec", "loop-file", "mute", "ao"] {
            let count = rendered.iter().filter(|(key, _)| key == name).count();
            assert_eq!(count, 1, "{name} appears {count} times");
        }
    }

    #[test]
    fn absurd_option_values_are_refused_or_clamped() {
        assert!(PlaybackOpenOptions::from_json(Some(r#"{"hwdec":"jsonp"}"#)).is_err());
        assert!(
            PlaybackOpenOptions::from_json(Some(r#"{"hwdecExtraFrames":"99"}"#)).is_err()
        );
        assert!(PlaybackOpenOptions::from_json(Some(r#"{"loopFile":"forever"}"#)).is_err());
        assert!(PlaybackOpenOptions::from_json(Some("not json")).is_err());
        assert_eq!(
            PlaybackOpenOptions::from_json(Some("  ")).expect("blank is defaults"),
            PlaybackOpenOptions::default()
        );

        let clamped = PlaybackOpenOptions::from_json(Some(
            r#"{"volumePercent":900,"volumeMaxPercent":900}"#,
        ))
        .expect("valid");
        let rendered = clamped.options(false);
        assert!(rendered.contains(&("volume".to_owned(), "200.00".to_owned())));
        assert!(rendered.contains(&("volume-max".to_owned(), "200".to_owned())));
    }

    #[test]
    fn a_position_past_the_end_jumps_to_the_loop_start() {
        assert_eq!(
            decide_loop(9_000, 2_000, 9_000, 0, 0),
            LoopDecision::Jump { target_ms: 2_000 }
        );
        // Within the lookahead of the end, it is already the end.
        assert_eq!(
            decide_loop(8_970, 2_000, 9_000, 0, 0),
            LoopDecision::Jump { target_ms: 2_000 }
        );
        // Inside the range and away from the end: sleep until near the end.
        assert_eq!(
            decide_loop(3_000, 2_000, 9_000, 0, 0),
            LoopDecision::Wait { timeout_ms: 100 }
        );
    }

    #[test]
    fn the_cooldown_is_what_stops_a_burst_of_seeks() {
        // Just jumped at 1000; the next decision must wait for the cooldown,
        // even though the position is still past the end.
        assert_eq!(
            decide_loop(9_000, 2_000, 9_000, 1_000, 1_250),
            LoopDecision::Wait { timeout_ms: 250 }
        );
        // Once it has passed, the same position jumps once more.
        assert_eq!(
            decide_loop(9_000, 2_000, 9_000, 1_250, 1_250),
            LoopDecision::Jump { target_ms: 2_000 }
        );
    }

    #[test]
    fn a_loop_set_outside_the_range_seeks_forward_once() {
        assert_eq!(
            decide_loop(10_000, 12_000, 20_000, 0, 0),
            LoopDecision::Jump { target_ms: 12_000 }
        );
        // A position just before the start is inside the tolerance: sleep.
        assert_eq!(
            decide_loop(11_800, 12_000, 20_000, 0, 0),
            LoopDecision::Wait { timeout_ms: 100 }
        );
        // A source that has not reported a position yet never seeks.
        assert_eq!(
            decide_loop(0, 12_000, 20_000, 0, 0),
            LoopDecision::Wait { timeout_ms: 100 }
        );
    }

    #[test]
    fn an_invalid_range_never_seeks() {
        for (start, end) in [(2_000, 2_000), (5_000, 1_000), (-1, 1_000)] {
            assert_eq!(
                decide_loop(9_000, start, end, 0, 0),
                LoopDecision::Wait { timeout_ms: 100 }
            );
        }
    }

    #[test]
    fn a_window_shorter_than_the_lookahead_still_loops() {
        // 20 ms of window: the lookahead shrinks to the window, so the jump
        // happens at the end rather than waiting for a position that is never
        // reached.
        assert_eq!(
            decide_loop(1_020, 1_000, 1_020, 0, 0),
            LoopDecision::Jump { target_ms: 1_000 }
        );
    }

    #[test]
    fn only_named_picture_properties_are_settable() {
        for name in ALLOWED_PROPERTIES {
            assert!(is_allowed_property(name), "{name}");
        }
        for name in ["", "script-message", "sub-file", "aid", "smb://x", "..", "volume"] {
            assert!(!is_allowed_property(name), "{name} must be refused");
        }
    }

    #[test]
    fn the_allowlist_names_mpv_properties_not_their_upstream_spellings() {
        // `rotate` and `aspect` are *not* mpv properties; `video-rotate` and
        // `video-aspect-override` are. The shell sends the real names, so the
        // allowlist must carry them (a wrong name is a silent refusal).
        assert!(is_allowed_property("video-rotate"));
        assert!(is_allowed_property("video-aspect-override"));
        assert!(is_allowed_property("video-zoom"));
        assert!(is_allowed_property("loop-file"));
        for name in ["rotate", "aspect", "volume-max"] {
            assert!(!is_allowed_property(name), "{name} must be refused");
        }
    }

    #[test]
    fn only_copy_back_hardware_decoding_is_accepted() {
        // A software render context draws from system memory: the four
        // copy-safe policies pass and every GPU-resident one is refused before
        // a handle exists.
        for value in ["no", "auto-safe", "auto-copy", "videotoolbox-copy"] {
            let json = format!(r#"{{"hwdec":"{value}"}}"#);
            let options = PlaybackOpenOptions::from_json(Some(&json))
                .unwrap_or_else(|error| panic!("{value} must be accepted: {error}"));
            assert_eq!(options.hwdec.as_deref(), Some(value));
        }
        for value in ["auto", "videotoolbox", "vaapi", "cuda", "nvdec", "auto-unsafe"] {
            let json = format!(r#"{{"hwdec":"{value}"}}"#);
            let error = PlaybackOpenOptions::from_json(Some(&json))
                .expect_err(&format!("{value} must be refused"));
            assert!(error.contains("unsupported hwdec"), "{value}: {error}");
        }
    }

    #[test]
    fn only_sub_add_may_be_run() {
        assert_eq!(
            parse_sub_add(r#"["sub-add","/tmp/a.srt"]"#).expect("sub-add"),
            vec!["sub-add".to_owned(), "/tmp/a.srt".to_owned()]
        );
        for refused in [
            r#"["quit"]"#,
            r#"["sub-add","/tmp/a.srt","select"]"#,
            r#"["script-message","x"]"#,
            r#"["sub-add",""]"#,
            r#"["sub-add","https://evil.test/s.srt"]"#,
            r#"["sub-add","file://https://evil.test/s.srt"]"#,
            r#"["sub-add","file://evil.test/s.srt"]"#,
            r#"["sub-add","-"]"#,
            r#""sub-add""#,
            "not json",
        ] {
            assert!(parse_sub_add(refused).is_err(), "{refused} must be refused");
        }
    }

    #[test]
    fn loop_file_values_follow_libmpv() {
        for value in ["inf", "no", "force", "yes", "0", "3"] {
            assert!(is_valid_loop_file(value), "{value}");
        }
        for value in ["never", "-1", "", "infinity"] {
            assert!(!is_valid_loop_file(value), "{value}");
        }
    }
}
