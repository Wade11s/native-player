//! The loop and seek runtime of one attached session: the scheduler, the timer,
//! the step queue and the loop bounds, all over one [`PlayerSession`].
//!
//! Wiring, top to bottom:
//!
//! - the shell calls [`SessionLoop::observe`] on every progress tick it sees
//!   (the engine's ≤ 5 Hz `progress` channel). That is upstream's
//!   `time_changed`: note the report, then either jump back to the loop's start
//!   (a report behind it by more than [`LOOP_HEADSPACE_MS`]), run the end action
//!   (a report past the loop's end), or aim the timer at the next mark.
//! - the timer worker ([`super::timer_worker`]) fires between reports and
//!   [`fire_loop_mark`] re-checks the mark on the monotonic clock with the
//!   session's own cached position, so a buffering stall or a seek cancels the
//!   jump instead of looping early.
//! - a loop jump is an **exact seek to the loop's start** (`_seek_loop_start`,
//!   `video_block.py:2056`), run on the worker thread through the session's
//!   command lock — never inline in libmpv's event callback.
//!
//! Time is `std::time::Instant` only (never `SystemTime`): the scheduler's
//! seconds are `epoch.elapsed()`, so a clock change cannot make a loop fire
//! early or late.

use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Instant;

use crate::engine::{PlaybackState, PlayerSession, SessionStatus, VideoEndAction};

use super::frame_step::{clamp_to_loop, seek_shift_ms, ShiftOutcome, StepInput, StepLanded, StepPress, StepQueuePlanner, StepTaken};
use super::loop_control::{loop_range_fractions, LoopControl, LoopEvent};
use super::seek_precision::{
    half_frame_ms, is_seek_made, plan_set_time, MpvSeekDriver, SeekAim, SeekCall, SeekIssued,
    SeekPrecision, StepCommand,
};
use super::time_ahead::{MarkKind, TimeAhead, TimeAheadBlock, LOOP_HEADSPACE_MS};
use super::timer_worker::TimerWorker;

/// What [`SessionLoop::observe`] did with a report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObserveAction {
    /// The timer is now aimed at the next mark.
    Armed,
    /// The report belongs to a seek still landing: nothing to decide yet.
    Seeking,
    /// Not playing: nothing to aim and nothing to decide.
    Paused,
    /// The report was past the loop's end (or behind its start): a jump ran.
    Looped,
    /// Nothing to aim at: no loop end set, or the mark is beyond a report.
    Idle,
}

/// The result of one report.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ObserveOutcome {
    /// What the report did.
    pub action: ObserveAction,
    /// The mark the timer is aimed at, when it is.
    pub due_ms: Option<i64>,
    /// Where a jump went, when one ran.
    pub jump_target_ms: Option<i64>,
    /// The position the report carried.
    pub position_ms: i64,
}

/// The loop as the shell draws it: the parameters, the effective bounds and the
/// highlight segment as fractions of the bar.
#[derive(Debug, Clone, PartialEq)]
pub struct LoopSnapshot {
    /// The video's own `loop_start`.
    pub loop_start_ms: Option<i64>,
    /// The video's own `loop_end`.
    pub loop_end_ms: Option<i64>,
    /// Whether each pass starts somewhere at random.
    pub is_start_random: bool,
    /// `loop_start`'s effective value (`0` when unset).
    pub effective_start_ms: i64,
    /// `loop_end`'s effective value (the duration when unset).
    pub effective_end_ms: i64,
    /// The duration the fractions were taken against.
    pub duration_ms: i64,
    /// The highlight's left edge, `0..=1`.
    pub start_fraction: f64,
    /// The highlight's width, `0..=1`.
    pub width_fraction: f64,
    /// Whether reaching the end only starts the video over.
    pub is_end_a_loop: bool,
}

/// What one frame-step press did.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameStepOutcome {
    /// The press only paused (upstream's first press while playing).
    pub paused: bool,
    /// A step command went to the player.
    pub sent: bool,
    /// How many presses still wait behind the step in flight.
    pub queued: usize,
    /// The command, for the shell's trace and for `cargo test`.
    pub command: Option<StepCommand>,
}

