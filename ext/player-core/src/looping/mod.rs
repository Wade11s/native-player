//! Exact seeking, frame stepping and A-B loops (P2.1, issue #16): SPEC §7.5
//! (the loop), §7.6 (seeking) and §7.7 (transport and end actions).
//!
//! The mechanism is upstream GridPlayer's, and the evidence for choosing it is
//! [`docs/decisions/0002-loop-mechanism.md`]: **libmpv's native `ab-loop-a`/
//! `ab-loop-b` is never set**. `git grep ab-loop` over upstream's `gridplayer/`
//! finds the two names only in the option whitelist that `mpv.conf` may carry
//! (`mpv_player/conf.py:87-88`), never in a command; the app loops by timing the
//! loop's end with [`time_ahead`] and then seeking exactly to the loop's start.
//! That is also what makes a loop land within one frame instead of at mpv's own
//! `ab-loop` granularity, and it keeps the seam (`MediaSource { uri, options }`)
//! clean.
//!
//! Layers, from the pure bottom up:
//!
//! - [`time_ahead`] — the deterministic scheduler: when to check the loop's end
//!   between reports, with the overdue `max(gap) * 1.25` rule and the round-half
//!   to even timeout.
//! - [`seek_precision`] — `SeekPrecision`/`SeekAim`, the half-frame offset that
//!   makes an exact seek land on the frame asked for, the argv formatting that
//!   keeps sub-millisecond precision, and the forward key-frame guard that stops
//!   a fast seek near the end from wrapping to `00:00`.
//! - [`frame_step`] — the block's frame target (`round((frame + 1 + 0.5) *
//!   ms_per_frame)`, the pause-first press) and the player's burst queue with the
//!   five-second give-up rule.
//! - [`loop_control`] — how the viewer sets the loop: an invalid order is
//!   ignored, never swapped; clearing emits `0`/`100.0`.
//! - [`timer_worker`] — the one worker thread that waits out a mark
//!   (`Condvar::wait_timeout`, generation-cancelled), never a JS timer.
//! - [`session_loop`] — one attached session's runtime over
//!   [`crate::engine::PlayerSession`]: the report hook, the loop jump, the step
//!   queue and the precision-aware seek.
//! - [`bridge`] — `LoopSeek`, the `#[module]` TSX imports.
//!
//! Every rule above is proved twice: verbatim against the committed upstream
//! golden oracle (`tests/loop_seek_oracle.rs`, 184 TimeAhead scenarios /
//! 4,458 step states, 3,600 seek-precision cases, 100 forward-guard cases, 48
//! loop sequences, 6,336 frame-step cases, 99 wrap cases), and end to end on
//! this machine's real libmpv where one is installed
//! (`tests/loop_seek_real.rs`, which self-skips on a runner without libmpv).

pub mod bridge;
pub mod frame_step;
pub mod loop_control;
pub mod seek_precision;
pub mod session_loop;
pub mod time_ahead;
pub mod timer_worker;

pub use bridge::{seek_aim_for_command, LoopSeek};
pub use frame_step::{
    clamp_to_loop, resolve_loop_bound_seek, seek_shift_ms, step_frame, PlannedSeek, ShiftOutcome,
    StepInput, StepLanded, StepOutcome, StepPress, StepQueuePlanner, StepTaken,
};
pub use loop_control::{
    apply_loop_to_video, loop_from_video, loop_range_fractions, LoopControl, LoopEvent,
};
pub use seek_precision::{
    half_frame_ms, plan_set_time, seconds_text, seek_command_argv, MpvSeekDriver, SeekAim,
    SeekCall, SeekIssued, SeekPrecision, SetTimePlan, StepCommand, FLAGS_ABSOLUTE_EXACT,
    FLAGS_ABSOLUTE_KEYFRAMES, FLAGS_RELATIVE_EXACT, NEXT_FRAME_S, SEEK_PRECISION_DEFAULT,
    SEEK_PRECISION_SETTING_KEY, SEEK_STEP_KEYS, STEP_GIVE_UP_S, TIME_REPORT_MS,
};
pub use session_loop::{
    half_frame_for, FrameStepOutcome, LoopSnapshot, ObserveAction, ObserveOutcome, SessionLoop,
};
pub use time_ahead::{
    MarkKind, TimeAhead, TimeAheadBlock, TimeAheadMark, GAPS_KEPT, GAP_MAX_S, LOOP_HEADSPACE_MS,
    OVERDUE_FACTOR, PAST_MS, REACH_MS,
};
pub use timer_worker::TimerWorker;
