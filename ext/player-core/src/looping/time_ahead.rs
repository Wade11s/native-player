//! The loop's end on time, not at the next report (upstream
//! `gridplayer/widgets/video_block_time_ahead.py`, GPL-3.0-or-later,
//! vzhd1701/gridplayer).
//!
//! The players report their time a few times a second: libmpv every
//! `TIME_REPORT_MS = 200` ms (upstream `mpv_player/player.py:135`). Checking the
//! loop's end only on a report lets a loop play up to half a report past its
//! end. With a mark due before the next report would come, a single-shot timer
//! goes off at the moment it is reached, worked out from the last report and
//! the rate; the block then checks the mark (`VideoBlock.reach_time`,
//! `video_block.py:1787`). Any report, seek, pause, change of rate or of video
//! puts it off, and so does a report that came late: the video may have stopped
//! to buffer, and acting on where it *would* be by now would loop or skip
//! early.
//!
//! This type is the pure state machine: the clock is an argument
//! (`now_s: f64`, monotonic seconds from an [`std::time::Instant`] epoch in
//! production, exact floats in the oracle test), never read inside. Nothing
//! here starts a thread or touches libmpv; [`super::timer_worker`] owns the
//! one worker that waits for the timeout this type computes.
//!
//! Upstream rules kept verbatim, because each one is a real behaviour change:
//!
//! - the overdue check uses `max(gaps_s) * 1.25`, **not** an average
//!   (`_is_report_overdue`, `video_block_time_ahead.py:117`);
//! - a first report (empty gap history) never aims: the cadence is unknown
//!   (`aim`, line 71);
//! - a gap longer than [`GAP_MAX_S`] is a stop (buffering, a pause), not a
//!   cadence sample (`note_report`, line 53);
//! - the timer timeout is Python's `max(0, round(wait_ms))`, i.e. round half to
//!   even and never negative (`aim`, line 91).

use std::collections::VecDeque;

/// Farther off than this, a report comes before the mark does and aims again
/// (upstream `REACH_MS`; VLC's reports can be 500 ms apart).
pub const REACH_MS: i64 = 600;

/// A report this much later than the latest gaps between them is overdue
/// (upstream `_OVERDUE_FACTOR`).
pub const OVERDUE_FACTOR: f64 = 1.25;

/// How many gaps between reports say how far apart they come (upstream
/// `_GAPS_KEPT`).
pub const GAPS_KEPT: usize = 6;

/// Longer than this is no gap between reports but a stop (upstream
/// `_GAP_MAX_S = 2 * REACH_MS / 1000`).
pub const GAP_MAX_S: f64 = 2.0 * REACH_MS as f64 / 1000.0;

/// Past the mark: the loop's end is passed once the time is beyond it
/// (upstream `_PAST_MS`).
pub const PAST_MS: i64 = 1;

/// The headspace `time_changed` allows a slow callback before it sends the time
/// back to the loop's start (upstream `video_block.py:1802`: `self.time <
/// self.loop_start - 100`).
pub const LOOP_HEADSPACE_MS: i64 = 100;

/// Which mark a [`TimeAheadMark`] is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkKind {
    /// The loop's own end (`loop_end + _PAST_MS`).
    LoopEnd,
    /// A SponsorBlock skip's start (`skip_start + _PAST_MS`). SponsorBlock
    /// itself is out of this issue's scope: the scheduler carries the mark so
    /// the port stays faithful, and the app passes `None` today.
    Skip,
}

/// A mark the scheduler may aim at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeAheadMark {
    /// When it is reached, in milliseconds.
    pub due_ms: i64,
    /// What kind of mark it is: the loop jump and a skip differ.
    pub kind: MarkKind,
}