impl FrameStepOutcome {
    /// The `sent` case.
    fn sent(command: Option<StepCommand>, queued: usize) -> Self {
        Self {
            paused: false,
            sent: true,
            queued,
            command,
        }
    }
}

/// One attached session's loop runtime.
pub struct SessionLoop {
    core: Arc<Mutex<LoopRuntime>>,
    timer: TimerWorker,
}

impl std::fmt::Debug for SessionLoop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let runtime = self.lock();
        f.debug_struct("SessionLoop")
            .field("control", &runtime.control)
            .field("precision", &runtime.precision)
            .field("loop_jumps", &runtime.loop_jumps)
            .finish()
    }
}

struct LoopRuntime {
    session: Arc<PlayerSession>,
    epoch: Instant,
    control: LoopControl,
    precision: SeekPrecision,
    time_ahead: TimeAhead,
    block: TimeAheadBlock,
    /// The last seek's target: a report that has not reached it yet says
    /// nothing about the loop (upstream `_seek_target`).
    seek_target_ms: Option<i64>,
    steps: StepQueuePlanner,
    seeks: MpvSeekDriver,
    loop_jumps: u64,
}

impl LoopRuntime {
    fn new(session: Arc<PlayerSession>) -> Self {
        let snapshot = session.snapshot();
        let control = LoopControl {
            loop_start: snapshot.loop_start_ms,
            loop_end: snapshot.loop_end_ms,
            is_start_random: false,
        };
        let mut runtime = Self {
            session,
            epoch: Instant::now(),
            control,
            precision: SeekPrecision::default(),
            time_ahead: TimeAhead::new(),
            block: TimeAheadBlock::new(),
            seek_target_ms: None,
            steps: StepQueuePlanner::new(),
            seeks: MpvSeekDriver::new(),
            loop_jumps: 0,
        };
        runtime.adopt_snapshot(&snapshot);
        runtime
    }

    fn now_s(&self) -> f64 {
        self.epoch.elapsed().as_secs_f64()
    }

    /// Take the session's snapshot into the block the scheduler reads.
    fn adopt_snapshot(&mut self, snapshot: &crate::engine::SessionSnapshot) {
        self.block.time_ms = snapshot.live_position_ms.max(0);
        self.block.length_ms = snapshot.duration_ms.max(0);
        self.block.rate = if snapshot.rate.is_finite() && snapshot.rate > 0.0 {
            snapshot.rate
        } else {
            1.0
        };
        self.block.is_paused = snapshot.playback != PlaybackState::Playing;
        self.block.is_video_initialized = snapshot.status != SessionStatus::Loading;
        self.block.is_seek_on_its_way = self.seek_target_ms.is_some();
        self.block.loop_end_param_ms = self.control.loop_end;
    }

    fn step_input(&self, end_action: VideoEndAction) -> StepInput {
        StepInput {
            fps: 0.0,
            time_ms: self.block.time_ms,
            frames: 0,
            loop_start_param: self.control.loop_start,
            loop_end_param: self.control.loop_end,
            length_ms: self.block.length_ms,
            steps_own_frames: true,
            is_paused: self.block.is_paused,
            end_action,
        }
    }

