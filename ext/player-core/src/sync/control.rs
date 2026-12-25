//! The offset and hold state machine (P2.4, issue #19): a faithful port of
//! upstream `gridplayer/widgets/video_block_sync.py` at commit `0d39520`.
//!
//! A video's offset says where it is: the same moment that much later in its
//! file than in one at 0 (`models/video.py:195-197`). The moment the cells
//! share is **`shared_time(t) = t - offset`**, and a target goes to
//! **`target = shared + own_offset`**. That sign convention is what the
//! committed oracle proves step by step (`sync_oracle.json`, scenario
//! `timecode_offsets_and_non_leader_rule`, and upstream's
//! `tests/test_sync_offset.py::TestShared`): a follower with offset `-3000`
//! goes to `7000` when the leader is at `10000`, and to `70000` with `+60000`.
//!
//! Held out of its file, a video waits on its first frame (`WAITING`) or stays
//! on its last (`ENDED`, `END_HOLD_MS = 250` before its end) and plays on when
//! the shared time comes back into it.
//!
//! Everything synchronous is here, with no session, no timer thread and no
//! wall clock: `now_ms` is set by the caller (a deterministic constant in the
//! oracle replay), so every rule is reproducible. Upstream's three `QTimer`s
//! (`_start_timer`, `_hold_timer`, the catch-up's 0 ms single shot) are kept as
//! **due times** in the caller's clock, and `SyncCoordinator::tick` fires the
//! ones that are due — the same three entry points upstream's timer slots call
//! (`_start_on_time`, `_check_hold`, `_seek_to_catch_up`).

use crate::sync::model::{round_half_even, SyncEffect, SyncHold, MAX_OFFSET_MS};

// Upstream constants, verbatim (`widgets/video_block_sync.py:43-84`).
/// Held on its last frame this far before its end: the end itself would be its
/// end action's.
pub const END_HOLD_MS: i64 = 250;
/// A start this close is timed, not left to the next report of the time.
pub const START_REACH_MS: i64 = 600;
/// Out of step by this much within so long of being put into the shared time,
/// it is caught up.
pub const CATCH_UP_MS: i64 = 150;
/// How many reports are taken together to measure a gap.
pub const CATCH_UP_REPORTS: usize = 2;
/// How many times it is caught up at most.
pub const CATCH_UP_TRIES: u32 = 2;
/// How long after being put into the shared time it may be caught up.
pub const CATCH_UP_WITHIN_MS: i64 = 5000;
/// The most it is sent ahead by, before a seek time is learned.
pub const CATCH_UP_GUESS_MAX_MS: i64 = 500;
/// No further ahead than this.
pub const CATCH_UP_AHEAD_MAX_MS: i64 = 1500;
/// The time of one playing is taken on from its last report no further than
/// this.
pub const CLOCK_REACH_MS: i64 = 600;
/// Held, it is seen to stay paused where it was held this often.
pub const HOLD_CHECK_MS: i64 = 400;
/// For so many times.
pub const HOLD_CHECKS: u32 = 8;
/// Off by more than this, it is sent there again.
pub const HOLD_OFF_MS: i64 = 500;
/// Twice at most.
pub const HOLD_SEEKS: u32 = 2;
/// This far short of where a seek was aimed, the video still counts as on its
/// way there (`vlc_player/static.py:49`: `SEEK_LANDING_MS`).
///
/// Upstream's `arriving_time(seek_target, time_ms)` (`:82-92`) answers the
/// target while `0 <= target - time <= SEEK_LANDING_MS`, and `_follow_seek`
/// (`video_block.py:1842-1908`) drops `_seek_target` only once the time is seen
/// at, past, or far short of the aim — never on a first intermediate report.
pub const SEEK_LANDING_MS: i64 = 20_000;
/// How far past where a seek was aimed it can first be seen and still be that
/// seek arriving, at normal speed (`vlc_player/static.py:55`).
pub const SEEK_ARRIVAL_MS: i64 = 5_000;

