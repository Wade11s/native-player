//! Frame stepping: the block's frame target and the player's step queue
//! (upstream `gridplayer/widgets/video_block.py:3075-3135` and
//! `gridplayer/mpv_player/player.py:1222-1274`, GPL-3.0-or-later,
//! vzhd1701/gridplayer).
//!
//! Two layers, kept apart because they answer different questions:
//!
//! - [`step_frame`] is the **block's**: given the time, the frame rate, the
//!   loop and the end action, where does one press go? It only pauses on the
//!   first press while playing (`VideoBlock.step_frame`: `if not
//!   self.video_params.is_paused: self.set_pause(True); return None`), and
//!   otherwise aims at the **middle** of the frame it wants
//!   (`round((frame_no + frames + 0.5) * ms_per_frame)`) so a step rounded to
//!   whole milliseconds cannot pile up its leftovers.
//! - [`StepQueuePlanner`] is the **player's**: the burst queue. A press while a
//!   step is still landing is queued, not dropped, and played one after
//!   another (`_steps_due`, `_seeks_made`); a press after
//!   [`STEP_GIVE_UP_S`] seconds of a stuck step resets the queue instead of
//!   wedging it forever.
//!
//! The wrap rules are `seek_shift_ms` verbatim: stepping past the loop's end
//! goes round the segment when the end only loops (`is_end_a_loop`), and
//! otherwise runs the end action with **no seek at all**.

use crate::engine::model::VideoEndAction;

use super::seek_precision::{SeekAim, StepCommand, NEXT_FRAME_S, FLAGS_RELATIVE_EXACT, STEP_GIVE_UP_S};

/// One seek the block asked for (`VideoBlock.seek`'s recorded call).
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedSeek {
    /// Where it goes, in milliseconds.
    pub seek_ms: i64,
    /// What it is for.
    pub aim: SeekAim,
    /// Whether the viewer asked (`is_viewers`): a loop's own seek is not.
    pub is_viewers: bool,
    /// Whether it may wait for the seek before it (`can_wait`).
    pub can_wait: bool,
}

/// Everything `VideoBlock.step_frame` reads.
#[derive(Debug, Clone, PartialEq)]
pub struct StepInput {
    /// The frame rate in frames per second.
    pub fps: f64,
    /// The block's time, in milliseconds.
    pub time_ms: i64,
    /// How many frames to go: `1`, `-1`, and more only from a script.
    pub frames: i32,
    /// The video's own `loop_start`, `None` when it has none.
    pub loop_start_param: Option<i64>,
    /// The video's own `loop_end`, `None` when it has none.
    pub loop_end_param: Option<i64>,
    /// `video_driver.length`, in milliseconds.
    pub length_ms: i64,
    /// `video_driver.steps_own_frames()`: mpv steps its own frames.
    pub steps_own_frames: bool,
    /// `video_params.is_paused`.
    pub is_paused: bool,
    /// `video_params.end_action`.
    pub end_action: VideoEndAction,
}

impl StepInput {
    /// The effective loop start: `0` when the video has none.
    pub fn loop_start(&self) -> i64 {
        self.loop_start_param.unwrap_or(0)
    }

    /// The effective loop end: the driver's length when the video has none.
    pub fn loop_end(&self) -> i64 {
        self.loop_end_param.unwrap_or(self.length_ms)
    }

    /// `VideoBlock.is_end_a_loop`: a segment is a loop whatever the end action
    /// says, and so is the end action that loops the file.
    pub fn is_end_a_loop(&self) -> bool {
        self.loop_start_param.is_some()
            || self.loop_end_param.is_some()
            || self.end_action == VideoEndAction::LoopFile
    }

    /// Milliseconds per frame (`get_ms_per_frame`), guarded against an unknown
    /// frame rate instead of dividing by zero.
    pub fn ms_per_frame(&self) -> Option<f64> {
        if self.fps.is_finite() && self.fps > 0.0 {
            Some(1000.0 / self.fps)
        } else {
            None
        }
    }
}

