//! Exact seeking, the half-frame offset, and the forward key-frame guard
//! (upstream `gridplayer/widgets/video_frame_mpv.py:625-655` and
//! `gridplayer/mpv_player/player.py:1176-1295`, GPL-3.0-or-later,
//! vzhd1701/gridplayer).
//!
//! Three upstream facts shape this module, and each one is checked against the
//! golden oracle in `tests/loop_seek_oracle.rs`:
//!
//! 1. **`SeekPrecision` decides which seeks may land on a key frame.** Under
//!    `exact` every seek is exact; under `exact_marks` only the viewer's own
//!    seeks (`SeekAim::Hand`) may be fast; under `fast` a typed-in time
//!    (`SeekAim::Mark`) may be fast too. Loops, sync, a place put back and
//!    frame steps are always exact (`_FAST_SEEK_AIMS`,
//!    `video_frame_mpv.py:66-71`).
//! 2. **An exact seek aims half a frame back.** mpv goes to the first frame at
//!    or after a time, where a time means the frame it is in; half a frame back
//!    makes it the frame nearest the time, and for the middle of a frame — which
//!    is where a frame step aims — that very frame (`set_time`, line 642;
//!    `_half_frame_ms`, line 651).
//! 3. **A forward key-frame seek is guarded.** mpv turns one that would land
//!    behind into the start of the file ("with no key frame after, mpv went to
//!    the start", `docs/findings/MPV.md` "Turned down"). Upstream arms a
//!    callback on a forward key-frame seek and, once, when the landing is not
//!    past where it started, sends the exact seek instead
//!    (`seek_key_frame` line 1181, `_check_forward_seek` line 1280). That is
//!    the rule that keeps a fast seek near the end from wrapping to `00:00`.
//!
//! The tricky part is the frame-step branch: `NEXT_FRAME`/`PREVIOUS_FRAME`
//! return **before** the driver's own time is updated, because the player's
//! frames are the truth about where it landed (`set_time` line 628).

use serde::{Deserialize, Serialize};

/// The global setting that picks the seek precision (upstream
/// `settings.py:99`, a **global** key, not a `playlist/` override).
pub const SEEK_PRECISION_SETTING_KEY: &str = "player/mpv_seek_precision";

/// The upstream default: exact (`SeekPrecision.EXACT`).
pub const SEEK_PRECISION_DEFAULT: SeekPrecision = SeekPrecision::Exact;

/// The three seek step slots, in seconds in the settings (upstream
/// `playlist/seek_step_*`), converted to milliseconds by
/// `seek_step_ms(seconds)`.
pub const SEEK_STEP_KEYS: [(&str, &str); 3] = [
    ("short", "playlist/seek_step_short"),
    ("medium", "playlist/seek_step_medium"),
    ("long", "playlist/seek_step_long"),
];

/// Which seeks land on the very frame asked for, where the driver has a choice
/// (upstream `SeekPrecision`, `params/static.py:655`; the values are the
/// setting's strings).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeekPrecision {
    /// Every seek is exact (the default).
    Exact,
    /// Only a bookmark, chapter or typed-in time stays exact: the viewer's own
    /// seeks may land on a key frame.
    ExactMarks,
    /// The viewer's seeks and a typed-in time may land on a key frame.
    Fast,
}

impl SeekPrecision {
    /// The upstream setting string (`exact`, `exact_marks`, `fast`).
    pub fn as_str(self) -> &'static str {
        match self {
            SeekPrecision::Exact => "exact",
            SeekPrecision::ExactMarks => "exact_marks",
            SeekPrecision::Fast => "fast",
        }
    }

    /// Parse a setting string; `None` for anything else (the setting keeps its
    /// default then).
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "exact" => Some(SeekPrecision::Exact),
            "exact_marks" => Some(SeekPrecision::ExactMarks),
            "fast" => Some(SeekPrecision::Fast),
            _ => None,
        }
    }

    /// Whether `aim` may land on a key frame under this precision
    /// (`_FAST_SEEK_AIMS`).
    pub fn is_fast_aim(self, aim: SeekAim) -> bool {
        match self {
            SeekPrecision::Exact => false,
            SeekPrecision::ExactMarks => aim == SeekAim::Hand,
            SeekPrecision::Fast => aim == SeekAim::Hand || aim == SeekAim::Mark,
        }
    }
}