/// A moment as the cell's bar and status line write it: `0:00`, `+0:03`,
/// `-1:00`, `+0:00.100` — signed, milliseconds only where there are some
/// (upstream `utils/time_txt.py:149-159`).
pub fn offset_txt(offset_ms: i64) -> String {
    if offset_ms == 0 {
        return "0:00".to_owned();
    }
    let sign = if offset_ms > 0 { "+" } else { "-" };
    let whole_ms = offset_ms.unsigned_abs() as i64;
    format!(
        "{sign}{}",
        timestamp_txt(whole_ms, 0, whole_ms % 1000 != 0)
    )
}

/// Upstream `timestamp_txt` (`utils/time_txt.py:121-137`).
fn timestamp_txt(time_ms: i64, length_ms: i64, is_precise: bool) -> String {
    let hours = time_ms.div_euclid(1000) / 3600;
    let minutes = (time_ms.div_euclid(1000) % 3600) / 60;
    let seconds = time_ms.div_euclid(1000) % 60;

    let time_txt = if hours > 0 || length_ms >= 3600 * 1000 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    };

    if is_precise {
        format!("{time_txt}.{:03}", time_ms % 1000)
    } else {
        time_txt
    }
}

/// Upstream `get_time_txt(seconds)` with no maximum and no strip
/// (`utils/time_txt.py:8-30`): `0:02`, `1:02`, `1:02:03`.
pub fn get_time_txt(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    let clock = if rest >= 3600 {
        format!("{:02}:{:02}:{:02}", rest / 3600, (rest % 3600) / 60, rest % 60)
    } else if rest >= 60 {
        format!("{:02}:{:02}", rest / 60, rest % 60)
    } else {
        format!("0:{rest:02}")
    };
    if days > 0 {
        format!("{days}d {clock}")
    } else {
        clock
    }
}

/// The play/pause/offset parameters of one cell (upstream `video_params`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VideoParams {
    /// Where seeks synced by the time put it (`sync_offset_ms`).
    pub sync_offset_ms: i64,
    /// The loop's start, when the viewer set one.
    pub loop_start: Option<i64>,
    /// The loop's end.
    pub loop_end: Option<i64>,
    /// Whether the player is paused (the state that landed, not the one on its
    /// way).
    pub is_paused: bool,
    /// The speed.
    pub rate: f64,
}

impl Default for VideoParams {
    fn default() -> Self {
        Self {
            sync_offset_ms: 0,
            loop_start: None,
            loop_end: None,
            is_paused: false,
            rate: 1.0,
        }
    }
}

/// One cell's synchronization state: the fields upstream's `SyncControl`
/// reads and writes synchronously, plus the block fields its methods need.
///
/// The cell records what the rules did as [`SyncEffect`]s; they are drained by
/// the coordinator (or the oracle harness) after each action. The cell also
/// keeps the position a seek landed at immediately, as upstream's own test
/// `Cell` fixture does (`tests/test_sync_offset.py:44-58`), so
/// `arriving_time()` is the target of a seek on its way.
#[derive(Debug, Clone)]
pub struct SyncCell {
    /// The cell id.
    pub id: String,
    /// The file's duration (`video_driver.length`).
    pub length_ms: i64,
    /// Whether the player is up (`is_video_initialized`).
    pub is_video_initialized: bool,
    /// Whether it can seek (`is_seekable`).
    pub is_seekable: bool,
    /// Whether it is a live stream.
    pub is_live: bool,
    /// Whether it is a still picture.
    pub is_still: bool,
    /// Whether a seek is on its way (`is_seek_on_its_way`).
    pub is_seek_on_its_way: bool,
    /// Whether single mode keeps it paused out of sight.
    pub is_hidden: bool,
    /// The session id, when it differs from the cell id (`CellDescriptor`):
    /// the id the shell's commands are applied by.
    pub session_id: Option<String>,
    /// Whether it has video tracks (`bool(video_tracks)`, `video_block.py:1095`):
    /// an audio-only cell's frame step pauses nobody.
    pub has_video: bool,
    /// Whether Play/Pause may change it (upstream `is_pausable`,
    /// `video_block.py:1563-1570`: a still that stays is not pausable).
    pub is_pausable: bool,
    /// Its last reported time (`block.time`).
    pub time_ms: i64,
    /// Where a seek on its way is going (`going_to`).
    pub going_to: Option<i64>,
    /// A play or pause sent and not yet reported (`pause_on_its_way`).
    pub pause_on_its_way: Option<bool>,
    /// Its parameters.
    pub params: VideoParams,
    /// Milliseconds per frame (`video_driver.get_ms_per_frame()`).
    pub ms_per_frame: f64,
    /// How seeks are synced (`_ctx.seek_sync_mode` at the cell).
    pub seek_sync_mode: crate::sync::model::SeekSyncMode,
    /// The file it plays.
    pub uri: String,