/// What one press did.
#[derive(Debug, Clone, PartialEq)]
pub struct StepOutcome {
    /// `step_frame`'s return: `true` when the player goes by its own frames,
    /// `None` otherwise (upstream returns `True if is_own else None`).
    pub return_value: Option<bool>,
    /// Whether it only paused: the first press while playing.
    pub pause_called: bool,
    /// The seeks it asked for, in order.
    pub seeks: Vec<PlannedSeek>,
    /// How many times the end action ran instead of seeking.
    pub loop_end_action_calls: u32,
}

/// Where a shift of the time lands, before the block's own bound check.
#[derive(Debug, Clone, PartialEq)]
pub enum ShiftOutcome {
    /// Seek to this time.
    Seek(i64),
    /// The end arrived early and the end action ran: no seek at all.
    EndAction,
}

/// `VideoBlock.seek_shift_ms`: shift the time, going round the loop segment.
///
/// `seek_stretch` is `loop_end - loop_start`; a zero-length segment (a
/// hand-edited playlist can produce `loop_start == loop_end`) would divide by
/// zero upstream, so here it falls back to the plain shifted time.
pub fn seek_shift_ms(input: &StepInput, seek_ms: i64) -> ShiftOutcome {
    let loop_start = input.loop_start();
    let loop_end = input.loop_end();
    let stretch = loop_end - loop_start;
    let time = input.time_ms;

    if seek_ms > 0 && time + seek_ms > loop_end {
        // Seeking past the end is the end arriving early, and a video meant to
        // move on when it gets there should move on here too. Only where the
        // end just starts the video over does the seek carry on into the next
        // pass, which is what keeps wheeling through a looping video
        // continuous.
        if !input.is_end_a_loop() {
            return ShiftOutcome::EndAction;
        }

        let rest = loop_end - time;
        let seek_set = seek_ms - rest;
        let wrapped = wrap_into(seek_set, stretch);
        ShiftOutcome::Seek(loop_start + wrapped)
    } else if seek_ms < 0 && time + seek_ms < loop_start {
        let seek_ms = -seek_ms;
        let rest = time - loop_start;
        let seek_set = seek_ms - rest;
        let wrapped = wrap_into(seek_set, stretch);
        ShiftOutcome::Seek(loop_end - wrapped)
    } else {
        ShiftOutcome::Seek(time + seek_ms)
    }
}

/// `seek_set - (seek_set // seek_stretch) * seek_stretch`, with Python's floor
/// division. A zero or negative stretch keeps the value as it is.
fn wrap_into(seek_set: i64, stretch: i64) -> i64 {
    if stretch <= 0 {
        return seek_set;
    }
    seek_set - (seek_set.div_euclid(stretch)) * stretch
}

/// Python's float floor division (`a // b`), which is **not** `floor(a / b)`
/// in floating point: the division rounds first, so `100.0 / (1000.0 / 30.0)`
/// is `3.0` while `100 // (1000 / 30)` is `2.0`. Upstream's frame number comes
/// from `int(self.time // ms_per_frame)`, and one frame of difference is one
/// wrong step, so the `fmod`-based algorithm CPython uses is reproduced here
/// (`float_divmod` in `Objects/floatobject.c`).
pub fn python_floor_div(a: f64, b: f64) -> f64 {
    let mut rem = a % b;
    let mut div = (a - rem) / b;

    if rem != 0.0 {
        if (b < 0.0) != (rem < 0.0) {
            rem += b;
            div -= 1.0;
        }
    } else {
        rem = 0.0_f64.copysign(b);
    }
    let _ = rem;

    if div != 0.0 {
        let floordiv = div.floor();
        // The quotient was rounded; a fractional part past a half means the
        // true quotient was the next integer up.
        if div - floordiv > 0.5 {
            floordiv + 1.0
        } else {
            floordiv
        }
    } else {
        0.0_f64.copysign(a / b)
    }
}