impl Default for SeekPrecision {
    fn default() -> Self {
        SEEK_PRECISION_DEFAULT
    }
}

/// What a seek is for, which says how exact it has to be (upstream `SeekAim`,
/// `params/static.py:713`; an internal enum, **never** persisted in a `.gpls`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SeekAim {
    /// Other videos following one, a loop, a skip, a place put back.
    #[serde(rename = "EXACT")]
    Exact,
    /// A bookmark, a chapter, a time typed in.
    #[serde(rename = "MARK")]
    Mark,
    /// The bar, a seek key, a random place.
    #[serde(rename = "HAND")]
    Hand,
    /// A frame step forward.
    #[serde(rename = "NEXT_FRAME")]
    NextFrame,
    /// A frame step back.
    #[serde(rename = "PREVIOUS_FRAME")]
    PreviousFrame,
}

impl SeekAim {
    /// The upstream enum name (`EXACT`, `MARK`, `HAND`, `NEXT_FRAME`,
    /// `PREVIOUS_FRAME`): the oracle's `aim_name` and the bridge's string.
    pub fn name(self) -> &'static str {
        match self {
            SeekAim::Exact => "EXACT",
            SeekAim::Mark => "MARK",
            SeekAim::Hand => "HAND",
            SeekAim::NextFrame => "NEXT_FRAME",
            SeekAim::PreviousFrame => "PREVIOUS_FRAME",
        }
    }

    /// Parse an upstream enum name; `None` for anything else.
    pub fn from_name(text: &str) -> Option<Self> {
        match text {
            "EXACT" | "exact" => Some(SeekAim::Exact),
            "MARK" | "mark" => Some(SeekAim::Mark),
            "HAND" | "hand" => Some(SeekAim::Hand),
            "NEXT_FRAME" | "next_frame" => Some(SeekAim::NextFrame),
            "PREVIOUS_FRAME" | "previous_frame" => Some(SeekAim::PreviousFrame),
            _ => None,
        }
    }

    /// The upstream `value` (its `Enum` ordinal `1..=5`, for logs and the
    /// oracle's `aim_value` only; never persisted).
    pub fn value(self) -> u8 {
        match self {
            SeekAim::Exact => 1,
            SeekAim::Mark => 2,
            SeekAim::Hand => 3,
            SeekAim::NextFrame => 4,
            SeekAim::PreviousFrame => 5,
        }
    }

    /// The frame-step direction, for the two frame aims.
    pub fn frame_step(self) -> Option<i32> {
        match self {
            SeekAim::NextFrame => Some(1),
            SeekAim::PreviousFrame => Some(-1),
            _ => None,
        }
    }

    /// The aim a manually dispatched command gets, from upstream's
    /// `_MANUAL_SEEK_AIMS` (`video_block.py:160`): the bar, a seek key and a
    /// random place are the viewer's own (`HAND`); a time typed in is a `MARK`.
    ///
    /// `None` means "not one of the manual seeks": a loop, a sync, a place put
    /// back and a frame step pass their own aim and stay exact.
    pub fn for_command(command: &str) -> Option<Self> {
        match command {
            "seek_percent" | "seek_shift_percent" | "seek_step" | "seek_random" => {
                Some(SeekAim::Hand)
            }
            "seek" => Some(SeekAim::Mark),
            _ => None,
        }
    }

    /// [`SeekAim::for_command`] with upstream's `EXACT` fallback for anything
    /// that is not a manual seek.
    pub fn for_command_or_exact(command: &str) -> Self {
        SeekAim::for_command(command).unwrap_or(SeekAim::Exact)
    }
}

/// One driver call the block's `set_time` makes, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum SeekCall {
    /// `MpvPlayer.step_frame(direction)`: the player goes by its own frames.
    StepFrame(i32),
    /// `MpvPlayer.seek_key_frame(at_s, exact_s, from_s)`.
    SeekKeyFrame {
        /// Where the key frame at or before this is wanted, in seconds.
        at_s: f64,
        /// The exact fallback target, in seconds (half a frame back).
        exact_s: f64,
        /// Where it was going from, in seconds, when known.
        from_s: Option<f64>,
    },
    /// `MpvPlayer.seek_exact(at_s)`.
    SeekExact {
        /// Where to land, in seconds (half a frame back).
        at_s: f64,
    },
}