    /// `time_changed`'s tail, under the runtime lock; a jump or an exact
    /// fallback is answered for the caller to run outside it.
    fn observe_locked(&mut self) -> (ObserveOutcome, Option<i64>, Vec<SeekIssued>) {
        let snapshot = self.session.snapshot();
        self.adopt_snapshot(&snapshot);

        let now = self.now_s();
        self.time_ahead.note_report(now);

        // A report from a seek still landing says nothing about the loop. One
        // that reaches the target is the seek's landing: it decides in this
        // very report, like upstream's `_follow_seek` + `time_changed`
        // (`video_block.py:1772`).
        let target_before = self.seek_target_ms;
        let mut cleared_target = false;
        if let Some(target) = self.seek_target_ms
            && is_seek_made(self.block.time_ms, target, self.block.rate)
        {
            self.seek_target_ms = None;
            cleared_target = true;
        }
        if cleared_target && self.seek_target_ms.is_none() {
            self.block.is_seek_on_its_way = false;
        }

        // Upstream checks the forward key-frame guard on every
        // `PLAYBACK_RESTART` (`player.py:1926`); the report that lands the seek
        // is this app's restart signal, and a landing at or behind where the
        // seek started is mpv having gone to the file's start. The exact
        // fallback goes out as the caller's command.
        let forward_fallback = self.failed_forward_seek(target_before);
        if let Some(command) = forward_fallback.first() {
            self.seek_target_ms = Some((command.at_s * 1000.0).round() as i64);
            self.block.is_seek_on_its_way = true;
            self.time_ahead.cancel();
            return (
                ObserveOutcome {
                    action: ObserveAction::Seeking,
                    due_ms: None,
                    jump_target_ms: None,
                    position_ms: self.block.time_ms,
                },
                None,
                forward_fallback,
            );
        }

        if self.seek_target_ms.is_some() {
            self.time_ahead.cancel();
            return (
                ObserveOutcome {
                    action: ObserveAction::Seeking,
                    due_ms: None,
                    jump_target_ms: None,
                    position_ms: self.block.time_ms,
                },
                None,
                Vec::new(),
            );
        }

        let mut outcome = ObserveOutcome {
            action: ObserveAction::Idle,
            due_ms: None,
            jump_target_ms: None,
            position_ms: self.block.time_ms,
        };

        if snapshot.playback != PlaybackState::Playing {
            self.time_ahead.cancel();
            outcome.action = ObserveAction::Paused;
            return (outcome, None, Vec::new());
        }

        let loop_start = self.control.effective_start();
        let loop_end = self.control.effective_end(self.block.length_ms);

        // 100 ms headspace for a slow callback: a report well behind the loop's
        // start is a wrap that already happened, not a seek.
        if self.block.time_ms < loop_start - LOOP_HEADSPACE_MS {
            self.time_ahead.cancel();
            outcome.action = ObserveAction::Looped;
            outcome.jump_target_ms = Some(loop_start);
            return (outcome, Some(loop_start), Vec::new());
        }

        if self.block.time_ms > loop_end {
            self.time_ahead.cancel();
            if self.control.is_end_a_loop(snapshot.end_action) {
                outcome.action = ObserveAction::Looped;
                outcome.jump_target_ms = Some(loop_start);
                return (outcome, Some(loop_start), Vec::new());
            }
            return (outcome, None, Vec::new());
        }

        match self.time_ahead.aim(&self.block) {
            Some(mark) => {
                outcome.action = ObserveAction::Armed;
                outcome.due_ms = Some(mark.due_ms);
            }
            None => {
                outcome.action = ObserveAction::Idle;
            }
        }
        (outcome, None, Vec::new())
    }

    /// `_check_forward_seek`'s landing check, wired into the report path.
    ///
    /// `PlayerSession::seek_seconds` publishes a seek's target at once
    /// (`live_position_ms = at_s`), so the first report after an issued seek
    /// is the runtime's own optimistic value and says nothing about where mpv
    /// went: it must not spend the guard. The first report that differs from
    /// that target is mpv's: when it is at or behind where the seek started,
    /// mpv answered a forward key-frame seek by going to the file's start and
    /// the exact fallback is the answer; a report past the start is the seek
    /// landing where it should, and the guard is spent there (once only, like
    /// upstream's `_forward_seek, self._forward_seek = ..., None`).
    fn failed_forward_seek(&mut self, target_before: Option<i64>) -> Vec<SeekIssued> {
        if self.seeks.forward_seek().is_none() {
            return Vec::new();
        }
        if target_before == Some(self.block.time_ms) {
            return Vec::new();
        }
        let landed_s = self.block.time_ms as f64 / 1000.0;
        self.seeks.check_forward_seek(Some(landed_s))
    }
}

