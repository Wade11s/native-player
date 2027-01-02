//! The loop of a video: the stretch played over and over, and whether each pass
//! starts somewhere at random (upstream `gridplayer/widgets/video_block_loop.py`
//! and the `loop_start`/`loop_end`/`is_end_a_loop` properties of
//! `gridplayer/widgets/video_block.py:1458-1492`, GPL-3.0-or-later,
//! vzhd1701/gridplayer).
//!
//! **Where the loop ends up taking the video is not here** — that is
//! [`super::time_ahead`]'s mark and the block's `_seek_loop_start`. This module
//! is only how the viewer *sets* the loop, and the two rules that look like
//! bugs until you see them:
//!
//! - **An invalid set point is ignored, not swapped.** `set_start_time`
//!   returns without changing anything when the new start is at or past the
//!   current end, and `set_end_time` does the same when the new end is at or
//!   before the current start (`video_block_loop.py:27,41`). The UI then keeps
//!   the old range, and the viewer sees nothing move — which is the honest
//!   answer, because the alternative (silently swapping A and B) changes what
//!   they asked for.
//! - **A cleared side emits a sentinel share**, not the old value: `0` for the
//!   start and `100.0` for the end, so a two-handle range on the bar collapses
//!   to the full bar (`set_start_time`, line 33; `set_end_time`, line 50).
//!
//! Note the deliberate difference from
//! [`crate::engine::PlayerSession::set_loop_range`]: the session rejects
//! `end < start` with an error, because it is the engine's invariant. This layer
//! validates first and never lets an invalid range reach the session, exactly
//! like upstream's UI-level guard.

use crate::engine::model::VideoEndAction;
use crate::playlist::model::Video;

/// The viewer's loop range and the random-start flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LoopControl {
    /// The video's own `loop_start`, `None` when it has none.
    pub loop_start: Option<i64>,
    /// The video's own `loop_end`, `None` when it has none.
    pub loop_end: Option<i64>,
    /// `is_start_random`: each pass starts somewhere at random.
    pub is_start_random: bool,
}

impl LoopControl {
    /// No loop, no random start.
    pub fn new() -> Self {
        Self::default()
    }

    /// The `loop_start` property: `0` when the video has none.
    pub fn effective_start(&self) -> i64 {
        self.loop_start.unwrap_or(0)
    }

    /// The `loop_end` property: the driver's length when the video has none.
    pub fn effective_end(&self, length_ms: i64) -> i64 {
        self.loop_end.unwrap_or(length_ms)
    }

    /// Whether either side was set: a segment, `start → EOF` when only the
    /// start is.
    pub fn is_segment(&self) -> bool {
        self.loop_start.is_some() || self.loop_end.is_some()
    }

    /// `VideoBlock.is_end_a_loop`: reaching the end here only starts the video
    /// over again.
    pub fn is_end_a_loop(&self, end_action: VideoEndAction) -> bool {
        self.is_segment() || end_action == VideoEndAction::LoopFile
    }

    /// `_share`: a time as a share of the video, `unknown` while its length is
    /// not known yet.
    pub fn share(&self, time_ms: i64, unknown: f64, length_ms: i64) -> f64 {
        if length_ms != 0 {
            time_ms as f64 / length_ms as f64
        } else {
            unknown
        }
    }

    /// `set_start_time`: the new start, or the share the signal emits.
    ///
    /// Ignored (answering `None`) when the new start is at or past the current
    /// end; clearing emits `0`.
    pub fn set_start_time(&mut self, new_time: Option<i64>, length_ms: i64) -> Option<f64> {
        if let (Some(end), Some(start)) = (self.loop_end, new_time)
            && start >= end
        {
            return None;
        }

        self.loop_start = new_time;

        Some(match new_time {
            None => 0.0,
            Some(time) => self.share(time, 0.0, length_ms),
        })
    }

    /// `set_end_time`: the new end, or the share the signal emits.
    ///
    /// Ignored when the new end is at or before the current start; clearing
    /// emits `100.0`.
    pub fn set_end_time(&mut self, new_time: Option<i64>, length_ms: i64) -> Option<f64> {
        if let (Some(start), Some(end)) = (self.loop_start, new_time)
            && end <= start
        {
            return None;
        }

        self.loop_end = new_time;

        Some(match new_time {
            None => 100.0,
            Some(time) => self.share(time, 100.0, length_ms),
        })
    }