/// What `set_time` did: the calls it made and the driver's own time afterwards.
#[derive(Debug, Clone, PartialEq)]
pub struct SetTimePlan {
    /// The calls, in order.
    pub calls: Vec<SeekCall>,
    /// `_time_ms` after the call: unchanged on the frame-step branch.
    pub next_time_ms: Option<i64>,
}

/// Half a frame in milliseconds (`_half_frame_ms`): `500 / fps`, or `0` when
/// the frame rate is unknown.
pub fn half_frame_ms(fps: Option<f64>) -> f64 {
    match fps {
        Some(fps) if fps > 0.0 && fps.is_finite() => 500.0 / fps,
        _ => 0.0,
    }
}

/// Port of `VideoFrameMpv.set_time` (verbatim order).
///
/// A frame-step aim returns **before** the time is updated: the player's own
/// frames say where it landed (`video_frame_mpv.py:628-631`).
pub fn plan_set_time(
    precision: SeekPrecision,
    aim: SeekAim,
    seek_ms: i64,
    prev_time_ms: Option<i64>,
    fps: Option<f64>,
) -> SetTimePlan {
    if let Some(direction) = aim.frame_step() {
        return SetTimePlan {
            calls: vec![SeekCall::StepFrame(direction)],
            next_time_ms: prev_time_ms,
        };
    }

    // mpv goes to the first frame at or after a time, where a time here means
    // the frame it is in. Half a frame back makes it the frame nearest to the
    // time (upstream sets `_time_ms` before this branch).
    let exact_s = (seek_ms as f64 - half_frame_ms(fps)).max(0.0) / 1000.0;

    let calls = if precision.is_fast_aim(aim) {
        vec![SeekCall::SeekKeyFrame {
            at_s: seek_ms as f64 / 1000.0,
            exact_s,
            from_s: prev_time_ms.map(|ms| ms as f64 / 1000.0),
        }]
    } else {
        vec![SeekCall::SeekExact { at_s: exact_s }]
    };

    SetTimePlan {
        calls,
        next_time_ms: Some(seek_ms),
    }
}

/// A seek command's argv for libmpv: `["seek", seconds, flags]`, with the
/// shortest round-trip text for the seconds.
///
/// Upstream passes the float through python-mpv, which formats it as a C
/// double; forcing three decimals (what `RealMpvBackend::seek_absolute_ms`
/// does for whole milliseconds) would round a half-frame offset such as
/// `0.983316…` to `0.983` and lose the very precision an exact frame seek
/// needs. Rust's `f64` `Display` gives the shortest text that parses back to
/// the same value (`0.006`, `11.95`, `12`).
pub fn seek_command_argv(at_s: f64, flags: &str) -> Vec<String> {
    vec!["seek".to_owned(), seconds_text(at_s), flags.to_owned()]
}

/// The shortest round-trip text of a time in seconds.
pub fn seconds_text(seconds: f64) -> String {
    let text = seconds.to_string();
    if text == "-0" { "0".to_owned() } else { text }
}

/// The flags of an exact seek (upstream `seek_exact`).
pub const FLAGS_ABSOLUTE_EXACT: &str = "absolute+exact";
/// The flags of a key-frame seek (upstream `seek_key_frame`).
pub const FLAGS_ABSOLUTE_KEYFRAMES: &str = "absolute+keyframes";
/// The flags of a forward frame step (upstream `_send_step`,
/// `player.py:1248`: `seek 0.006 relative+exact`, never mpv's `frame-step`).
pub const FLAGS_RELATIVE_EXACT: &str = "relative+exact";
/// A forward frame step's delta in seconds (upstream `_NEXT_FRAME_S`).
pub const NEXT_FRAME_S: f64 = 0.006;
/// A step's give-up timeout in seconds (upstream `_STEP_GIVE_UP_S`).
pub const STEP_GIVE_UP_S: f64 = 5.0;
/// The interval between time reports in milliseconds (upstream
/// `TIME_REPORT_MS`).
pub const TIME_REPORT_MS: i64 = 200;