    /// The hold it is in, if any.
    pub hold: Option<SyncHold>,
    /// Whether it plays once let go.
    is_paused_after: bool,
    /// Tries left to be caught up.
    catch_up_tries: u32,
    /// Until when it may be caught up, in the caller's milliseconds.
    catch_up_until_ms: i64,
    /// How far ahead the last try was aimed.
    catch_up_ahead_ms: Option<i64>,
    /// How long a seek takes it, playing, as learned.
    seek_takes_ms: Option<i64>,
    /// How far out of step it was at each report of its own.
    gaps: Vec<f64>,
    /// Its last time reported playing.
    own_ms: Option<i64>,
    /// The shared time one playing last said, when (caller's ms), at what rate.
    clock_said: Option<(i64, i64, f64)>,
    /// Whether it was left out of step.
    is_left_out_of_step: bool,
    /// The catch-up seek made once the report is done with.
    catch_up_to_ms: Option<i64>,
    /// Where it was held.
    hold_ms: i64,
    /// How many hold checks are left.
    hold_checks: u32,
    /// How many hold seeks are left.
    hold_seeks: u32,
    /// The cell it is timed to start by.
    pub clock: Option<String>,

    /// When the start timer is due, in the caller's clock: upstream
    /// `_start_timer.start(math.ceil(left_ms / rate))`
    /// (`video_block_sync.py:363-369`).
    pub start_timer_due_ms: Option<i64>,
    /// When the hold watcher next checks that it is still where it was held:
    /// upstream `_hold_timer` every `HOLD_CHECK_MS`
    /// (`video_block_sync.py:538-576`).
    pub hold_timer_due_ms: Option<i64>,
    /// When the catch-up's seek is due: upstream's 0 ms single shot
    /// (`video_block_sync.py:136-140`), made once the report that asked for it
    /// is done with.
    pub catch_up_timer_due_ms: Option<i64>,
    /// The caller's clock (`monotonic()`), in **milliseconds** — injected,
    /// never read from the wall clock, so every timer path is deterministic.
    pub now_ms: i64,

    /// What the rules did, for the coordinator or the oracle replay to drain.
    pub effects: Vec<SyncEffect>,
}

impl SyncCell {
    /// A loaded, seekable local file at `offset_ms` in a `length_ms` file.
    pub fn new(id: impl Into<String>, offset_ms: i64, length_ms: i64) -> Self {
        Self {
            id: id.into(),
            length_ms,
            is_video_initialized: true,
            is_seekable: true,
            is_live: false,
            is_still: false,
            is_seek_on_its_way: false,
            is_hidden: false,
            session_id: None,
            has_video: true,
            is_pausable: true,
            time_ms: 0,
            going_to: None,
            pause_on_its_way: None,
            params: VideoParams {
                sync_offset_ms: offset_ms,
                ..VideoParams::default()
            },
            ms_per_frame: 40.0,
            seek_sync_mode: crate::sync::model::SeekSyncMode::Timecode,
            uri: String::new(),
            hold: None,
            is_paused_after: true,
            catch_up_tries: 0,
            catch_up_until_ms: 0,
            catch_up_ahead_ms: None,
            seek_takes_ms: None,
            gaps: Vec::new(),
            own_ms: None,
            clock_said: None,
            is_left_out_of_step: false,
            catch_up_to_ms: None,
            hold_ms: 0,
            hold_checks: 0,
            hold_seeks: 0,
            clock: None,
            start_timer_due_ms: None,
            hold_timer_due_ms: None,
            catch_up_timer_due_ms: None,
            now_ms: 0,
            effects: Vec::new(),
        }
    }

    /// The cell with its pause state (upstream fixture's `is_paused=`).
    pub fn paused(mut self, is_paused: bool) -> Self {
        self.params.is_paused = is_paused;
        self
    }