/// What the scheduler reads off the block (`video_block_time_ahead.py`'s
/// `self._block`, the parts its methods touch).
///
/// The two tokens stand in for Python's object identities: upstream compares
/// `params is not block.video_params or driver is not block.video_driver`, so a
/// reload, a new video or a replaced driver silently invalidates an armed
/// timer. Rust carries a generation number instead of an address; the
/// production runtime bumps it on the same events.
#[derive(Debug, Clone, PartialEq)]
pub struct TimeAheadBlock {
    /// The block's time in milliseconds (its last report, or the mark a
    /// `reach_time` is checking).
    pub time_ms: i64,
    /// The video's own `loop_end`, `None` when it has none.
    pub loop_end_param_ms: Option<i64>,
    /// `video_driver.length` in milliseconds.
    pub length_ms: i64,
    /// `video_params.rate`.
    pub rate: f64,
    /// `video_params.is_paused`.
    pub is_paused: bool,
    /// `block.is_seek_on_its_way`.
    pub is_seek_on_its_way: bool,
    /// `block.is_video_initialized`.
    pub is_video_initialized: bool,
    /// `block.sponsorblock.next_skip_start(now)`, if any.
    pub next_skip_start_ms: Option<i64>,
    /// The `video_params` object identity (a generation number here).
    pub params_token: u64,
    /// The `video_driver` object identity (a generation number here).
    pub driver_token: u64,
}

impl TimeAheadBlock {
    /// A fresh block at `0` ms, rate `1.0`, paused nowhere, no loop end.
    pub fn new() -> Self {
        Self {
            time_ms: 0,
            loop_end_param_ms: None,
            length_ms: 0,
            rate: 1.0,
            is_paused: false,
            is_seek_on_its_way: false,
            is_video_initialized: true,
            next_skip_start_ms: None,
            params_token: 1,
            driver_token: 1,
        }
    }

    /// The `loop_end` property: the video's own end, else the driver's length.
    pub fn effective_loop_end_ms(&self) -> i64 {
        match self.loop_end_param_ms {
            Some(end) => end,
            None => self.length_ms,
        }
    }
}

impl Default for TimeAheadBlock {
    fn default() -> Self {
        Self::new()
    }
}

/// The scheduler's one-shot timer as the pure state machine sees it: what the
/// oracle records, and what the worker mirrors.
#[derive(Debug, Clone, PartialEq)]
pub struct TimeAhead {
    timer_running: bool,
    timer_timeout_ms: Option<i64>,
    due_ms: Option<i64>,
    aimed_at: Option<(u64, u64)>,
    last_report_s: Option<f64>,
    gaps_s: VecDeque<f64>,
}

impl TimeAhead {
    /// A fresh scheduler: no timer, no history.
    pub fn new() -> Self {
        Self {
            timer_running: false,
            timer_timeout_ms: None,
            due_ms: None,
            aimed_at: None,
            last_report_s: None,
            gaps_s: VecDeque::with_capacity(GAPS_KEPT),
        }
    }

    /// Whether the one-shot timer is armed.
    pub fn timer_running(&self) -> bool {
        self.timer_running
    }

    /// The armed timeout in milliseconds (`None` when disarmed).
    pub fn timer_timeout_ms(&self) -> Option<i64> {
        self.timer_timeout_ms
    }

    /// The mark the timer is aimed at.
    pub fn due_ms(&self) -> Option<i64> {
        self.due_ms
    }

    /// How many report gaps the cadence holds (at most [`GAPS_KEPT`]).
    pub fn gaps_count(&self) -> usize {
        self.gaps_s.len()
    }

    /// The report gaps kept, oldest first.
    pub fn gaps_s(&self) -> &VecDeque<f64> {
        &self.gaps_s
    }

    /// The monotonic time of the last report.
    pub fn last_report_s(&self) -> Option<f64> {
        self.last_report_s
    }

    /// A report from the player, which puts off what was aimed for.
    pub fn note_report(&mut self, now_s: f64) {
        self.cancel();

        if let Some(last) = self.last_report_s {
            let gap = now_s - last;
            if gap <= GAP_MAX_S {
                if self.gaps_s.len() == GAPS_KEPT {
                    self.gaps_s.pop_front();
                }
                self.gaps_s.push_back(gap);
            }
        }

        self.last_report_s = Some(now_s);
    }

    /// Another video, or the same one played anew: it reports afresh.
    pub fn forget_reports(&mut self) {
        self.cancel();
        self.last_report_s = None;
        self.gaps_s.clear();
    }