/// How long the viewer's seek waits for the one before it (upstream
/// `SEEK_HOLD_MAX_MS`, `video_block.py:144`).
pub const SEEK_HOLD_MAX_MS: i64 = 1_000;

/// The same while paused, where a player may report no time at all (upstream
/// `SEEK_HOLD_PAUSED_MS`).
pub const SEEK_HOLD_PAUSED_MS: i64 = 300;

/// A time from before a seek, reported after it, can be a little short of where
/// the video was taken to be (upstream `SEEK_FROM_SHORT_MS`).
pub const SEEK_FROM_SHORT_MS: i64 = 50;

/// A seek counts as made once the time is about where it went: a file lands a
/// frame or so short, a stream seconds short (upstream `SEEK_MADE_SHORT_MS`).
pub const SEEK_MADE_SHORT_MS: i64 = 1_000;

/// `VideoBlock._is_seek_made`: whether a reported time means the seek to
/// `target_ms` has landed.
///
/// The window is upstream's, and it is deliberately loose: a paused player may
/// report the time it had before the seek (a little short of the target), and
/// a stream lands seconds short. It is only there to tell "the time is the
/// seek's doing" from "the seek is still on its way", never to measure landing
/// accuracy.
pub fn is_seek_made(reported_ms: i64, target_ms: i64, rate: f64) -> bool {
    let played_ms = SEEK_HOLD_MAX_MS as f64 * rate.max(1.0);
    let delta = reported_ms - target_ms;
    delta >= -SEEK_MADE_SHORT_MS && delta as f64 <= played_ms
}

/// One frame-step command the player sends.
#[derive(Debug, Clone, PartialEq)]
pub enum StepCommand {
    /// A forward step: `seek 0.006 relative+exact` (never mpv's own
    /// `frame-step`, which plays the frame for as long as it lasts).
    Seek {
        /// The delta in seconds.
        at_s: f64,
        /// The seek flags.
        flags: &'static str,
    },
    /// A backward step: mpv's own `frame-back-step`.
    FrameBackStep,
}

impl StepCommand {
    /// The argv for libmpv; `None` for `frame-back-step`, which the backend
    /// sends through its own method (it is not a `seek`).
    pub fn seek_argv(&self) -> Option<Vec<String>> {
        match self {
            StepCommand::Seek { at_s, flags } => Some(seek_command_argv(*at_s, flags)),
            StepCommand::FrameBackStep => None,
        }
    }
}

/// One command the driver sent: a `seek` argv minus the command name.
#[derive(Debug, Clone, PartialEq)]
pub struct SeekIssued {
    /// The target, in seconds, as the float mpv is given.
    pub at_s: f64,
    /// The seek flags.
    pub flags: &'static str,
}

impl SeekIssued {
    /// The argv for libmpv (`["seek", seconds, flags]`).
    pub fn argv(&self) -> Vec<String> {
        seek_command_argv(self.at_s, self.flags)
    }
}

/// The pure port of the `MpvPlayer` seek commands and the forward key-frame
/// guard (`player.py:1176-1295`).
///
/// It owns no player: it decides what to command and answers the argv, so the
/// engine's `PlayerSession` sends it under its own lock
/// (`engine/session.rs`'s `command`) and `cargo test` proves the ordering with
/// no libmpv.
#[derive(Debug, Clone, Default)]
pub struct MpvSeekDriver {
    /// `_seeks_made`: every seek and step gets the next number.
    seeks_made: u64,
    /// `_forward_seek`: `(from_s, exact_s)`, armed by the command callback.
    forward_seek: Option<(f64, f64)>,
    /// The `(seek_no, (from_s, exact_s))` a command callback is waiting for.
    pending_forward: Option<(u64, (f64, f64))>,
}

impl MpvSeekDriver {
    /// A driver that has sent nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// How many seeks and steps were made (`_seeks_made`).
    pub fn seeks_made(&self) -> u64 {
        self.seeks_made
    }

    /// The armed forward guard (`_forward_seek`), if any.
    pub fn forward_seek(&self) -> Option<(f64, f64)> {
        self.forward_seek
    }