impl SessionLoop {
    /// Attach to `session`: adopt its loop bounds and start the timer worker.
    pub fn attach(session: Arc<PlayerSession>) -> Result<Self, String> {
        let core = Arc::new(Mutex::new(LoopRuntime::new(session)));
        let weak = Arc::downgrade(&core);
        let timer = TimerWorker::spawn("np-loop-timer", move || fire_loop_mark(&weak))
            .map_err(|error| format!("cannot start the loop timer: {error}"))?;
        Ok(Self { core, timer })
    }

    /// The session this runtime drives.
    pub fn session(&self) -> Arc<PlayerSession> {
        Arc::clone(&self.lock().session)
    }

    /// The loop bounds and random flag.
    pub fn control(&self) -> LoopControl {
        self.lock().control
    }

    /// How many loop jumps the timer made (a debug and test counter).
    pub fn loop_jumps(&self) -> u64 {
        self.lock().loop_jumps
    }

    /// The seek precision in effect.
    pub fn precision(&self) -> SeekPrecision {
        self.lock().precision
    }

    /// Set the seek precision (`player/mpv_seek_precision`).
    pub fn set_precision(&self, precision: SeekPrecision) {
        self.lock().precision = precision;
    }

    /// The loop as the bar draws it.
    pub fn state(&self) -> LoopSnapshot {
        let runtime = self.lock();
        let duration = runtime.block.length_ms;
        let (start_fraction, width_fraction) = loop_range_fractions(
            runtime.control.loop_start,
            runtime.control.loop_end,
            duration,
        );
        LoopSnapshot {
            loop_start_ms: runtime.control.loop_start,
            loop_end_ms: runtime.control.loop_end,
            is_start_random: runtime.control.is_start_random,
            effective_start_ms: runtime.control.effective_start(),
            effective_end_ms: runtime.control.effective_end(duration),
            duration_ms: duration,
            start_fraction,
            width_fraction,
            is_end_a_loop: runtime
                .control
                .is_end_a_loop(runtime.session.snapshot().end_action),
        }
    }

    /// `loop.set_start`: the loop's start at where the video is.
    pub fn set_start_here(&self) -> LoopEvent {
        self.with_position(|runtime, time_ms, length_ms| {
            let share = runtime.control.set_start(time_ms, length_ms);
            runtime.control.event_for(share, None)
        })
    }

    /// `loop.set_end`: the loop's end at where the video is.
    pub fn set_end_here(&self) -> LoopEvent {
        self.with_position(|runtime, time_ms, length_ms| {
            let share = runtime.control.set_end(time_ms, length_ms);
            runtime.control.event_for(None, share)
        })
    }

    /// `set_start_time`: an explicit start (upstream ignores an invalid one).
    pub fn set_start_time(&self, new_time: Option<i64>) -> LoopEvent {
        self.with_position(|runtime, _time_ms, length_ms| {
            let share = runtime.control.set_start_time(new_time, length_ms);
            runtime.control.event_for(share, None)
        })
    }

    /// `set_end_time`: an explicit end.
    pub fn set_end_time(&self, new_time: Option<i64>) -> LoopEvent {
        self.with_position(|runtime, _time_ms, length_ms| {
            let share = runtime.control.set_end_time(new_time, length_ms);
            runtime.control.event_for(None, share)
        })
    }

    /// `loop.reset`: clear both sides.
    pub fn reset(&self) -> LoopEvent {
        self.with_position(|runtime, _time_ms, length_ms| {
            let (start, end) = runtime.control.reset(length_ms);
            runtime.control.event_for(start, end)
        })
    }

    /// `set_random`: keep the flag, and drop any armed mark (a random pass has
    /// to land first).
    pub fn set_random(&self, is_start_random: bool) -> LoopEvent {
        let mut runtime = self.lock();
        runtime.control.set_random(is_start_random);
        runtime.time_ahead.cancel();
        let event = runtime.control.event_for(None, None);
        drop(runtime);
        self.sync_timer();
        event
    }

    /// `toggle_random`.
    pub fn toggle_random(&self) -> LoopEvent {
        let current = self.lock().control.is_start_random;
        self.set_random(!current)
    }