/// `VideoBlock.seek`'s bound check: a time outside the loop goes to its start.
pub fn clamp_to_loop(input: &StepInput, seek_ms: i64) -> i64 {
    if seek_ms < input.loop_start() || seek_ms > input.loop_end() {
        input.loop_start()
    } else {
        seek_ms
    }
}

/// [`clamp_to_loop`] from raw parameters: the oracle's
/// `loop_wrap_seek_cases`, and the bridge's own seek guard.
pub fn resolve_loop_bound_seek(
    seek_ms: i64,
    loop_start_param: Option<i64>,
    loop_end_param: Option<i64>,
    length_ms: i64,
) -> i64 {
    let loop_start = loop_start_param.unwrap_or(0);
    let loop_end = loop_end_param.unwrap_or(length_ms);
    if seek_ms < loop_start || seek_ms > loop_end {
        loop_start
    } else {
        seek_ms
    }
}

/// `VideoBlock.step_frame` verbatim, with the seeks recorded instead of made.
pub fn step_frame(input: &StepInput) -> StepOutcome {
    if !input.is_paused {
        // The first press only pauses: a paused frame is the one to step from.
        return StepOutcome {
            return_value: None,
            pause_called: true,
            seeks: Vec::new(),
            loop_end_action_calls: 0,
        };
    }

    let Some(ms_per_frame) = input.ms_per_frame() else {
        // No frame rate: there is no frame to step to. Pausing is all a press
        // can honestly do (upstream would divide by zero).
        return StepOutcome {
            return_value: None,
            pause_called: true,
            seeks: Vec::new(),
            loop_end_action_calls: 0,
        };
    };

    // Counted from the frame the video is on rather than added to the reported
    // time, so rounding cannot pile up. The seek aims at the middle of the
    // frame it wants.
    let frame_no = python_floor_div(input.time_ms as f64, ms_per_frame) as i64;
    let new_time = ((frame_no + i64::from(input.frames)) as f64 + 0.5) * ms_per_frame;
    let new_time = new_time.round_ties_even() as i64;

    // A step that leaves the loop goes round it or ends it, by the time.
    // Otherwise the time is the player's to go by where it has nothing better,
    // the frame rate being only an average.
    let is_own = input.frames.unsigned_abs() == 1
        && input.loop_start() <= new_time
        && new_time <= input.loop_end()
        && input.steps_own_frames;

    let aim = if is_own {
        if input.frames > 0 {
            SeekAim::NextFrame
        } else {
            SeekAim::PreviousFrame
        }
    } else {
        SeekAim::Exact
    };

    let mut seeks = Vec::with_capacity(1);
    let mut loop_end_action_calls = 0;
    match seek_shift_ms(input, new_time - input.time_ms) {
        ShiftOutcome::Seek(seek_ms) => {
            let seek_ms = clamp_to_loop(input, seek_ms);
            seeks.push(PlannedSeek {
                seek_ms,
                aim,
                is_viewers: true,
                can_wait: true,
            });
        }
        ShiftOutcome::EndAction => loop_end_action_calls += 1,
    }

    StepOutcome {
        return_value: is_own.then_some(true),
        pause_called: false,
        seeks,
        loop_end_action_calls,
    }
}

/// The player's step queue (`MpvPlayer.step_frame` and its callbacks).
///
/// It owns the sequence numbers and nothing else: the caller sends what
/// [`StepQueuePlanner::step_frame`] answers through the session's command lock.
#[derive(Debug, Clone, Default)]
pub struct StepQueuePlanner {
    seeks_made: u64,
    step_seek: Option<u64>,
    step_taken: Option<u64>,
    steps_due: std::collections::VecDeque<i32>,
    step_sent_at: f64,
}

/// What a press did.
#[derive(Debug, Clone, PartialEq)]
pub enum StepPress {
    /// Sent now: this is the command.
    Send(StepCommand),
    /// Queued behind the step still landing: send nothing yet.
    Queued,
}

impl StepQueuePlanner {
    /// A planner that has sent nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// How many steps wait behind the one in flight.
    pub fn steps_due(&self) -> usize {
        self.steps_due.len()
    }