    /// `seek_exact`: one `absolute+exact` seek, and the forward guard drops.
    pub fn seek_exact(&mut self, at_s: f64) -> Vec<SeekIssued> {
        self.seeks_made += 1;
        self.forward_seek = None;
        self.pending_forward = None;
        vec![SeekIssued {
            at_s,
            flags: FLAGS_ABSOLUTE_EXACT,
        }]
    }

    /// `seek_key_frame`: a key-frame seek, with the forward guard armed only
    /// when it may land behind where it started.
    pub fn seek_key_frame(&mut self, at_s: f64, exact_s: f64, from_s: Option<f64>) -> Vec<SeekIssued> {
        self.seeks_made += 1;
        self.forward_seek = None;
        self.pending_forward = None;

        let issued = vec![SeekIssued {
            at_s,
            flags: FLAGS_ABSOLUTE_KEYFRAMES,
        }];

        match from_s {
            // Backwards, or nowhere: the key frame is the answer.
            None => issued,
            Some(from_s) if at_s <= from_s => issued,
            // Forwards: mpv goes to the start when no key frame follows, so the
            // landing has to be checked (`player.py:1200`).
            Some(from_s) => {
                self.pending_forward = Some((self.seeks_made, (from_s, exact_s)));
                issued
            }
        }
    }

    /// `_on_forward_seek_taken`: mpv took the command. Only the last seek made
    /// counts, and only when it succeeded.
    pub fn on_command_taken(&mut self, seek_no: u64, ok: bool) {
        if !ok {
            return;
        }
        if let Some((pending_no, forward)) = self.pending_forward
            && pending_no == seek_no
            && seek_no == self.seeks_made
        {
            self.forward_seek = Some(forward);
        }
    }

    /// The same, for the command just made: what the oracle harness does with
    /// `finish_last_command(error)`.
    pub fn finish_last_command(&mut self, ok: bool) {
        let seek_no = self.seeks_made;
        self.on_command_taken(seek_no, ok);
    }

    /// Disarm the forward guard without touching the seek numbering.
    ///
    /// Upstream's guard dies on every seek because every seek runs through
    /// `seek_exact`/`seek_key_frame` (`player.py:1179,1195`), which clear it.
    /// The loop jump here is an engine-level `seek_absolute_ms` (a whole-ms
    /// exact seek), so it clears the guard through this instead of renumbering
    /// the driver.
    pub fn clear_forward_seek(&mut self) {
        self.forward_seek = None;
        self.pending_forward = None;
    }

    /// `_check_forward_seek`: once, if a forward key-frame seek landed at or
    /// before where it started, go there exactly instead.
    ///
    /// `landed_s` is mpv's `time-pos` at the landing; `None` (no position yet)
    /// sends nothing.
    pub fn check_forward_seek(&mut self, landed_s: Option<f64>) -> Vec<SeekIssued> {
        let forward_seek = self.forward_seek.take();

        let Some((from_s, exact_s)) = forward_seek else {
            return Vec::new();
        };

        match landed_s {
            Some(landed_s) if landed_s <= from_s => vec![SeekIssued {
                at_s: exact_s,
                flags: FLAGS_ABSOLUTE_EXACT,
            }],
            _ => Vec::new(),
        }
    }