    /// The cell with a pause on its way (upstream fixture's
    /// `pause_on_its_way=`).
    pub fn with_pause_on_its_way(mut self, paused: Option<bool>) -> Self {
        self.pause_on_its_way = paused;
        self
    }

    /// The cell at a time (`block.time`).
    pub fn with_time(mut self, time_ms: i64) -> Self {
        self.time_ms = time_ms;
        self
    }

    /// The cell with a frame interval.
    pub fn with_ms_per_frame(mut self, ms_per_frame: f64) -> Self {
        self.ms_per_frame = ms_per_frame;
        self
    }

    /// The cell's offset.
    pub fn offset(&self) -> i64 {
        self.params.sync_offset_ms
    }

    /// Whether it is held out of the shared time.
    pub fn is_held(&self) -> bool {
        self.hold.is_some()
    }

    /// Whether it plays once let go.
    pub fn is_paused_after(&self) -> bool {
        self.is_paused_after
    }

    /// Whether it is being caught up (`monotonic() < _catch_up_until`).
    pub fn is_catching_up(&self) -> bool {
        self.now_ms < self.catch_up_until_ms
    }

    /// Whether its time is one to catch others up to.
    pub fn is_clock_to_catch_up_to(&self) -> bool {
        !self.is_catching_up() && !self.is_left_out_of_step && !self.is_own_loop()
    }

    /// Whether it is paused, or about to be.
    pub fn is_paused_soon(&self) -> bool {
        self.pause_on_its_way.unwrap_or(self.params.is_paused)
    }

    /// Where a seek on its way is going (`arriving_time`): the target while it
    /// is still short of the aim within `SEEK_LANDING_MS`, else the last time —
    /// upstream `arriving_time(time, seek_target)`
    /// (`vlc_player/static.py:82-92`).
    pub fn arriving_time(&self) -> i64 {
        match self.going_to {
            Some(target) if (0..=SEEK_LANDING_MS).contains(&(target - self.time_ms)) => target,
            _ => self.time_ms,
        }
    }

    /// A seek is on its way to `position_ms`: the coordinator calls this for
    /// every `Seek` it plans, so a later offset change sees the target rather
    /// than where the player still was (`block.arriving_time`).
    ///
    /// The target is kept — never dropped by the next report — until the time
    /// is seen to have landed: at the aim or past it (upstream's `ARRIVED`), or
    /// so far short that it cannot be this seek (`ASTRAY`, `_follow_seek`
    /// `video_block.py:1842-1908`).
    pub fn note_seek_issued(&mut self, position_ms: i64) {
        self.going_to = Some(position_ms);
    }

    /// Its own time reported (`time_changed`): the position, and the seek on its
    /// way cleared only once the time has landed (`_follow_seek`).
    pub fn note_reported_time(&mut self, time_ms: i64) {
        if let Some(target) = self.going_to {
            let is_landed = time_ms >= target || target - time_ms > SEEK_LANDING_MS;
            if is_landed {
                self.going_to = None;
            }
        }
        self.time_ms = time_ms;
    }

    /// The time shared by the videos synced, at a time of this one's:
    /// `time - offset` (`video_block_sync.py:180-183`).
    pub fn shared_time(&self, time_ms: i64) -> i64 {
        time_ms - self.offset()
    }

    /// Whether seeks go by the time (`_is_by_time`).
    pub fn is_by_time(&self) -> bool {
        self.seek_sync_mode == crate::sync::model::SeekSyncMode::Timecode
    }

    /// Whether it is looping a part of its own (`_is_own_loop`).
    pub fn is_own_loop(&self) -> bool {
        self.params.loop_start.is_some() || self.params.loop_end.is_some()
    }

    /// Drain the effects the rules produced.
    pub fn take_effects(&mut self) -> Vec<SyncEffect> {
        std::mem::take(&mut self.effects)
    }

    // The block seam -------------------------------------------------------

    /// `block.seek(time_ms)`: recorded, and landed where upstream's own test
    /// fixture lands it (its `seek` sets `time`).
    pub fn seek(&mut self, position_ms: i64) {
        self.effects.push(SyncEffect::Seek {
            cell: self.id.clone(),
            position_ms,
        });
        self.time_ms = position_ms;
    }