    /// The seek number of the step in flight, if any.
    pub fn step_seek(&self) -> Option<u64> {
        self.step_seek
    }

    /// How many seeks the player made (`_seeks_made`).
    pub fn seeks_made(&self) -> u64 {
        self.seeks_made
    }

    /// Whether the step in flight has had its command callback confirm it
    /// (`_step_taken == _step_seek`, `player.py:1918-1921`): only then may a
    /// landing advance the burst.
    pub fn is_step_taken(&self) -> bool {
        self.step_seek.is_some() && self.step_taken == self.step_seek
    }

    /// Forget the take confirmation of the step in flight.
    ///
    /// Production never needs this: `SessionLoop` records the confirmation as
    /// soon as the command is accepted. It exists so a test can hold a burst at
    /// the gate a stray `PLAYBACK_RESTART` would otherwise open.
    #[doc(hidden)]
    pub fn clear_taken(&mut self) {
        self.step_taken = None;
    }

    /// A press: queue it behind the step still landing, unless that step is
    /// stuck (`_STEP_GIVE_UP_S`), in which case the queue resets and this press
    /// goes now.
    ///
    /// `seek_no` is the number to use *if* the press sends: upstream numbers
    /// steps and seeks from one counter (`_seeks_made`), and a step drops an
    /// armed forward key-frame guard, so the caller passes
    /// [`super::seek_precision::MpvSeekDriver::send_step`]'s number (or
    /// `seeks_made() + 1`, which is the same one).
    pub fn step_frame(&mut self, direction: i32, now_s: f64, seek_no: u64) -> StepPress {
        let is_stuck = now_s - self.step_sent_at > STEP_GIVE_UP_S;

        if self.step_seek.is_some() && !is_stuck {
            self.steps_due.push_back(direction);
            return StepPress::Queued;
        }

        self.steps_due.clear();
        StepPress::Send(self.send_step(direction, now_s, seek_no))
    }

    /// `_send_step`: number the step, timestamp it, and answer the command.
    fn send_step(&mut self, direction: i32, now_s: f64, seek_no: u64) -> StepCommand {
        self.seeks_made = seek_no;
        self.step_seek = Some(seek_no);
        self.step_sent_at = now_s;

        if direction > 0 {
            StepCommand::Seek {
                at_s: NEXT_FRAME_S,
                flags: FLAGS_RELATIVE_EXACT,
            }
        } else {
            StepCommand::FrameBackStep
        }
    }

    /// `_on_step_taken`: the command callback. On success the step is waiting
    /// for its landing; on failure there is nothing to land, so the queue drops
    /// and the caller asks the player for its time.
    pub fn on_step_taken(&mut self, seek_no: u64, ok: bool) -> StepTaken {
        if self.step_seek != Some(seek_no) {
            return StepTaken::Stale;
        }
        if ok {
            self.step_taken = Some(seek_no);
            StepTaken::Taken
        } else {
            self.drop_steps();
            StepTaken::Dropped
        }
    }

    /// `_on_step_landed`: the step landed. The next queued step goes, or the
    /// burst is drained. `seek_no` is the number the next step would take.
    pub fn on_step_landed(&mut self, now_s: f64, seek_no: u64) -> StepLanded {
        self.step_seek = None;
        self.step_taken = None;

        match self.steps_due.pop_front() {
            Some(direction) => StepLanded::Send(self.send_step(direction, now_s, seek_no)),
            None => StepLanded::Drained,
        }
    }

    /// `_drop_steps`: an ordinary seek or a reload leaves no queued steps
    /// behind.
    pub fn drop_steps(&mut self) {
        self.step_seek = None;
        self.steps_due.clear();
    }
}

/// What a step's command callback did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepTaken {
    /// The command succeeded: its landing is expected.
    Taken,
    /// The command failed: the queue dropped and the player's time must be
    /// asked again (`_ask_time(is_step=True)`).
    Dropped,
    /// A step that is no longer the one in flight (a newer seek replaced it).
    Stale,
}