    /// The step command `_send_step` sends: a forward step is
    /// `seek 0.006 relative+exact` (mpv's own `frame-step` plays the frame),
    /// a backward one is `frame-back-step`.
    ///
    /// Answers the seek number the step was given and the argv, `None` for the
    /// argv of the backward command (it is not a `seek`).
    pub fn send_step(&mut self, direction: i32) -> (u64, Option<SeekIssued>) {
        self.seeks_made += 1;
        self.forward_seek = None;
        if direction > 0 {
            (
                self.seeks_made,
                Some(SeekIssued {
                    at_s: NEXT_FRAME_S,
                    flags: FLAGS_RELATIVE_EXACT,
                }),
            )
        } else {
            (self.seeks_made, None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seek_counts_as_made_within_upstreams_window() {
        // Exactly upstream: -1000..=+1000 ms at rate 1.0, and further ahead at a
        // faster rate.
        assert!(is_seek_made(1_000, 1_000, 1.0));
        assert!(is_seek_made(0, 1_000, 1.0), "a little short still counts");
        assert!(is_seek_made(2_000, 1_000, 1.0));
        assert!(!is_seek_made(-1, 1_000, 1.0), "far behind is still on its way");
        assert!(!is_seek_made(2_001, 1_000, 1.0));
        assert!(is_seek_made(4_900, 1_000, 4.0), "4x plays 4 s in the window");
        assert!(!is_seek_made(5_100, 1_000, 4.0));
    }

    #[test]
    fn the_setting_key_and_default_are_upstreams() {
        assert_eq!(SEEK_PRECISION_SETTING_KEY, "player/mpv_seek_precision");
        assert_eq!(SEEK_PRECISION_DEFAULT, SeekPrecision::Exact);
        assert_eq!(SEEK_PRECISION_DEFAULT.as_str(), "exact");
        assert_eq!(TIME_REPORT_MS, 200);
        assert_eq!(NEXT_FRAME_S, 0.006);
        assert_eq!(STEP_GIVE_UP_S, 5.0);
        assert_eq!(
            SEEK_STEP_KEYS,
            [
                ("short", "playlist/seek_step_short"),
                ("medium", "playlist/seek_step_medium"),
                ("long", "playlist/seek_step_long"),
            ]
        );
    }

    #[test]
    fn every_precision_string_round_trips_and_unknown_ones_are_none() {
        for value in [
            SeekPrecision::Exact,
            SeekPrecision::ExactMarks,
            SeekPrecision::Fast,
        ] {
            assert_eq!(SeekPrecision::parse(value.as_str()), Some(value));
        }
        assert_eq!(SeekPrecision::parse("Exact"), None);
        assert_eq!(SeekPrecision::parse("keyframe"), None);
    }

    #[test]
    fn the_fast_aim_table_matches_upstream() {
        assert!(!SeekPrecision::Exact.is_fast_aim(SeekAim::Hand));
        assert!(!SeekPrecision::Exact.is_fast_aim(SeekAim::Mark));
        assert!(SeekPrecision::ExactMarks.is_fast_aim(SeekAim::Hand));
        assert!(!SeekPrecision::ExactMarks.is_fast_aim(SeekAim::Mark));
        assert!(SeekPrecision::Fast.is_fast_aim(SeekAim::Hand));
        assert!(SeekPrecision::Fast.is_fast_aim(SeekAim::Mark));
        // A frame step is never a key-frame seek: the driver steps instead.
        assert!(!SeekPrecision::Fast.is_fast_aim(SeekAim::NextFrame));
    }

    #[test]
    fn a_manual_seek_command_gets_the_viewers_aim() {
        // `_MANUAL_SEEK_AIMS`, `video_block.py:160`.
        assert_eq!(SeekAim::for_command("seek_percent"), Some(SeekAim::Hand));
        assert_eq!(
            SeekAim::for_command("seek_shift_percent"),
            Some(SeekAim::Hand)
        );
        assert_eq!(SeekAim::for_command("seek_step"), Some(SeekAim::Hand));
        assert_eq!(SeekAim::for_command("seek_random"), Some(SeekAim::Hand));
        assert_eq!(SeekAim::for_command("seek"), Some(SeekAim::Mark));
        // A loop, a sync or a place put back is not a manual seek.
        assert_eq!(SeekAim::for_command("loop.reset"), None);
        assert_eq!(SeekAim::for_command_or_exact("loop.reset"), SeekAim::Exact);
        assert_eq!(SeekAim::for_command_or_exact("seek_step"), SeekAim::Hand);
    }

    #[test]
    fn every_aim_name_round_trips_with_its_upstream_value() {
        for (aim, value) in [
            (SeekAim::Exact, 1),
            (SeekAim::Mark, 2),
            (SeekAim::Hand, 3),
            (SeekAim::NextFrame, 4),
            (SeekAim::PreviousFrame, 5),
        ] {
            assert_eq!(SeekAim::from_name(aim.name()), Some(aim));
            assert_eq!(aim.value(), value);
        }
        assert_eq!(SeekAim::from_name("bogus"), None);
    }

    #[test]
    fn an_exact_seek_takes_half_a_frame_off() {
        // fps 25: half a frame is 20 ms, so 1000 ms is sought at 0.98 s.
        let plan = plan_set_time(SeekPrecision::Exact, SeekAim::Hand, 1000, None, Some(25.0));
        assert_eq!(
            plan.calls,
            vec![SeekCall::SeekExact { at_s: 0.98 }]
        );
        assert_eq!(plan.next_time_ms, Some(1000));

        // No known frame rate: no offset at all.
        let plan = plan_set_time(SeekPrecision::Exact, SeekAim::Exact, 1000, None, None);
        assert_eq!(plan.calls, vec![SeekCall::SeekExact { at_s: 1.0 }]);
    }

    #[test]
    fn a_frame_aim_steps_the_player_and_keeps_the_old_time() {
        let plan = plan_set_time(
            SeekPrecision::Fast,
            SeekAim::NextFrame,
            500,
            Some(480),
            Some(60.0),
        );
        assert_eq!(plan.calls, vec![SeekCall::StepFrame(1)]);
        assert_eq!(plan.next_time_ms, Some(480));

        let plan = plan_set_time(
            SeekPrecision::Fast,
            SeekAim::PreviousFrame,
            500,
            Some(480),
            Some(60.0),
        );
        assert_eq!(plan.calls, vec![SeekCall::StepFrame(-1)]);
        assert_eq!(plan.next_time_ms, Some(480));
    }

    #[test]
    fn a_forward_keyframe_seek_that_lands_behind_falls_back_to_exact_once() {
        let mut driver = MpvSeekDriver::new();
        let issued = driver.seek_key_frame(12.0, 11.95, Some(10.0));
        assert_eq!(
            issued[0].argv(),
            vec!["seek".to_owned(), "12".to_owned(), "absolute+keyframes".to_owned()]
        );
        driver.finish_last_command(true);
        assert_eq!(driver.forward_seek(), Some((10.0, 11.95)));

        let fallback = driver.check_forward_seek(Some(0.0));
        assert_eq!(
            fallback[0].argv(),
            vec![
                "seek".to_owned(),
                "11.95".to_owned(),
                "absolute+exact".to_owned()
            ]
        );
        assert!(driver.check_forward_seek(Some(0.0)).is_empty(), "once only");
    }

    #[test]
    fn a_backward_or_unstarted_keyframe_seek_arms_nothing() {
        let mut driver = MpvSeekDriver::new();
        driver.seek_key_frame(5.0, 4.95, Some(10.0));
        driver.finish_last_command(true);
        assert_eq!(driver.forward_seek(), None);
        assert!(driver.check_forward_seek(Some(1.0)).is_empty());

        let mut driver = MpvSeekDriver::new();
        driver.seek_key_frame(5.0, 4.95, None);
        driver.finish_last_command(true);
        assert_eq!(driver.forward_seek(), None);
    }

    #[test]
    fn a_failed_command_never_arms_the_forward_guard() {
        let mut driver = MpvSeekDriver::new();
        driver.seek_key_frame(12.0, 11.95, Some(10.0));
        driver.finish_last_command(false);
        assert_eq!(driver.forward_seek(), None);
        assert!(driver.check_forward_seek(Some(0.0)).is_empty());
    }

    #[test]
    fn the_seconds_text_is_the_shortest_round_trip() {
        assert_eq!(seconds_text(12.0), "12");
        assert_eq!(seconds_text(0.006), "0.006");
        assert_eq!(seconds_text(11.95), "11.95");
        assert_eq!(seconds_text(-0.0), "0");
        // The half-frame offset survives, which `{:.3}` would round away.
        let exact = (1000.0 - half_frame_ms(Some(29.97))) / 1000.0;
        let text = seconds_text(exact);
        assert_eq!(text.parse::<f64>().expect("a float"), exact);
        assert!(text.len() > 6, "more than three decimals: {text}");
    }

    #[test]
    fn a_forward_step_is_a_relative_exact_seek_and_a_back_step_is_mpvs_own() {
        let mut driver = MpvSeekDriver::new();
        let (no, issued) = driver.send_step(1);
        assert_eq!(no, 1);
        assert_eq!(
            issued.expect("a seek").argv(),
            vec![
                "seek".to_owned(),
                "0.006".to_owned(),
                "relative+exact".to_owned()
            ]
        );
        let (no, issued) = driver.send_step(-1);
        assert_eq!(no, 2);
        assert!(issued.is_none(), "`frame-back-step` is not a seek");
    }
}