    /// `block.seek_percent(fraction)`: `int(fraction * length)` truncation
    /// (`video_block.py:2924`), not rounding.
    pub fn seek_percent(&mut self, fraction: f64) {
        self.effects.push(SyncEffect::SeekPercent {
            cell: self.id.clone(),
            fraction,
        });
        let landed = (fraction * self.length_ms as f64) as i64;
        self.time_ms = landed;
    }

    /// `block.set_own_pause(paused)`: the landed state, recorded.
    ///
    /// Upstream returns early when the state is already the one asked for
    /// (`video_block.py:3242-3254`: `if self.video_params.is_paused == paused:
    /// return`), so no redundant driver command is sent: a pause broadcast to a
    /// cell already paused changes nothing.
    pub fn set_own_pause(&mut self, paused: bool) {
        if self.params.is_paused == paused {
            return;
        }
        self.effects.push(SyncEffect::Paused {
            cell: self.id.clone(),
            paused,
        });
        self.params.is_paused = paused;
    }

    /// `block.set_pause(paused)`: a held cell only remembers it.
    pub fn set_pause(&mut self, paused: bool) {
        if self.is_video_initialized && self.is_held() {
            self.note_pause(paused);
            return;
        }
        self.set_own_pause(paused);
    }

    fn info(&mut self, text: String) {
        self.effects.push(SyncEffect::Info {
            cell: self.id.clone(),
            text,
        });
    }

    fn offset_note(&mut self, text: String) {
        self.effects.push(SyncEffect::OffsetNote {
            cell: self.id.clone(),
            text,
        });
    }

    // The offset -----------------------------------------------------------

    /// A new offset, this one moved by the difference while the others stay
    /// where they are (`video_block_sync.py:185-211`).
    pub fn set_offset(&mut self, offset_ms: i64) {
        let offset_ms = offset_ms.clamp(-MAX_OFFSET_MS, MAX_OFFSET_MS);

        let is_moved = self.is_by_time()
            && self.is_video_initialized
            && self.is_seekable
            && !self.is_held();
        let shared_ms = if is_moved {
            Some(self.shared_time(self.arriving_time()))
        } else {
            None
        };

        self.take_offset(offset_ms, false);

        if let Some(shared_ms) = shared_ms {
            self.go_to(shared_ms);
        }
    }

    /// A new offset, where it is now: lined up where it is
    /// (`video_block_sync.py:213-224`).
    pub fn take_offset(&mut self, offset_ms: i64, is_silent: bool) {
        self.params.sync_offset_ms = offset_ms;
        self.show_offset();

        if !is_silent {
            self.info(format!("Sync offset: {}", offset_txt(offset_ms)));
        }
    }

    /// `shift_offset(step_ms)`: a new offset a step on.
    pub fn shift_offset(&mut self, step_ms: i64) {
        self.set_offset(self.offset() + step_ms);
    }

    /// `shift_offset_frames(frames)`: a new offset a whole frames on, the
    /// frame's length from the player.
    pub fn shift_offset_frames(&mut self, frames: i64) {
        if !self.is_video_initialized {
            return;
        }
        let step_ms = round_half_even(frames as f64 * self.ms_per_frame);
        self.set_offset(self.offset() + step_ms);
    }

    /// `reset_offset()`: back to 0.
    pub fn reset_offset(&mut self) {
        self.set_offset(0);
    }

    /// `forget_offset()`: another file in its cell, its moments are its own
    /// (`video_block_sync.py:619-623`).
    pub fn forget_offset(&mut self) {
        self.drop();
        self.take_offset(0, true);
    }

    /// `show_offset()`: the offset beside the time, where seeks are synced by
    /// the time and it has one (`video_block_sync.py:261-268`).
    pub fn show_offset(&mut self) {
        let is_shown = self.offset() != 0 && self.is_by_time();
        let note = if is_shown {
            offset_txt(self.offset())
        } else {
            String::new()
        };
        self.offset_note(note);
    }

    /// The offset as the cell's bar writes it.
    pub fn get_offset(&self) -> String {
        offset_txt(self.offset())
    }

    // The shared time ------------------------------------------------------