/// What a landing did.
#[derive(Debug, Clone, PartialEq)]
pub enum StepLanded {
    /// The next queued step is now the one in flight.
    Send(StepCommand),
    /// Nothing left to step: the burst is over.
    Drained,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(fps: f64, time_ms: i64, frames: i32) -> StepInput {
        StepInput {
            fps,
            time_ms,
            frames,
            loop_start_param: None,
            loop_end_param: None,
            length_ms: 10_000,
            steps_own_frames: true,
            is_paused: true,
            end_action: VideoEndAction::LoopFile,
        }
    }

    #[test]
    fn the_first_press_only_pauses() {
        let mut state = input(25.0, 100, 1);
        state.is_paused = false;
        let outcome = step_frame(&state);
        assert_eq!(outcome.return_value, None);
        assert!(outcome.pause_called);
        assert!(outcome.seeks.is_empty());
        assert_eq!(outcome.loop_end_action_calls, 0);
    }

    #[test]
    fn a_paused_forward_step_aims_at_the_middle_of_the_next_frame() {
        // 25 fps: 40 ms a frame. At 100 ms (frame 2) the next frame's middle is
        // round((2 + 1 + 0.5) * 40) = 140.
        let outcome = step_frame(&input(25.0, 100, 1));
        assert_eq!(outcome.return_value, Some(true));
        assert!(!outcome.pause_called);
        assert_eq!(
            outcome.seeks,
            vec![PlannedSeek {
                seek_ms: 140,
                aim: SeekAim::NextFrame,
                is_viewers: true,
                can_wait: true,
            }]
        );
    }

    #[test]
    fn a_step_that_leaves_the_loop_is_an_exact_seek() {
        let mut state = input(25.0, 100, 5);
        state.loop_start_param = Some(0);
        state.loop_end_param = Some(500);
        let outcome = step_frame(&state);
        // Five frames past 100 ms is 300 ms: still inside, but |frames| != 1.
        assert_eq!(outcome.return_value, None);
        assert_eq!(outcome.seeks[0].aim, SeekAim::Exact);
        assert_eq!(outcome.seeks[0].seek_ms, 300);
    }

    #[test]
    fn stepping_past_a_segment_end_goes_round_it() {
        let mut state = input(25.0, 490, 1);
        state.loop_start_param = Some(400);
        state.loop_end_param = Some(500);
        // new_time is 540, 40 ms past the end: the stretch is 100 ms, so the
        // next pass lands at 400 + 40 = 440.
        let outcome = step_frame(&state);
        assert_eq!(outcome.seeks[0].seek_ms, 440);
        assert_eq!(outcome.loop_end_action_calls, 0);
    }

    #[test]
    fn stepping_past_an_end_that_does_not_loop_runs_the_end_action() {
        let mut state = input(25.0, 1170, 2);
        state.end_action = VideoEndAction::Pause;
        state.length_ms = 1000;
        let outcome = step_frame(&state);
        assert!(outcome.seeks.is_empty(), "no seek at all: {:?}", outcome);
        assert_eq!(outcome.loop_end_action_calls, 1);
    }

    #[test]
    fn a_zero_length_segment_never_divides_by_zero() {
        let mut state = input(25.0, 0, 5);
        state.loop_start_param = Some(500);
        state.loop_end_param = Some(500);
        // Degenerate on purpose: it must answer something rather than panic.
        let outcome = step_frame(&state);
        assert!(!outcome.seeks.is_empty() || outcome.loop_end_action_calls == 1);
    }

    #[test]
    fn the_frame_number_uses_pythons_float_floor_division() {
        // 1000/30 = 33.333333333333336: the division rounds up to 3.0, but
        // Python's `//` is 2.0, and the oracle records the step that lands one
        // frame earlier because of it.
        let ms_per_frame = 1000.0 / 30.0;
        assert_eq!(100.0 / ms_per_frame, 3.0);
        assert_eq!(python_floor_div(100.0, ms_per_frame), 2.0);

        let mut state = input(30.0, 100, -5);
        state.end_action = VideoEndAction::Pause;
        let outcome = step_frame(&state);
        assert_eq!(outcome.seeks[0].seek_ms, 9_917);
    }