    /// Apply a change to the session's own loop bounds, so the engine's
    /// end-of-file loop and the scheduler agree.
    ///
    /// The invalid order never reaches the session: upstream's setter ignores
    /// it, and `PlayerSession::set_loop_range` would answer an error instead.
    pub fn commit_to_session(&self) -> Result<(), String> {
        let (start, end) = {
            let runtime = self.lock();
            (runtime.control.loop_start, runtime.control.loop_end)
        };
        self.session()
            .set_loop_range(start, end)
            .map_err(|error| error.to_string())
    }

    /// One report (upstream `time_changed`): note it, then decide.
    pub fn observe(&self) -> ObserveOutcome {
        let (outcome, jump, fallbacks) = {
            let mut runtime = self.lock();
            runtime.observe_locked()
        };
        if let Some(target) = jump {
            self.jump_to(target);
        }
        for command in fallbacks {
            if let Err(error) = self.session().seek_seconds(command.at_s, command.flags) {
                eprintln!(
                    "nativeplayer: the exact fallback seek to {} s was refused: {error}",
                    command.at_s
                );
            }
        }
        self.sync_timer();
        outcome
    }

    /// `_seek_loop_start`: an exact seek to where a pass starts.
    pub fn seek_to_loop_start(&self) -> Result<i64, String> {
        let target = self.control().effective_start();
        self.jump_to(target);
        Ok(target)
    }

    /// A precision-aware absolute seek (`VideoFrameMpv.set_time`).
    ///
    /// The forward key-frame guard is armed *after* the command is dispatched
    /// (upstream's command callback, `_on_forward_seek_taken`), and only when
    /// dispatch succeeded: a refused command has no landing to check.
    pub fn seek_absolute_for(
        &self,
        target_ms: i64,
        aim: SeekAim,
        fps: Option<f64>,
    ) -> Result<Vec<SeekCall>, String> {
        let (plan, commands, seek_no) = {
            let mut runtime = self.lock();
            let plan = plan_set_time(
                runtime.precision,
                aim,
                target_ms,
                Some(runtime.block.time_ms),
                fps,
            );
            let commands = runtime.issue(&plan.calls)?;
            let seek_no = runtime.seeks.seeks_made();
            (plan, commands, seek_no)
        };
        match self.run_commands(commands) {
            Ok(()) => {
                self.lock().seeks.on_command_taken(seek_no, true);
            }
            Err(error) => {
                self.lock().seeks.on_command_taken(seek_no, false);
                return Err(error);
            }
        }
        Ok(plan.calls)
    }

    /// `seek_shift_ms` then `seek`: shift the time across the loop segment and
    /// seek to where it lands (`VideoBlock.seek_shift_ms`).
    ///
    /// Answers `(where it went, end_action_ran)`: a shift past an end that does
    /// not loop runs the end action instead of seeking, and the engine's own
    /// end-of-file rules own what that action is (SPEC §7.7).
    pub fn seek_shift(&self, delta_ms: i64, aim: SeekAim) -> Result<(i64, bool), String> {
        let (target, commands, seek_no) = {
            let mut runtime = self.lock();
            let end_action = runtime.session.snapshot().end_action;
            let input = runtime.step_input(end_action);
            match seek_shift_ms(&input, delta_ms) {
                ShiftOutcome::Seek(seek_ms) => {
                    let seek_ms = clamp_to_loop(&input, seek_ms);
                    let plan = plan_set_time(runtime.precision, aim, seek_ms, Some(input.time_ms), None);
                    let commands = runtime.issue(&plan.calls)?;
                    let seek_no = runtime.seeks.seeks_made();
                    (seek_ms, commands, seek_no)
                }
                ShiftOutcome::EndAction => {
                    runtime.time_ahead.cancel();
                    return Ok((input.time_ms, true));
                }
            }
        };
        match self.run_commands(commands) {
            Ok(()) => {
                self.lock().seeks.on_command_taken(seek_no, true);
            }
            Err(error) => {
                self.lock().seeks.on_command_taken(seek_no, false);
                return Err(error);
            }
        }
        self.sync_timer();
        Ok((target, false))
    }