    /// Where the shared time is, in this video: held at its start or its end
    /// where that is out of it (`video_block_sync.py:270-302`).
    pub fn go_to(&mut self, shared_ms: i64) {
        if !self.is_video_initialized || !self.is_seekable {
            return;
        }

        let target_ms = shared_ms + self.offset();
        let length = self.length_ms;
        let is_own_loop = self.is_own_loop();

        if !is_own_loop && length > 0 {
            if target_ms < 0 {
                self.hold_at(SyncHold::Waiting, 0);
                self.tell(-target_ms);
                return;
            }

            if target_ms > length - END_HOLD_MS {
                self.hold_at(SyncHold::Ended, (length - END_HOLD_MS).max(0));
                self.tell(0);
                return;
            }
        }

        self.let_go();
        self.seek(target_ms);

        if !is_own_loop {
            self.catch_up_from_here();
        }
    }

    /// Played to its end, looping, while another it follows by the time plays
    /// on: held on its last frame in place of starting over
    /// (`video_block_sync.py:304-330`).
    pub fn hold_at_end(&mut self, others: &[&SyncCell]) -> bool {
        if !self.is_by_time() || self.is_held() || self.is_live || self.is_own_loop() {
            return false;
        }

        let length = self.length_ms;
        if length <= 0 || !others.iter().any(|other| other.is_clock()) {
            return false;
        }

        self.hold_at(SyncHold::Ended, (length - END_HOLD_MS).max(0));
        self.tell(0);
        true
    }

    /// Whether it tells the shared time: playing in it, where it says
    /// (`video_block_sync.py:97-105`).
    pub fn is_clock(&self) -> bool {
        self.is_video_initialized
            && self.is_seekable
            && !self.is_held()
            && !self.params.is_paused
    }

    /// Another, playing, at a time of its own: held, this one goes back into
    /// the shared time once it is in its file (`video_block_sync.py:332-370`).
    pub fn follow_clock(&mut self, clock: &SyncCell, clock_ms: i64) {
        if !self.is_held() || !self.is_video_initialized {
            return;
        }

        let shared_ms = clock.shared_time(clock_ms);
        let target_ms = shared_ms + self.offset();

        if self.hold == Some(SyncHold::Ended) {
            if target_ms <= self.length_ms - END_HOLD_MS {
                self.go_to(shared_ms);
            } else {
                self.tell(0);
            }
            return;
        }

        if target_ms >= 0 {
            self.go_to(shared_ms);
            return;
        }

        let left_ms = -target_ms;
        self.tell(left_ms);

        if left_ms <= START_REACH_MS && !self.is_paused_after {
            self.clock = Some(clock.id.clone());
            let rate = if clock.params.rate == 0.0 {
                1.0
            } else {
                clock.params.rate
            };
            let delay = (left_ms as f64 / rate).ceil() as i64;
            self.start_timer_due_ms = Some(self.now_ms + delay);
        }
    }

    fn start_on_time(&mut self, clock: Option<&SyncCell>) {
        self.start_timer_due_ms = None;
        let Some(clock) = clock else {
            self.clock = None;
            return;
        };
        self.clock = None;

        if self.hold != Some(SyncHold::Waiting) {
            return;
        }

        if !clock.is_video_initialized || clock.params.is_paused {
            return;
        }

        self.go_to(-self.offset());
    }

    // Catching up ----------------------------------------------------------

    fn catch_up_from_here(&mut self) {
        self.catch_up_tries = CATCH_UP_TRIES;
        self.catch_up_ahead_ms = None;
        self.is_left_out_of_step = false;
        self.clock_said = None;
        self.try_again_soon();
    }

    fn try_again_soon(&mut self) {
        self.catch_up_until_ms = self.now_ms + CATCH_UP_WITHIN_MS;
        self.gaps.clear();
        self.own_ms = None;
    }

    /// Where it is now, kept: it leads the others, it is held
    /// (`video_block_sync.py:384-394`).
    pub fn stop_catching_up(&mut self) {
        self.catch_up_until_ms = 0;
        self.catch_up_ahead_ms = None;
        self.gaps.clear();
        self.is_left_out_of_step = false;
        self.catch_up_to_ms = None;
        self.catch_up_timer_due_ms = None;
    }