    /// After a report that changed nothing: wait for the next mark, if it comes
    /// before the next report would. Answers the mark it armed, if any.
    pub fn aim(&mut self, block: &TimeAheadBlock) -> Option<TimeAheadMark> {
        self.cancel();

        if block.is_paused || block.is_seek_on_its_way {
            return None;
        }

        // How far apart they come isn't known yet.
        if self.gaps_s.is_empty() {
            return None;
        }

        let mark = self.next_mark(block)?;

        let wait_ms = (mark.due_ms - block.time_ms) as f64 / block.rate;
        if wait_ms > REACH_MS as f64 {
            return None;
        }

        self.due_ms = Some(mark.due_ms);
        self.aimed_at = Some((block.params_token, block.driver_token));
        self.timer_timeout_ms = Some(wait_ms.round_ties_even().max(0.0) as i64);
        self.timer_running = true;
        Some(mark)
    }

    /// Stop the timer and forget what it was aimed at.
    pub fn cancel(&mut self) {
        self.timer_running = false;
        self.timer_timeout_ms = None;
        self.due_ms = None;
        self.aimed_at = None;
    }

    /// The earliest mark due, the loop's end or a skip's start.
    pub fn next_mark(&self, block: &TimeAheadBlock) -> Option<TimeAheadMark> {
        let mut marks: [Option<TimeAheadMark>; 2] = [None, None];

        // One the viewer set: the video's own end has an event of its own.
        if block.loop_end_param_ms.is_some() && block.time_ms <= block.effective_loop_end_ms() {
            marks[0] = Some(TimeAheadMark {
                due_ms: block.effective_loop_end_ms() + PAST_MS,
                kind: MarkKind::LoopEnd,
            });
        }

        if let Some(skip_start) = block.next_skip_start_ms {
            marks[1] = Some(TimeAheadMark {
                due_ms: skip_start + PAST_MS,
                kind: MarkKind::Skip,
            });
        }

        marks.into_iter().flatten().min_by_key(|mark| mark.due_ms)
    }

    /// Whether the report that would inform this fire is too late to be
    /// trusted: the video may have stopped to buffer.
    pub fn is_report_overdue(&self, now_s: f64) -> bool {
        let Some(last) = self.last_report_s else {
            return true;
        };
        if self.gaps_s.is_empty() {
            return true;
        }
        let max_gap = self
            .gaps_s
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);
        now_s - last > max_gap * OVERDUE_FACTOR
    }

    /// The timer fired: check the mark, and answer it only when upstream's
    /// `_reached` would call `reach_time(due)`.
    ///
    /// The timer is cancelled on entry, whatever the outcome: upstream
    /// `_reached` does `self.cancel()` first, so a bail-out still disarms.
    pub fn fire_timer(&mut self, now_s: f64, block: &TimeAheadBlock) -> Option<TimeAheadMark> {
        let due = self.due_ms;
        let aimed_at = self.aimed_at;
        self.cancel();

        let due = due?;
        if !block.is_video_initialized {
            return None;
        }

        let (params_token, driver_token) = aimed_at?;
        if params_token != block.params_token || driver_token != block.driver_token {
            return None;
        }
        if block.is_paused || block.is_seek_on_its_way {
            return None;
        }
        if self.is_report_overdue(now_s) {
            return None;
        }

        let kind = if block.loop_end_param_ms.is_some() && due == block.effective_loop_end_ms() + PAST_MS
        {
            MarkKind::LoopEnd
        } else {
            MarkKind::Skip
        };

        Some(TimeAheadMark { due_ms: due, kind })
    }
}

impl Default for TimeAhead {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(loop_end_ms: Option<i64>, time_ms: i64) -> TimeAheadBlock {
        TimeAheadBlock {
            time_ms,
            loop_end_param_ms: loop_end_ms,
            length_ms: 10_000,
            ..TimeAheadBlock::new()
        }
    }

    #[test]
    fn the_constants_are_the_upstream_ones() {
        assert_eq!(REACH_MS, 600);
        assert_eq!(OVERDUE_FACTOR, 1.25);
        assert_eq!(GAPS_KEPT, 6);
        assert_eq!(GAP_MAX_S, 1.2);
        assert_eq!(PAST_MS, 1);
        assert_eq!(LOOP_HEADSPACE_MS, 100);
    }

    #[test]
    fn a_first_report_never_aims_and_two_reports_arm_the_loop_end() {
        let mut time_ahead = TimeAhead::new();
        let mut state = block(Some(330), 0);

        time_ahead.note_report(100.0);
        assert!(time_ahead.aim(&state).is_none(), "no cadence yet");

        state.time_ms = 200;
        time_ahead.note_report(100.2);
        // 331 - 200 = 131 ms at rate 1.0.
        let mark = time_ahead.aim(&state).expect("armed");
        assert_eq!(mark.due_ms, 331);
        assert_eq!(mark.kind, MarkKind::LoopEnd);
        assert_eq!(time_ahead.timer_timeout_ms(), Some(131));
        assert!(time_ahead.timer_running());
    }