    /// `set_start`: the start where the video is now.
    pub fn set_start(&mut self, time_ms: i64, length_ms: i64) -> Option<f64> {
        self.set_start_time(Some(time_ms), length_ms)
    }

    /// `set_end`: the end where the video is now.
    pub fn set_end(&mut self, time_ms: i64, length_ms: i64) -> Option<f64> {
        self.set_end_time(Some(time_ms), length_ms)
    }

    /// `reset`: clear both sides, answering the two emitted shares.
    pub fn reset(&mut self, length_ms: i64) -> (Option<f64>, Option<f64>) {
        let start = self.set_start_time(None, length_ms);
        let end = self.set_end_time(None, length_ms);
        (start, end)
    }

    /// `set_random`: kept even for a stopped or still-loading video, which goes
    /// by it once it plays.
    pub fn set_random(&mut self, is_start_random: bool) {
        self.is_start_random = is_start_random;
    }

    /// `toggle_random`, answering the new flag. Callers check seekability
    /// first, as upstream's `@only_seekable` does.
    pub fn toggle_random(&mut self) -> bool {
        self.is_start_random = !self.is_start_random;
        self.is_start_random
    }

    /// The event action the bridge reports for a change.
    pub fn event_for(&self, emitted_start: Option<f64>, emitted_end: Option<f64>) -> LoopEvent {
        LoopEvent {
            loop_start: self.loop_start,
            loop_end: self.loop_end,
            is_start_random: self.is_start_random,
            share_start: emitted_start,
            share_end: emitted_end,
        }
    }
}

/// The loop after a change: both parameters, the random flag, and the shares
/// the two handler signals would emit (only the one that changed is `Some`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LoopEvent {
    /// The video's own `loop_start`.
    pub loop_start: Option<i64>,
    /// The video's own `loop_end`.
    pub loop_end: Option<i64>,
    /// Whether each pass starts somewhere at random.
    pub is_start_random: bool,
    /// The share `loop_start_change` emitted, if it did.
    pub share_start: Option<f64>,
    /// The share `loop_end_change` emitted, if it did.
    pub share_end: Option<f64>,
}

/// Copy the loop onto a playlist video (the `.gpls` fields
/// `loop_start`/`loop_end`/`is_start_random`, `playlist/model.rs`).
pub fn apply_loop_to_video(control: &LoopControl, video: &mut Video) {
    video.loop_start = control.loop_start;
    video.loop_end = control.loop_end;
    video.is_start_random = control.is_start_random;
}

/// Read a playlist video's loop back (the upstream `Video` model's plain
/// fields; note `loop_start`/`loop_end` are not `session_field`s, so a saved
/// playlist keeps them per video).
pub fn loop_from_video(video: &Video) -> LoopControl {
    LoopControl {
        loop_start: video.loop_start,
        loop_end: video.loop_end,
        is_start_random: video.is_start_random,
    }
}