    /// One frame-step press: pause first while playing, then queue or send.
    pub fn frame_step(&self, direction: i32) -> Result<FrameStepOutcome, String> {
        let playing = {
            let mut runtime = self.lock();
            // The session is the truth about whether it is playing: the block
            // may be a report old.
            let snapshot = runtime.session.snapshot();
            runtime.adopt_snapshot(&snapshot);
            !runtime.block.is_paused
        };
        if playing {
            self.session().pause().map_err(|error| error.to_string())?;
            self.lock().time_ahead.cancel();
            self.sync_timer();
            return Ok(FrameStepOutcome {
                paused: true,
                sent: false,
                queued: 0,
                command: None,
            });
        }

        let (outcome, command) = {
            let mut runtime = self.lock();
            let now = runtime.now_s();
            let next_seek = runtime.seeks.seeks_made() + 1;
            match runtime.steps.step_frame(direction, now, next_seek) {
                StepPress::Queued => (
                    FrameStepOutcome {
                        paused: false,
                        sent: false,
                        queued: runtime.steps.steps_due(),
                        command: None,
                    },
                    None,
                ),
                StepPress::Send(command) => {
                    let issued = runtime.seeks.send_step(direction);
                    runtime.time_ahead.cancel();
                    let queued = runtime.steps.steps_due();
                    (FrameStepOutcome::sent(Some(command.clone()), queued), Some((command, issued.0)))
                }
            }
        };
        if let Some((command, seek_no)) = command {
            match self.send_step_command(&command) {
                // The command succeeded: its landing is what advances the
                // burst (`_step_taken`), so record the take now that dispatch
                // is done.
                Ok(()) => {
                    self.lock().steps.on_step_taken(seek_no, true);
                }
                Err(error) => {
                    self.lock().steps.on_step_taken(seek_no, false);
                    return Err(error);
                }
            }
        }
        self.sync_timer();
        Ok(outcome)
    }

    /// The step landed (`player.py:1923`): the next queued step goes, or the
    /// burst is over.
    ///
    /// A landing only advances the burst when the step in flight had its
    /// command callback confirm it (`if self._step_seek is not None and
    /// self._step_taken == self._step_seek`, `player.py:1918-1921`): a
    /// `PLAYBACK_RESTART` that belongs to something else must leave the queue
    /// alone.
    pub fn step_landed(&self) -> Result<FrameStepOutcome, String> {
        let (landed, next_seek) = {
            let mut runtime = self.lock();
            if !runtime.steps.is_step_taken() {
                return Ok(FrameStepOutcome {
                    paused: false,
                    sent: false,
                    queued: runtime.steps.steps_due(),
                    command: None,
                });
            }
            let now = runtime.now_s();
            let next_seek = runtime.seeks.seeks_made() + 1;
            (runtime.steps.on_step_landed(now, next_seek), next_seek)
        };
        match landed {
            StepLanded::Drained => Ok(FrameStepOutcome {
                paused: false,
                sent: false,
                queued: 0,
                command: None,
            }),
            StepLanded::Send(command) => {
                let direction = match &command {
                    StepCommand::Seek { .. } => 1,
                    StepCommand::FrameBackStep => -1,
                };
                {
                    let mut runtime = self.lock();
                    runtime.seeks.send_step(direction);
                }
                let queued = self.lock().steps.steps_due();
                match self.send_step_command(&command) {
                    Ok(()) => {
                        self.lock().steps.on_step_taken(next_seek, true);
                    }
                    Err(error) => {
                        self.lock().steps.on_step_taken(next_seek, false);
                        return Err(error);
                    }
                }
                Ok(FrameStepOutcome::sent(Some(command), queued))
            }
        }
    }

    /// The seek number of the step in flight, if any (the gate's key).
    pub fn step_seek(&self) -> Option<u64> {
        self.lock().steps.step_seek()
    }