    #[test]
    fn a_mark_too_far_off_waits_for_the_next_report() {
        let mut time_ahead = TimeAhead::new();
        let mut state = block(Some(1000), 0);
        time_ahead.note_report(100.0);
        state.time_ms = 200;
        time_ahead.note_report(100.2);
        assert!(time_ahead.aim(&state).is_none(), "801 ms is beyond REACH_MS");
        assert!(!time_ahead.timer_running());
    }

    #[test]
    fn an_overdue_report_never_reaches_the_mark() {
        let mut time_ahead = TimeAhead::new();
        let mut state = block(Some(330), 0);
        state.time_ms = 200;
        time_ahead.note_report(100.0);
        time_ahead.note_report(100.2);
        time_ahead.aim(&state).expect("armed");
        // 300 ms later, far beyond 0.2 s * 1.25.
        assert!(time_ahead.fire_timer(100.5, &state).is_none());
        assert!(!time_ahead.timer_running(), "the fire disarms either way");
    }

    #[test]
    fn a_replaced_params_identity_invalidates_the_armed_mark() {
        let mut time_ahead = TimeAhead::new();
        let mut state = block(Some(330), 0);
        state.time_ms = 200;
        time_ahead.note_report(100.0);
        time_ahead.note_report(100.2);
        time_ahead.aim(&state).expect("armed");

        state.params_token += 1;
        assert!(time_ahead.fire_timer(100.25, &state).is_none());
    }

    #[test]
    fn a_fired_mark_answers_its_due_time_once() {
        let mut time_ahead = TimeAhead::new();
        let mut state = block(Some(330), 0);
        state.time_ms = 200;
        time_ahead.note_report(100.0);
        time_ahead.note_report(100.2);
        time_ahead.aim(&state).expect("armed");

        assert_eq!(
            time_ahead.fire_timer(100.32, &state),
            Some(TimeAheadMark {
                due_ms: 331,
                kind: MarkKind::LoopEnd
            })
        );
        assert!(time_ahead.fire_timer(100.32, &state).is_none(), "once only");
    }

    #[test]
    fn a_stop_longer_than_the_cadence_is_not_a_gap() {
        let mut time_ahead = TimeAhead::new();
        time_ahead.note_report(100.0);
        time_ahead.note_report(100.2);
        assert_eq!(time_ahead.gaps_count(), 1);
        // 1.5 s is buffering, not a report cadence.
        time_ahead.note_report(101.7);
        assert_eq!(time_ahead.gaps_count(), 1);
    }

    #[test]
    fn the_gap_history_keeps_six_and_the_overdue_check_uses_the_maximum() {
        let mut time_ahead = TimeAhead::new();
        let mut now = 100.0;
        time_ahead.note_report(now);
        // One long gap (0.5 s), then short ones until it falls out of the ring.
        for gap in [0.5, 0.05, 0.05, 0.05, 0.05, 0.05, 0.05] {
            now += gap;
            time_ahead.note_report(now);
        }
        assert_eq!(time_ahead.gaps_count(), 6, "the ring keeps six");
        assert!(
            time_ahead.gaps_s().iter().all(|gap| *gap < 0.1),
            "the 0.5 s gap left the ring: {:?}",
            time_ahead.gaps_s()
        );
        // 0.07 s after the last report is more than 0.05 s * 1.25.
        assert!(time_ahead.is_report_overdue(now + 0.07));
        assert!(!time_ahead.is_report_overdue(now + 0.06));
    }

    #[test]
    fn an_unknown_rate_never_panics_the_wait() {
        let mut time_ahead = TimeAhead::new();
        let mut state = block(Some(330), 200);
        state.rate = 0.5;
        time_ahead.note_report(100.0);
        time_ahead.note_report(100.2);
        let mark = time_ahead.aim(&state).expect("armed");
        assert_eq!(mark.due_ms, 331);
        assert_eq!(time_ahead.timer_timeout_ms(), Some(262), "262 ms at half speed");
    }
}