    #[test]
    fn a_slow_or_unknown_frame_rate_is_guarded() {
        let outcome = step_frame(&input(0.0, 100, 1));
        assert_eq!(outcome.return_value, None);
        assert!(outcome.seeks.is_empty());
    }

    #[test]
    fn the_bound_check_sends_a_time_outside_the_loop_to_its_start() {
        assert_eq!(resolve_loop_bound_seek(-100, None, None, 2000), 0);
        assert_eq!(resolve_loop_bound_seek(2100, None, Some(1200), 2000), 0);
        assert_eq!(resolve_loop_bound_seek(500, None, Some(1200), 2000), 500);
        assert_eq!(resolve_loop_bound_seek(100, Some(200), None, 2000), 200);
        assert_eq!(resolve_loop_bound_seek(1500, Some(200), None, 2000), 1500);
    }

    #[test]
    fn rapid_presses_queue_and_drain_one_frame_at_a_time() {
        let mut planner = StepQueuePlanner::new();

        // The first press sends `seek 0.006 relative+exact`.
        assert_eq!(
            planner.step_frame(1, 100.0, 1),
            StepPress::Send(StepCommand::Seek {
                at_s: NEXT_FRAME_S,
                flags: FLAGS_RELATIVE_EXACT,
            })
        );
        assert_eq!(planner.seeks_made(), 1);

        // Nine more presses while it lands are queued, none sent.
        for _ in 0..9 {
            assert_eq!(planner.step_frame(1, 100.05, 2), StepPress::Queued);
        }
        assert_eq!(planner.steps_due(), 9);

        // mpv took it; the landing then sends the next one, and so on.
        assert_eq!(planner.on_step_taken(1, true), StepTaken::Taken);
        assert_eq!(
            planner.on_step_landed(100.1, 2),
            StepLanded::Send(StepCommand::Seek {
                at_s: NEXT_FRAME_S,
                flags: FLAGS_RELATIVE_EXACT,
            })
        );
        assert_eq!(planner.steps_due(), 8);
        assert_eq!(planner.seeks_made(), 2);
    }

    #[test]
    fn a_stuck_step_resets_the_queue_after_five_seconds() {
        let mut planner = StepQueuePlanner::new();
        planner.step_frame(1, 0.0, 1);
        planner.step_frame(1, 0.1, 2);
        assert_eq!(planner.steps_due(), 1);

        // Five seconds later the step never landed: this press goes now and the
        // stale queue is dropped.
        assert!(matches!(
            planner.step_frame(-1, 5.5, 2),
            StepPress::Send(StepCommand::FrameBackStep)
        ));
        assert_eq!(planner.steps_due(), 0);
        assert_eq!(planner.step_seek(), Some(2));
    }

    #[test]
    fn a_failed_step_drops_the_queue_and_asks_for_the_time() {
        let mut planner = StepQueuePlanner::new();
        planner.step_frame(1, 0.0, 1);
        planner.step_frame(1, 0.1, 2);
        assert_eq!(planner.on_step_taken(1, false), StepTaken::Dropped);
        assert_eq!(planner.steps_due(), 0);
        assert_eq!(planner.step_seek(), None);
        // A callback for a seek that is no longer current changes nothing.
        assert_eq!(planner.on_step_taken(1, true), StepTaken::Stale);
    }

    #[test]
    fn an_ordinary_seek_drops_the_queued_steps() {
        let mut planner = StepQueuePlanner::new();
        planner.step_frame(1, 0.0, 1);
        planner.step_frame(1, 0.1, 2);
        planner.drop_steps();
        assert_eq!(planner.steps_due(), 0);
        assert_eq!(planner.step_seek(), None);
        assert_eq!(planner.on_step_landed(0.5, 3), StepLanded::Drained);
    }
}