    /// Forget the take confirmation of the step in flight. Production never
    /// needs this: [`SessionLoop::frame_step`] and
    /// [`SessionLoop::step_landed`] record it as soon as a step command is
    /// accepted. It exists so a test can prove the gate holds a stray restart.
    #[doc(hidden)]
    pub fn clear_step_taken(&self) {
        self.lock().steps.clear_taken();
    }

    /// The step command's callback (`_on_step_taken`).
    pub fn note_step_taken(&self, seek_no: u64, ok: bool) -> StepTaken {
        self.lock().steps.on_step_taken(seek_no, ok)
    }

    /// An ordinary seek or a reload leaves no queued steps.
    pub fn drop_steps(&self) {
        let mut runtime = self.lock();
        runtime.steps.drop_steps();
        runtime.seeks = MpvSeekDriver::new();
    }

    /// The forward key-frame guard's landing check (`_check_forward_seek`):
    /// when a forward key-frame seek landed at or before where it started, go
    /// there exactly instead.
    pub fn check_forward_seek(&self, landed_s: Option<f64>) -> Result<usize, String> {
        let issued = {
            let mut runtime = self.lock();
            let issued = runtime.seeks.check_forward_seek(landed_s);
            if let Some(command) = issued.first() {
                runtime.seek_target_ms = Some((command.at_s * 1000.0).round() as i64);
            }
            issued
        };
        let count = issued.len();
        for command in issued {
            self.session()
                .seek_seconds(command.at_s, command.flags)
                .map_err(|error| error.to_string())?;
        }
        Ok(count)
    }

    // -- plumbing -------------------------------------------------------

    /// The runtime lock.
    ///
    /// Lock-order invariant for [`TimerWorker`]: **no caller may hold this
    /// mutex across a blocking libmpv call**, and no caller may take it inside
    /// libmpv's event thread. Every command this runtime sends runs after the
    /// guard is dropped (`observe`/`jump_to`/`run_commands`/`send_step_command`
    /// collect and release first), so the timer's callback — which takes this
    /// mutex only to re-check the mark and then issues its seek outside it —
    /// always makes progress. That is what lets `TimerWorker::drop` wake the
    /// worker and join it promptly (`dropping_the_worker_stops_it_promptly`).
    fn lock(&self) -> MutexGuard<'_, LoopRuntime> {
        self.core
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    fn with_position<T>(&self, with: impl FnOnce(&mut LoopRuntime, i64, i64) -> T) -> T {
        let mut runtime = self.lock();
        let snapshot = runtime.session.snapshot();
        let time_ms = snapshot.live_position_ms.max(0);
        let length_ms = snapshot.duration_ms.max(0);
        runtime.adopt_snapshot(&snapshot);
        with(&mut runtime, time_ms, length_ms)
    }

    /// An exact seek to `target_ms`, the loop's own (never the viewer's).
    fn jump_to(&self, target_ms: i64) {
        {
            let mut runtime = self.lock();
            runtime.loop_jumps += 1;
            runtime.seek_target_ms = Some(target_ms);
            runtime.time_ahead.cancel();
            runtime.steps.drop_steps();
            // Upstream's loop jump is a `seek_exact`, which drops the forward
            // guard (`player.py:1179`); this one goes through the engine's
            // whole-millisecond seek, so the guard has to be disarmed here.
            runtime.seeks.clear_forward_seek();
        }
        if let Err(error) = self.session().seek_absolute_ms(target_ms, true) {
            eprintln!("nativeplayer: the loop jump to {target_ms} ms was refused: {error}");
        }
    }

    fn send_step_command(&self, command: &StepCommand) -> Result<(), String> {
        let session = self.session();
        match command {
            StepCommand::Seek { at_s, flags } => session
                .seek_seconds(*at_s, flags)
                .map_err(|error| error.to_string()),
            StepCommand::FrameBackStep => session
                .step_frame_back()
                .map_err(|error| error.to_string()),
        }
    }

    /// Arm or disarm the worker from the scheduler's own state.
    fn sync_timer(&self) {
        let (running, timeout) = {
            let runtime = self.lock();
            (
                runtime.time_ahead.timer_running(),
                runtime.time_ahead.timer_timeout_ms(),
            )
        };
        match (running, timeout) {
            (true, Some(ms)) => self.timer.arm(ms),
            _ => self.timer.cancel(),
        }
    }

