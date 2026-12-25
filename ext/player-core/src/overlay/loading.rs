//! The buffering spinner's detector (P1.6, issue #12): "the video's own time
//! standing still while it plays", ported from upstream
//! `gridplayer/widgets/video_block_buffering.py:22-135`.
//!
//! Upstream does not trust the players' own flags — nothing the players report
//! covers a seek waiting on the network across every output — so it watches
//! the time. A wait shows once the time has not moved for **1 s** of wall
//! clock, or for **2.5 frames** of the video when that is longer (a 1 fps
//! slideshow is not buffering between its frames), divided by the rate when
//! played slower (`_wait_ms`, `88-95`).
//!
//! Watched only while a video with a time to it is playing: not paused, not
//! stopped, not failed, not a still picture (`_is_watched`, `97-112`), and
//! not until its time has moved at least once (`start`/`note_time`, `42-64`),
//! so a stream whose time never moves is left alone. A cell held within
//! [`STALL_END_MARGIN_MS`] of its loop's end is going round rather than
//! waiting, so the watch starts again instead of the spinner showing
//! (`_stood_still`, `79-84`; the margin is `video_block_recovery.py:49`).
//!
//! The spinner is deliberately **not** part of the overlay's settings: it
//! shows whatever `overlay_show` says, `never` included
//! (`docs/findings/OVERLAY.md`, "The buffering spinner is not part of the
//! overlay's settings").

use serde::{Deserialize, Serialize};

/// Standing still this long of its own time, playing, is waiting
/// (`video_block_buffering.py:24`).
pub const WAIT_SHOWN_AFTER_MS: i64 = 1_000;

/// Or this many of its frames, for a video with few
/// (`video_block_buffering.py:27`).
pub const WAIT_FRAMES: f64 = 2.5;

/// A cell held this close to its loop's end is going round, not waiting: the
/// deadline is re-armed instead of the spinner shown
/// (`video_block_recovery.py:49`, `video_block_buffering.py:79-84`).
pub const STALL_END_MARGIN_MS: i64 = 1_000;

/// What the detector needs to know about the cell at the moment it is asked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StallContext {
    /// Playing a video with a time to it (`_is_watched`).
    pub is_watched: bool,
    /// The video's frame interval in milliseconds (0 when unknown).
    pub ms_per_frame: f64,
    /// The playback rate (`1.0` is normal).
    pub rate: f64,
    /// Now, on the caller's clock.
    pub now_ms: i64,
    /// Where the video's loop ends, in milliseconds (`None`: no length yet).
    /// Upstream's `_stood_still` compares the time with `loop_end`
    /// (`video_block_buffering.py:79-84`), and `loop_end` is the length when
    /// the playlist set no loop (`video_block.py:1466-1476`).
    pub loop_end_ms: Option<i64>,
}

impl Default for StallContext {
    fn default() -> Self {
        Self {
            is_watched: false,
            ms_per_frame: 0.0,
            rate: 1.0,
            now_ms: 0,
            loop_end_ms: None,
        }
    }
}

/// The detector's memory: where the time was, whether it is waiting, and when
/// the wait would show.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StallState {
    /// The last time the player said, `None` before its first move.
    pub last_time_ms: Option<i64>,
    /// The spinner is wanted.
    pub is_waiting: bool,
    /// When the wait would show (`None`: nothing pending).
    pub deadline_ms: Option<i64>,
}

/// Something the detector is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StallEvent {
    /// The player said the time, where the video is now.
    Time {
        /// The video's own time in milliseconds.
        time_ms: i64,
    },
    /// Played again, the rate changed, or it moved on: watch from now
    /// (`watch`, `55-64`).
    PlaybackChanged,
    /// The player let go of it, or it paused (`stop`, `66-70`).
    Stop,
    /// Loaded: watched once the time first moves (`start`, `49-53`).
    Start,
    /// The clock reached the deadline.
    Tick,
}