    fn give_up_catching_up(&mut self) {
        self.stop_catching_up();
        self.is_left_out_of_step = true;
    }

    /// Whether it was left out of step.
    pub fn is_left_out_of_step(&self) -> bool {
        self.is_left_out_of_step
    }

    /// Where the catch-up's seek is aimed, while one waits for its timer.
    pub fn catch_up_target_ms(&self) -> Option<i64> {
        self.catch_up_to_ms
    }

    /// How many hold seeks are left (`HOLD_SEEKS = 2`).
    pub fn hold_seeks_left(&self) -> u32 {
        self.hold_seeks
    }

    /// Another, playing, at a time of its own: the shared time, for this one
    /// to be measured against (`video_block_sync.py:396-404`).
    pub fn note_clock(&mut self, clock: &SyncCell, clock_ms: i64) {
        let rate = if clock.params.rate == 0.0 {
            1.0
        } else {
            clock.params.rate
        };
        self.clock_said = Some((clock.shared_time(clock_ms), self.now_ms, rate));
    }

    /// A time of its own reported: just put into the shared time, it is
    /// measured against the last one playing said (`video_block_sync.py:406-479`).
    pub fn note_own_time(&mut self, time_ms: i64) {
        if self.is_seek_on_its_way
            || self.params.is_paused
            || self.is_paused_soon()
            || self.catch_up_to_ms.is_some()
        {
            self.own_ms = None;
            self.gaps.clear();
            return;
        }

        let last_ms = self.own_ms;
        self.own_ms = Some(time_ms);

        if !self.is_catching_up()
            || last_ms.is_none()
            || time_ms <= last_ms.unwrap_or(time_ms)
            || self.clock_said.is_none()
            || self.is_live
            || self.is_own_loop()
        {
            return;
        }

        let (clock_shared_ms, said_at, rate) = self.clock_said.unwrap_or((0, 0, 1.0));
        let since_ms = (self.now_ms - said_at) as f64;
        if since_ms > CLOCK_REACH_MS as f64 || self.params.rate != rate {
            return;
        }

        let shared_now_ms = clock_shared_ms as f64 + since_ms * rate;
        self.gaps
            .push(self.shared_time(time_ms) as f64 - shared_now_ms);
        if self.gaps.len() < CATCH_UP_REPORTS {
            return;
        }

        let gap_ms = median(&self.gaps);
        self.gaps.clear();

        let gap_wall_ms = gap_ms / rate;

        if let Some(ahead) = self.catch_up_ahead_ms {
            let mut takes_ms = ahead as f64 - gap_wall_ms;
            if let Some(learned) = self.seek_takes_ms {
                takes_ms = (takes_ms + learned as f64) / 2.0;
            }
            self.seek_takes_ms = Some(
                round_half_even(takes_ms.clamp(0.0, CATCH_UP_AHEAD_MAX_MS as f64)),
            );
            self.catch_up_ahead_ms = None;
        }

        if gap_ms.abs() < CATCH_UP_MS as f64 {
            return;
        }

        if self.catch_up_tries == 0 {
            self.give_up_catching_up();
            return;
        }

        self.catch_up_tries -= 1;

        let ahead_ms = match self.seek_takes_ms {
            Some(ahead) => ahead,
            None => {
                let guess_ms = (-gap_wall_ms).min(CATCH_UP_GUESS_MAX_MS as f64);
                round_half_even(guess_ms.max(CATCH_UP_MS as f64))
            }
        };

        let target_ms = round_half_even(shared_now_ms + self.offset() as f64 + ahead_ms as f64 * rate);
        self.catch_up_ahead_ms = Some(ahead_ms);
        self.catch_up_to_ms = Some(target_ms);
        self.catch_up_timer_due_ms = Some(self.now_ms);
    }