    fn run_commands(&self, commands: Vec<IssuedCommand>) -> Result<(), String> {
        for command in commands {
            match command {
                IssuedCommand::Seek { at_s, flags } => self
                    .session()
                    .seek_seconds(at_s, flags)
                    .map_err(|error| error.to_string())?,
            }
        }
        Ok(())
    }
}

impl LoopRuntime {
    /// Turn the block's plan into commands, number the seeks and arm the
    /// forward guard. Runs under the runtime lock; the caller sends them.
    ///
    /// An ordinary seek leaves no queued frame steps behind: upstream drops the
    /// burst inside `seek_exact`/`seek_key_frame` (`player.py:1179,1195`), and
    /// every seek of this runtime goes through one of the two here.
    fn issue(&mut self, calls: &[SeekCall]) -> Result<Vec<IssuedCommand>, String> {
        let mut commands = Vec::with_capacity(calls.len());
        for call in calls {
            match call {
                SeekCall::StepFrame(_) => {
                    return Err("a frame step is not a seek".to_owned());
                }
                SeekCall::SeekExact { at_s } => {
                    self.steps.drop_steps();
                    let issued = self.seeks.seek_exact(*at_s);
                    commands.extend(self.map_issued(issued));
                    self.seek_target_ms = Some((at_s * 1000.0).round() as i64);
                }
                SeekCall::SeekKeyFrame { at_s, exact_s, from_s } => {
                    self.steps.drop_steps();
                    let issued = self.seeks.seek_key_frame(*at_s, *exact_s, *from_s);
                    commands.extend(self.map_issued(issued));
                    self.seek_target_ms = Some((at_s * 1000.0).round() as i64);
                }
            }
        }
        self.time_ahead.cancel();
        Ok(commands)
    }

    fn map_issued(&self, issued: Vec<super::seek_precision::SeekIssued>) -> Vec<IssuedCommand> {
        issued
            .into_iter()
            .map(|issued| IssuedCommand::Seek {
                at_s: issued.at_s,
                flags: issued.flags,
            })
            .collect()
    }
}

/// A command the runtime decided on, run outside the runtime lock.
#[derive(Debug, Clone, PartialEq)]
enum IssuedCommand {
    Seek { at_s: f64, flags: &'static str },
}

/// The timer's callback: re-check the mark and, when it is the loop's end, go
/// back to where a pass starts.
fn fire_loop_mark(core: &Weak<Mutex<LoopRuntime>>) {
    let Some(core) = core.upgrade() else {
        return;
    };

    let session = {
        let mut runtime = core.lock().unwrap_or_else(|error| error.into_inner());
        let snapshot = runtime.session.snapshot();
        runtime.adopt_snapshot(&snapshot);

        let now = runtime.now_s();
        let block = runtime.block.clone();
        let fired = runtime.time_ahead.fire_timer(now, &block);
        match fired {
            Some(mark) if mark.kind == MarkKind::LoopEnd => {
                runtime.loop_jumps += 1;
                runtime.seek_target_ms = Some(runtime.control.effective_start());
                runtime.steps.drop_steps();
                runtime.seeks.clear_forward_seek();
                Some((Arc::clone(&runtime.session), runtime.control.effective_start()))
            }
            _ => None,
        }
    };

    if let Some((session, target_ms)) = session
        && let Err(error) = session.seek_absolute_ms(target_ms, true)
    {
        eprintln!("nativeplayer: the loop jump to {target_ms} ms was refused: {error}");
    }
}

/// The half-frame offset of `fps`, re-exported for the bridge's JSON.
pub fn half_frame_for(fps: Option<f64>) -> f64 {
    half_frame_ms(fps)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_half_frame_helper_matches_the_planner() {
        assert_eq!(half_frame_for(Some(25.0)), 20.0);
        assert_eq!(half_frame_for(None), 0.0);
        assert_eq!(half_frame_for(Some(0.0)), 0.0);
    }
}