/// How long it may stand still, by the clock: played faster, no less than the
/// same (`_wait_ms`, `88-95`).
pub fn wait_ms(context: &StallContext) -> i64 {
    let frames_ms = WAIT_FRAMES * context.ms_per_frame.max(0.0);
    let rate = if context.rate > 0.0 {
        context.rate.min(1.0)
    } else {
        1.0
    };

    ((WAIT_SHOWN_AFTER_MS as f64).max(frames_ms) / rate).round() as i64
}

/// Apply one event and answer the next state.
pub fn reduce(state: StallState, event: &StallEvent, context: &StallContext) -> StallState {
    match event {
        StallEvent::Start => StallState::default(),
        StallEvent::Stop => StallState {
            last_time_ms: state.last_time_ms,
            is_waiting: false,
            deadline_ms: None,
        },
        StallEvent::Time { time_ms } => {
            if state.last_time_ms == Some(*time_ms) {
                return state;
            }

            StallState {
                last_time_ms: Some(*time_ms),
                is_waiting: false,
                deadline_ms: if context.is_watched {
                    Some(context.now_ms + wait_ms(context))
                } else {
                    None
                },
            }
        }
        StallEvent::PlaybackChanged => {
            let is_pending = state.last_time_ms.is_some() && context.is_watched;

            StallState {
                last_time_ms: state.last_time_ms,
                is_waiting: false,
                deadline_ms: if is_pending {
                    Some(context.now_ms + wait_ms(context))
                } else {
                    None
                },
            }
        }
        StallEvent::Tick => {
            let Some(deadline) = state.deadline_ms else {
                return state;
            };
            if context.now_ms < deadline {
                return state;
            }

            if !context.is_watched {
                return StallState {
                    last_time_ms: state.last_time_ms,
                    is_waiting: false,
                    deadline_ms: None,
                };
            }

            // Held at the end of its loop, or about to go round: that is not
            // waiting, so the watch starts again (`_stood_still`,
            // `video_block_buffering.py:79-84`). Upstream asks
            // `block.time >= loop_end - STALL_END_MARGIN_MS` with a known
            // length; the tick only runs while the time is standing still, so
            // the last time it moved is where it is now.
            if let Some(loop_end_ms) = context.loop_end_ms.filter(|end| *end > 0) {
                let current_ms = state.last_time_ms.unwrap_or(0);
                if current_ms >= loop_end_ms - STALL_END_MARGIN_MS {
                    return StallState {
                        last_time_ms: state.last_time_ms,
                        is_waiting: false,
                        deadline_ms: Some(context.now_ms + wait_ms(context)),
                    };
                }
            }

            StallState {
                last_time_ms: state.last_time_ms,
                is_waiting: true,
                deadline_ms: None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context(is_watched: bool, now_ms: i64) -> StallContext {
        StallContext {
            is_watched,
            ms_per_frame: 40.0,
            rate: 1.0,
            now_ms,
            loop_end_ms: None,
        }
    }

    fn playing(now_ms: i64) -> StallState {
        reduce(
            StallState::default(),
            &StallEvent::Time { time_ms: 0 },
            &context(true, now_ms),
        )
    }

    #[test]
    fn a_second_of_no_progress_while_playing_shows_the_spinner() {
        let state = playing(0);
        assert_eq!(state.deadline_ms, Some(1_000));

        let early = reduce(state.clone(), &StallEvent::Tick, &context(true, 999));
        assert!(!early.is_waiting);

        let waiting = reduce(early, &StallEvent::Tick, &context(true, 1_000));
        assert!(waiting.is_waiting);
        assert_eq!(waiting.deadline_ms, None);
    }

    #[test]
    fn time_moving_again_clears_the_spinner() {
        let state = reduce(playing(0), &StallEvent::Tick, &context(true, 1_000));
        assert!(state.is_waiting);

        let moved = reduce(state, &StallEvent::Time { time_ms: 1_040 }, &context(true, 1_100));
        assert!(!moved.is_waiting);
        assert_eq!(moved.deadline_ms, Some(2_100));
    }

    #[test]
    fn a_one_frame_a_second_slideshow_waits_for_two_and_a_half_frames() {
        let slideshow = StallContext {
            ms_per_frame: 1_000.0,
            ..context(true, 0)
        };
        let state = reduce(
            StallState::default(),
            &StallEvent::Time { time_ms: 0 },
            &slideshow,
        );

        assert_eq!(state.deadline_ms, Some(2_500));
    }

    #[test]
    fn played_slower_the_wait_stretches() {
        let slow = StallContext {
            rate: 0.5,
            ..context(true, 0)
        };
        let state = reduce(
            StallState::default(),
            &StallEvent::Time { time_ms: 0 },
            &slow,
        );

        assert_eq!(state.deadline_ms, Some(2_000));
    }

    #[test]
    fn played_faster_it_stays_a_second() {
        let fast = StallContext {
            rate: 4.0,
            ..context(true, 0)
        };
        let state = reduce(
            StallState::default(),
            &StallEvent::Time { time_ms: 0 },
            &fast,
        );

        assert_eq!(state.deadline_ms, Some(1_000));
    }

    #[test]
    fn a_paused_or_still_cell_never_waits() {
        let state = playing(0);
        let paused = reduce(state, &StallEvent::Tick, &context(false, 5_000));

        assert!(!paused.is_waiting);
        assert_eq!(paused.deadline_ms, None);
    }

    #[test]
    fn a_time_that_never_moved_is_left_alone() {
        // `Start` and then no time at all: nothing is watched yet.
        let state = StallState::default();
        let watched = reduce(state, &StallEvent::PlaybackChanged, &context(true, 0));
        assert_eq!(watched.deadline_ms, None);

        let ticked = reduce(watched, &StallEvent::Tick, &context(true, 10_000));
        assert!(!ticked.is_waiting);
    }

    #[test]
    fn a_video_held_at_the_end_of_its_loop_goes_round_rather_than_waiting() {
        // `_stood_still` (`video_block_buffering.py:79-84`): within
        // `STALL_END_MARGIN_MS` of `loop_end`, re-arm instead of showing.
        let at_the_end = StallContext {
            loop_end_ms: Some(60_000),
            ..context(true, 0)
        };
        let held = reduce(
            StallState::default(),
            &StallEvent::Time { time_ms: 59_500 },
            &at_the_end,
        );
        assert_eq!(held.deadline_ms, Some(1_000));

        let ticked = reduce(
            held,
            &StallEvent::Tick,
            &StallContext {
                now_ms: 1_000,
                ..at_the_end.clone()
            },
        );
        assert!(!ticked.is_waiting, "a loop wrap is not a wait");
        assert_eq!(ticked.deadline_ms, Some(2_000), "the watch starts again");

        // Far from the end, the same standing still is a wait.
        let early = reduce(
            StallState::default(),
            &StallEvent::Time { time_ms: 10_000 },
            &at_the_end,
        );
        let waiting = reduce(
            early,
            &StallEvent::Tick,
            &StallContext {
                now_ms: 1_000,
                ..at_the_end
            },
        );
        assert!(waiting.is_waiting);
    }

    #[test]
    fn stopping_puts_the_spinner_away() {
        let waiting = reduce(playing(0), &StallEvent::Tick, &context(true, 1_000));
        assert!(waiting.is_waiting);

        let stopped = reduce(waiting, &StallEvent::Stop, &context(false, 1_100));
        assert!(!stopped.is_waiting);
        assert_eq!(stopped.deadline_ms, None);
    }

    #[test]
    fn a_rate_change_restarts_the_watch() {
        let state = playing(0);
        let changed = reduce(state, &StallEvent::PlaybackChanged, &context(true, 600));

        assert_eq!(changed.deadline_ms, Some(1_600));
        assert!(!changed.is_waiting);
    }
}