    /// The catch-up's seek, made once the report that called for it is done
    /// with (`video_block_sync.py:481-513`).
    pub fn seek_to_catch_up(&mut self) {
        let target_ms = self.catch_up_to_ms.take();
        self.catch_up_timer_due_ms = None;

        let Some(target_ms) = target_ms else {
            self.catch_up_ahead_ms = None;
            return;
        };

        if !self.is_catching_up()
            || !self.is_video_initialized
            || self.is_seek_on_its_way
            || self.is_paused_soon()
        {
            self.catch_up_ahead_ms = None;
            return;
        }

        let length = self.length_ms;
        if target_ms < 0 || (length > 0 && target_ms > length - END_HOLD_MS) {
            self.go_to(target_ms - self.offset());
            return;
        }

        self.try_again_soon();
        self.seek(target_ms);
    }

    // Telling it -----------------------------------------------------------

    fn tell(&mut self, left_ms: i64) {
        let text = if self.hold == Some(SyncHold::Waiting) {
            let seconds = ((left_ms as f64) / 1000.0).ceil() as i64;
            format!("Starts in {}", get_time_txt(seconds))
        } else {
            "Ended".to_owned()
        };
        self.info(text);
    }

    fn hold_at(&mut self, hold: SyncHold, time_ms: i64) {
        if !self.is_held() {
            self.is_paused_after = self.is_paused_soon();
            self.set_own_pause(true);
        }

        self.stop_catching_up();
        self.hold = Some(hold);
        self.start_timer_due_ms = None;

        self.seek(time_ms);
        self.watch_hold(time_ms);
    }

    fn watch_hold(&mut self, time_ms: i64) {
        self.hold_ms = time_ms;
        self.hold_checks = HOLD_CHECKS;
        self.hold_seeks = HOLD_SEEKS;
        self.hold_timer_due_ms = Some(self.now_ms + HOLD_CHECK_MS);
    }

    /// Seen to stay paused where it was held, this often
    /// (`video_block_sync.py:547-575`).
    pub fn check_hold(&mut self) {
        self.hold_timer_due_ms = None;

        if !self.is_held() || self.hold_checks == 0 {
            return;
        }

        self.hold_checks -= 1;

        if !self.is_video_initialized {
            self.hold_timer_due_ms = Some(self.now_ms + HOLD_CHECK_MS);
            return;
        }

        if !self.is_paused_soon() {
            self.set_own_pause(true);
        }

        if (self.time_ms - self.hold_ms).abs() > HOLD_OFF_MS && self.hold_seeks > 0 {
            self.hold_seeks -= 1;
            self.seek(self.hold_ms);
        }

        self.hold_timer_due_ms = Some(self.now_ms + HOLD_CHECK_MS);
    }

    /// Back in the shared time: playing again if it was, or if the others it
    /// follows were made to play meanwhile (`video_block_sync.py:577-585`).
    pub fn let_go(&mut self) {
        if !self.is_held() {
            return;
        }

        self.drop();

        if !self.is_paused_after {
            self.set_own_pause(false);
        }
    }

    /// Not held any more, left as it is (`video_block_sync.py:587-594`).
    pub fn drop(&mut self) {
        self.hold = None;
        self.start_timer_due_ms = None;
        self.hold_timer_due_ms = None;
        self.clock = None;
        self.stop_catching_up();
    }

    /// Played or paused along with others while held: done once let go
    /// (`video_block_sync.py:596-602`).
    pub fn note_pause(&mut self, is_paused: bool) {
        self.is_paused_after = is_paused;

        if is_paused {
            self.start_timer_due_ms = None;
        }
    }

    /// Loaded again where it was held: still held, for the others' time to let
    /// it go (`video_block_sync.py:604-617`).
    pub fn reloaded(&mut self) {
        if !self.is_held() {
            return;
        }

        self.start_timer_due_ms = None;
        self.clock = None;
        self.set_own_pause(true);
        let hold_ms = self.hold_ms;
        self.watch_hold(hold_ms);
    }

    /// Run the start timer (deterministic: the caller says the clock is a
    /// clock).
    pub fn fire_start_timer(&mut self, clock: Option<&SyncCell>) {
        self.start_on_time(clock);
    }
}

/// The median the catch-up uses (`statistics.median` on a copied list; the
/// upstream code clears `self._gaps` right after).
fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    let len = sorted.len();
    if len == 0 {
        return 0.0;
    }
    if len % 2 == 1 {
        sorted[len / 2]
    } else {
        (sorted[len / 2 - 1] + sorted[len / 2]) / 2.0
    }
}