/// The loop's segment as fractions of the full bar, clamped to `0..=1` and safe
/// on a zero duration (an unknown length draws no highlight).
///
/// Answers `(start_fraction, width_fraction)`.
pub fn loop_range_fractions(
    loop_start: Option<i64>,
    loop_end: Option<i64>,
    duration_ms: i64,
) -> (f64, f64) {
    if duration_ms <= 0 {
        return (0.0, 0.0);
    }
    let duration = duration_ms as f64;
    let start = loop_start.unwrap_or(0).max(0) as f64 / duration;
    let end = loop_end.unwrap_or(duration_ms).max(0) as f64 / duration;
    let start = start.clamp(0.0, 1.0);
    let end = end.clamp(0.0, 1.0);
    (start, (end - start).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LENGTH: i64 = 2000;

    #[test]
    fn an_invalid_start_is_ignored_rather_than_swapped() {
        let mut control = LoopControl {
            loop_end: Some(1000),
            ..LoopControl::new()
        };
        assert_eq!(control.set_start_time(Some(1500), LENGTH), None);
        assert_eq!(control.loop_start, None, "the old range stays");
        // A valid one lands, and emits its share of the video.
        assert_eq!(control.set_start_time(Some(500), LENGTH), Some(0.25));
        assert_eq!(control.loop_start, Some(500));
    }

    #[test]
    fn an_invalid_end_is_ignored_and_clearing_emits_the_sentinels() {
        let mut control = LoopControl {
            loop_start: Some(500),
            ..LoopControl::new()
        };
        assert_eq!(control.set_end_time(Some(200), LENGTH), None);
        assert_eq!(control.loop_end, None);

        assert_eq!(control.set_end_time(Some(2000), LENGTH), Some(1.0));
        assert_eq!(control.loop_end, Some(2000));

        let (start_share, end_share) = control.reset(LENGTH);
        assert_eq!(start_share, Some(0.0), "clear emits 0 for the start");
        assert_eq!(end_share, Some(100.0), "clear emits 100 for the end");
        assert_eq!(control.loop_start, None);
        assert_eq!(control.loop_end, None);
    }

    #[test]
    fn the_effective_bounds_default_to_the_start_and_the_length() {
        let control = LoopControl::new();
        assert_eq!(control.effective_start(), 0);
        assert_eq!(control.effective_end(10_000), 10_000);
        let control = LoopControl {
            loop_start: Some(400),
            loop_end: Some(1000),
            ..LoopControl::new()
        };
        assert_eq!(control.effective_start(), 400);
        assert_eq!(control.effective_end(10_000), 1000);
    }

    #[test]
    fn a_segment_is_a_loop_whatever_the_end_action_says() {
        let plain = LoopControl::new();
        assert!(!plain.is_end_a_loop(VideoEndAction::Pause));
        assert!(plain.is_end_a_loop(VideoEndAction::LoopFile));

        let start_only = LoopControl {
            loop_start: Some(500),
            ..LoopControl::new()
        };
        assert!(start_only.is_end_a_loop(VideoEndAction::Pause));
        assert!(start_only.is_segment());
    }

    #[test]
    fn set_start_and_set_end_use_the_blocks_own_time() {
        let mut control = LoopControl::new();
        assert_eq!(control.set_start(400, LENGTH), Some(0.2));
        assert_eq!(control.loop_start, Some(400));
        assert_eq!(control.set_end(1200, LENGTH), Some(0.6));
        assert_eq!(control.loop_end, Some(1200));
    }

    #[test]
    fn the_random_flag_toggles_and_survives_an_unseekable_video() {
        let mut control = LoopControl::new();
        assert!(!control.is_start_random);
        assert!(control.toggle_random());
        assert!(!control.toggle_random());
        control.set_random(true);
        assert!(control.is_start_random);
    }

    #[test]
    fn a_share_of_an_unknown_length_is_the_sentinel() {
        let control = LoopControl::new();
        assert_eq!(control.share(500, 0.0, 0), 0.0);
        assert_eq!(control.share(500, 100.0, 0), 100.0);
    }

    #[test]
    fn the_fractions_are_clamped_and_safe_on_a_zero_duration() {
        assert_eq!(loop_range_fractions(None, None, 0), (0.0, 0.0));
        assert_eq!(loop_range_fractions(Some(0), Some(1000), 2000), (0.0, 0.5));
        assert_eq!(
            loop_range_fractions(Some(500), Some(1500), 2000),
            (0.25, 0.5)
        );
        // A hand-edited range beyond the file is clamped, never negative.
        let (start, width) = loop_range_fractions(Some(3000), None, 2000);
        assert_eq!((start, width), (1.0, 0.0));
        // An end before the start draws nothing rather than a negative width.
        let (start, width) = loop_range_fractions(Some(1500), Some(500), 2000);
        assert_eq!((start, width), (0.75, 0.0));
    }

    #[test]
    fn the_loop_round_trips_through_the_playlist_model() {
        // A real parsed video: the `.gpls` fields are the ones the codec keeps.
        let dir = tempfile::tempdir().expect("a temp dir");
        let file = dir.path().join("clip.mp4");
        std::fs::write(&file, b"fixture").expect("the fixture file");
        let text = serde_json::json!({
            "format": "gridplayer-playlist",
            "videos": [{ "uri": crate::playlist::uri::path_to_uri(&file) }]
        })
        .to_string();
        let document = crate::playlist::codec::inspect_text(&text).expect("a playlist");
        let mut video = document
            .playlist
            .videos
            .into_iter()
            .next()
            .expect("one video");
        let control = LoopControl {
            loop_start: Some(400),
            loop_end: Some(1000),
            is_start_random: true,
        };
        apply_loop_to_video(&control, &mut video);
        assert_eq!(video.loop_start, Some(400));
        assert_eq!(video.loop_end, Some(1000));
        assert!(video.is_start_random);
        assert_eq!(loop_from_video(&video), control);
    }
}
