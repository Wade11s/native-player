//! `SyncCoordinator`, the one mediator of multi-video synchronization (P2.4,
//! issue #19; SPEC §6.3, §7.11).
//!
//! Sessions never call one another. Every viewer action enters
//! [`SyncCoordinator::execute`], which decides the cells it affects, stamps the
//! commands it plans with a [`BroadcastToken`], and answers a [`SyncOutcome`]
//! the shell applies through a [`SessionSink`] (and a [`ViewSyncSink`] for the
//! picture). A sink that reports a state back while applying a broadcast hands
//! the token in with [`SyncCoordinator::on_session_state`]; that path never
//! broadcasts again. That is the anti-feedback guarantee, proved with 8 cells
//! in `tests/sync_coordinator.rs`: one viewer action produces exactly one
//! command per target cell and terminates.
//!
//! Upstream's rules are not re-invented here: the offset/hold machine is
//! [`super::control`] (verbatim `widgets/video_block_sync.py`) and the seek
//! rules are [`super::manager`] (verbatim `VideoBlocksManager` methods). This
//! module adds what the issue asks for on top: the origin token, pause/rate/view
//! broadcast, the scrub rule, the silent playlist load, the load-time offset
//! reset, the sink seam, and the three entry points that **drive** the
//! continuous-clock half of upstream's sync:
//!
//! | entry point | upstream | caller |
//! |---|---|---|
//! | [`SyncCoordinator::follow_clock`] | `VideoBlocksManager.follow_clock` (`video_blocks.py:781-810`) | every position report the shell makes (`controller.report`) |
//! | [`SyncCoordinator::tick`] | `_start_timer`, `_hold_timer`, the catch-up's 0 ms shot (`video_block_sync.py:104-145`) | a UI timer, with `now_ms` the shell's monotonic clock |
//! | [`SyncCoordinator::note_end_reached`] | `hold_at_end` (`video_block_sync.py:288-330`), called from `_loop_wrapped`/`loop_end_action` (`video_block.py:1956,2013`) | the loop-wrap and end-of-file events of the session |
//!
//! All three take `now_ms` **from the caller** and never read the wall clock,
//! so every timer path is deterministic in `cargo test`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::sync::control::{SyncCell, END_HOLD_MS};
use crate::sync::manager::SyncModel;
use crate::sync::model::{
    BroadcastToken, CellDescriptor, CellObservation, CommandOrigin, SeekSlot, SyncAction,
    SyncCommand, SyncConfig, SyncEffect, SyncError, SyncHold, SyncOutcome, ViewPatch,
    MAX_OFFSET_MS,
};

/// What a session must be able to do for the coordinator: apply one command.
///
/// The production adapter calls `PlayerSession` (`play`, `pause`, `set_rate`,
/// `seek_absolute_ms`) and passes the origin back on any report it hands to
/// [`SyncCoordinator::on_session_state`]. Tests use a recording fake and need
/// no mpv.
pub trait SessionSink {
    /// `PlayerSession::play`.
    fn play(&mut self, cell: &str, origin: CommandOrigin);
    /// `PlayerSession::pause`.
    fn pause(&mut self, cell: &str, origin: CommandOrigin);
    /// `PlayerSession::set_rate`.
    fn set_rate(&mut self, cell: &str, rate: f64, origin: CommandOrigin);
    /// A seek to a time (`seek_absolute_ms`).
    fn seek_absolute_ms(&mut self, cell: &str, position_ms: i64, origin: CommandOrigin);
    /// A seek to a share of the file (upstream `seek_percent`: the target's
    /// own duration maps it; `int(fraction * length)` truncation).
    fn seek_percent(&mut self, cell: &str, fraction: f64, origin: CommandOrigin);
}

/// What a picture sink must do: show the synced part of a picture.
///
/// The shell wires this to the renderer's placement (the `#18` view seam once
/// it lands); this module never imports a view module, so it compiles on this
/// stacked base and keeps the seam clean.
pub trait ViewSyncSink {
    /// Show `patch` on `cell`.
    fn apply_view(&mut self, cell: &str, patch: &ViewPatch, origin: CommandOrigin);
}

/// Apply an outcome's commands through the sinks.
pub fn dispatch(
    outcome: &SyncOutcome,
    sessions: &mut dyn SessionSink,
    views: &mut dyn ViewSyncSink,
) {
    let broadcast = outcome
        .token
        .map_or(CommandOrigin::Direct, CommandOrigin::SyncBroadcast);
    for command in &outcome.commands {
        // The cell the viewer acted on carries its own command: a direct one,
        // never a broadcast's, or its report back would read as an echo.
        let origin = if outcome.source.as_deref() == Some(command.cell()) {
            CommandOrigin::Direct
        } else {
            broadcast
        };
        match command {
            SyncCommand::Play { cell } => sessions.play(cell, origin),
            SyncCommand::Pause { cell } => sessions.pause(cell, origin),
            SyncCommand::SetRate { cell, rate } => sessions.set_rate(cell, *rate, origin),
            SyncCommand::Seek {
                cell,
                position_ms,
            } => sessions.seek_absolute_ms(cell, *position_ms, origin),
            SyncCommand::SeekPercent { cell, fraction } => {
                sessions.seek_percent(cell, *fraction, origin);
            }
            SyncCommand::View { cell, patch } => views.apply_view(cell, patch, origin),
        }
    }
}

/// The synchronization state as TS draws it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStateView {
    /// The settings in force.
    pub config: SyncConfig,
    /// The last broadcast token (`0` when none yet).
    pub last_token: u64,
    /// Every cell.
    pub cells: Vec<SyncCellView>,
    /// Whether any cell has an offset (`has_offsets`).
    pub has_offsets: bool,
    /// Whether a play would line the others up first.
    pub is_lined_up_on_play: bool,
}

/// One cell in the state snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncCellView {
    /// The cell id.
    pub cell: String,
    /// The session id, when it differs.
    pub session_id: String,
    /// Its offset.
    pub sync_offset_ms: i64,
    /// Its offset as the bar writes it (`+0:03`).
    pub offset_txt: String,
    /// Its hold, if any (`WAITING`/`ENDED`).
    pub hold: Option<String>,
    /// Whether it is held.
    pub is_held: bool,
    /// Whether it plays once let go.
    pub is_paused_after: bool,
    /// Whether it is paused (or about to be).
    pub is_paused: bool,
    /// Whether its player is up.
    pub is_initialized: bool,
    /// Its duration.
    pub duration_ms: i64,
    /// Where it is, or where a seek on its way goes.
    pub position_ms: i64,
    /// Its speed.
    pub rate: f64,
}

/// The one mediator of multi-video synchronization.
#[derive(Debug, Clone)]
pub struct SyncCoordinator {
    model: SyncModel,
    next_token: u64,
    last_token: Option<BroadcastToken>,
    /// Whether single mode keeps the hidden cells paused (they stay paused,
    /// `video_blocks.py:751-777`).
    single_mode_kept_paused: bool,
}

impl Default for SyncCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

impl SyncCoordinator {
    /// An empty coordinator with every sync off.
    pub fn new() -> Self {
        Self {
            model: SyncModel::new(Vec::new(), SyncConfig::default()),
            next_token: 0,
            last_token: None,
            single_mode_kept_paused: false,
        }
    }

    /// A coordinator over `cells` with `config` in force.
    pub fn with_cells(cells: Vec<SyncCell>, config: SyncConfig) -> Self {
        Self {
            model: SyncModel::new(cells, config),
            next_token: 0,
            last_token: None,
            single_mode_kept_paused: false,
        }
    }

    /// The model, for the bridge's pure helpers and the tests.
    pub fn model(&self) -> &SyncModel {
        &self.model
    }

    /// The model, mutably.
    pub fn model_mut(&mut self) -> &mut SyncModel {
        &mut self.model
    }

    /// The configuration in force.
    pub fn config(&self) -> SyncConfig {
        self.model.config()
    }

    /// Whether single mode keeps hidden cells paused.
    pub fn set_single_mode_kept_paused(&mut self, kept_paused: bool) {
        self.single_mode_kept_paused = kept_paused;
    }

    /// Register a cell (idempotent: registering an existing id updates it).
    pub fn register_cell(&mut self, descriptor: CellDescriptor) -> Result<(), SyncError> {
        if self.model.index_of(&descriptor.cell).is_some() {
            self.observe(observation_from(&descriptor))?;
            return Ok(());
        }
        let mut cell = SyncCell::new(
            descriptor.cell.clone(),
            descriptor.sync_offset_ms.clamp(-MAX_OFFSET_MS, MAX_OFFSET_MS),
            descriptor.duration_ms,
        );
        cell.time_ms = descriptor.position_ms;
        cell.params.is_paused = descriptor.is_paused;
        cell.params.rate = descriptor.rate;
        cell.ms_per_frame = descriptor.ms_per_frame;
        cell.is_video_initialized = descriptor.is_initialized;
        cell.is_seekable = descriptor.is_seekable;
        cell.is_live = descriptor.is_live;
        cell.is_hidden = descriptor.is_hidden;
        cell.session_id = descriptor.session_id.clone();
        cell.is_still = descriptor.is_still;
        cell.is_pausable = descriptor.is_pausable;
        cell.has_video = descriptor.has_video;
        cell.uri = descriptor.uri;
        cell.params.loop_start = descriptor.loop_start_ms;
        cell.params.loop_end = descriptor.loop_end_ms;
        cell.seek_sync_mode = self.model.seek_sync_mode;
        self.model.cells.push(cell);
        Ok(())
    }

    /// Remove a cell (its session closed).
    pub fn unregister_cell(&mut self, cell: &str) -> bool {
        let Some(index) = self.model.index_of(cell) else {
            return false;
        };
        self.model.cells.remove(index);
        if self.model.active >= self.model.cells.len() {
            self.model.active = 0;
        }
        true
    }

    /// Update a cell from an engine report. **Never broadcasts**: a report is
    /// an observation, as upstream's `follow_clock`/`note_own_time` paths are.
    pub fn observe(&mut self, observation: CellObservation) -> Result<(), SyncError> {
        let Some(cell) = self.model.cell_mut(&observation.cell) else {
            return Err(SyncError::UnknownCell(observation.cell));
        };
        // The position, and the seek on its way: a target is kept until the time
        // is seen to have landed (`_follow_seek`, `video_block.py:1842-1908`),
        // never dropped on the first intermediate report.
        cell.note_reported_time(observation.position_ms);
        if let Some(duration_ms) = observation.duration_ms {
            cell.length_ms = duration_ms;
        }
        if let Some(is_paused) = observation.is_paused {
            cell.params.is_paused = is_paused;
            cell.pause_on_its_way = None;
        }
        if let Some(rate) = observation.rate {
            cell.params.rate = rate;
        }
        if let Some(is_initialized) = observation.is_initialized {
            cell.is_video_initialized = is_initialized;
        }
        if let Some(is_seekable) = observation.is_seekable {
            cell.is_seekable = is_seekable;
        }
        if let Some(is_live) = observation.is_live {
            cell.is_live = is_live;
        }
        if let Some(ms_per_frame) = observation.ms_per_frame {
            cell.ms_per_frame = ms_per_frame;
        }
        Ok(())
    }

    /// Mark which cell the viewer last touched (`ctx.active_block`).
    pub fn set_active(&mut self, cell: &str) -> Result<(), SyncError> {
        let Some(index) = self.model.index_of(cell) else {
            return Err(SyncError::UnknownCell(cell.to_owned()));
        };
        self.model.active = index;
        Ok(())
    }

    /// The state as TS draws it.
    pub fn state(&self) -> SyncStateView {
        SyncStateView {
            config: self.model.config(),
            last_token: self.last_token.map_or(0, |token| token.0),
            cells: self
                .model
                .cells
                .iter()
                .map(|cell| SyncCellView {
                    cell: cell.id.clone(),
                    // The session the shell applies the commands by, when it is
                    // not the cell's own id (`CellDescriptor.session_id`).
                    session_id: cell
                        .session_id
                        .clone()
                        .unwrap_or_else(|| cell.id.clone()),
                    sync_offset_ms: cell.offset(),
                    offset_txt: cell.get_offset(),
                    hold: cell.hold.map(SyncHold::name).map(str::to_owned),
                    is_held: cell.is_held(),
                    is_paused_after: cell.is_paused_after(),
                    is_paused: cell.is_paused_soon(),
                    is_initialized: cell.is_video_initialized,
                    duration_ms: cell.length_ms,
                    position_ms: cell.arriving_time(),
                    rate: cell.params.rate,
                })
                .collect(),
            has_offsets: self.model.has_offsets(),
            is_lined_up_on_play: self.model.is_lined_up_on_play(),
        }
    }

    /// The per-cell offsets, for a `.gpls` save.
    pub fn offsets(&self) -> BTreeMap<String, i64> {
        self.model.offsets().into_iter().collect()
    }

    /// A report from a sink that just applied a command: recorded, never
    /// broadcast. With a broadcast token, it also proves the echo terminated.
    pub fn on_session_state(
        &mut self,
        cell: &str,
        paused: bool,
        origin: CommandOrigin,
    ) -> Result<SyncOutcome, SyncError> {
        let Some(target) = self.model.cell_mut(cell) else {
            return Err(SyncError::UnknownCell(cell.to_owned()));
        };
        target.params.is_paused = paused;
        target.pause_on_its_way = None;

        // The guard: a state applied by a broadcast can never start another.
        Ok(match origin.token() {
            Some(token) if token != self.last_token.unwrap_or(BroadcastToken(0)) => {
                SyncOutcome::suppressed()
            }
            Some(_) | None => SyncOutcome::none(),
        })
    }

    /// Execute one viewer action.
    ///
    /// A [`CommandOrigin::SyncBroadcast`] that reaches this method is a
    /// re-entrant broadcast: it is refused (`suppressed: true`) before it can
    /// plan anything, so a cycle can never form.
    pub fn execute(
        &mut self,
        action: &SyncAction,
        origin: CommandOrigin,
    ) -> Result<SyncOutcome, SyncError> {
        if origin.is_broadcast() {
            return Ok(SyncOutcome::suppressed());
        }

        let mut outcome = match action {
            SyncAction::UserPause { cell, paused } => self.user_pause(cell, *paused),
            SyncAction::UserSeek { cell, position_ms }
            | SyncAction::UserScrub { cell, position_ms } => {
                self.user_seek_absolute(cell, *position_ms)
            }
            SyncAction::UserSeekOthersPercent { cell, fraction } => {
                self.user_seek_others_percent(cell, *fraction)
            }
            SyncAction::UserSeekOthersTimecode { cell, position_ms } => {
                self.user_seek_others_timecode(cell, *position_ms)
            }
            SyncAction::UserSeekPercent { cell, fraction } => {
                self.user_seek_percent(cell, *fraction)
            }
            SyncAction::UserSeekStep {
                cell,
                slot,
                direction,
            } => self.user_seek_step(cell, *slot, *direction),
            SyncAction::UserRate { cell, rate } => self.user_rate(cell, *rate),
            SyncAction::UserView { cell, patch } => self.user_view(cell, patch, false),
            SyncAction::UserViewOnce { cell, patch } => self.user_view(cell, patch, true),
            SyncAction::SetSeekSyncMode { mode } => {
                self.model.set_seek_sync_mode(*mode);
                Ok(self.finish(None))
            }
            SyncAction::SetPauseSync { enabled } => {
                self.model.pause_sync = *enabled;
                self.model
                    .persist("playlist/pause_sync", serde_json::json!(enabled));
                Ok(self.finish(None))
            }
            SyncAction::SetRateSync { enabled } => {
                self.model.rate_sync = *enabled;
                self.model
                    .persist("playlist/rate_sync", serde_json::json!(enabled));
                Ok(self.finish(None))
            }
            SyncAction::SetViewSync { enabled } => {
                self.model.view_sync = *enabled;
                self.model
                    .persist("playlist/view_sync", serde_json::json!(enabled));
                Ok(self.finish(None))
            }
            SyncAction::SetSeekSteps { steps } => {
                self.model.seek_steps = *steps;
                self.model.persist(
                    "playlist/seek_step_short",
                    serde_json::json!(steps.short_s),
                );
                self.model.persist(
                    "playlist/seek_step_medium",
                    serde_json::json!(steps.medium_s),
                );
                self.model
                    .persist("playlist/seek_step_long", serde_json::json!(steps.long_s));
                Ok(self.finish(None))
            }
            SyncAction::SetOffset { cell, offset_ms } => {
                self.cell_mut(cell)?.set_offset(*offset_ms);
                Ok(self.finish(None))
            }
            SyncAction::ShiftOffset { cell, step_ms } => {
                self.cell_mut(cell)?.shift_offset(*step_ms);
                Ok(self.finish(None))
            }
            SyncAction::ShiftOffsetFrames { cell, frames } => {
                self.cell_mut(cell)?.shift_offset_frames(*frames);
                Ok(self.finish(None))
            }
            SyncAction::ResetOffset { cell } => {
                self.cell_mut(cell)?.reset_offset();
                Ok(self.finish(None))
            }
            SyncAction::ResetAllOffsets => {
                for cell in &mut self.model.cells {
                    if cell.offset() != 0 {
                        cell.take_offset(0, false);
                    }
                }
                Ok(self.finish(None))
            }
            SyncAction::LineUpHere => {
                self.model.line_up_offsets();
                Ok(self.finish(None))
            }
            SyncAction::FrameStep { cell } => self.frame_step(cell),
            SyncAction::FileChanged {
                cell,
                uri,
                same_file,
                duration_ms,
                rate,
                sync_offset_ms,
            } => self.file_changed(
                cell,
                uri,
                *same_file,
                *duration_ms,
                *rate,
                *sync_offset_ms,
            ),
            SyncAction::ApplyLoadedPlaylist { config, offsets_ms } => {
                self.apply_loaded_playlist(*config, offsets_ms)
            }
        }?;

        // The viewer's own cell, whose command is theirs and not the broadcast's
        // (the leader is never a target of its own action, upstream #164).
        outcome.source = action.cell().map(str::to_owned);
        Ok(outcome)
    }

    /// The viewer played or paused a cell: `sync_pause`
    /// (`video_blocks.py:749-776`), with the leader's own state first.
    fn user_pause(&mut self, cell: &str, paused: bool) -> Result<SyncOutcome, SyncError> {
        let index = self.index_of(cell)?;

        // `play_pause` (`video_block.py:3271-3288`): a click on a picture that
        // stays is nothing at all — no local pause, no broadcast.
        {
            let target = &self.model.cells[index];
            if target.is_still && !target.is_pausable && !target.params.is_paused {
                return Ok(self.finish(None));
            }
        }

        {
            let target = &mut self.model.cells[index];
            // The viewer's own, out of the time it follows (`play_pause`).
            target.drop();
            target.pause_on_its_way = None;
            target.set_own_pause(paused);
        }

        // Played where seeks are synced by the time with offsets, the others
        // go to its moment first (`video_blocks.py:755-758`).
        if !paused && self.model.is_lined_up_on_play() {
            let arriving = self.model.cells[index].arriving_time();
            self.model.seek_others_timecode(index, arriving);
        }

        if !self.model.pause_sync {
            return Ok(self.finish(None));
        }

        let token = self.new_token();
        for (other_index, other) in self.model.cells.iter_mut().enumerate() {
            if other_index == index {
                continue;
            }
            if self.single_mode_kept_paused && other.is_hidden {
                continue;
            }
            // `vb.set_pause`: a held cell only remembers it for once let go.
            other.set_pause(paused);
        }

        Ok(self.finish(Some(token)))
    }

    /// A viewer seek: the leader moves, then both sync signals fire, each gated
    /// by its mode (`manual_seek`, `video_block.py:1092-1110`).
    fn user_seek_absolute(
        &mut self,
        cell: &str,
        position_ms: i64,
    ) -> Result<SyncOutcome, SyncError> {
        let index = self.index_of(cell)?;

        {
            let target = &mut self.model.cells[index];
            target.let_go();
            target.seek(position_ms);
        }

        self.broadcast_seek(index);
        Ok(self.finish(None))
    }

    /// "Seek Others (Percent)" (`sync_others_percent` → `all_seek_percent`,
    /// `video_block.py:1110-1113`, `video_blocks.py:1105,1119`): every cell, the
    /// leader included, to the same share of its own duration.
    ///
    /// Upstream's action reads the share off the active cell (`self.position`,
    /// a fraction of its duration) and emits it to `all_seek_percent`, which
    /// every block's `seek_percent` is connected to — the leader's too. With no
    /// duration to take a share of, there is nothing to send.
    fn user_seek_others_percent(
        &mut self,
        cell: &str,
        fraction: Option<f64>,
    ) -> Result<SyncOutcome, SyncError> {
        let index = self.index_of(cell)?;

        // `sync_others_percent` is `@only_initialized @only_seekable`.
        {
            let target = &self.model.cells[index];
            if !target.is_video_initialized || !target.is_seekable {
                return Ok(self.finish(None));
            }
        }

        let fraction = match fraction {
            Some(fraction) => fraction.clamp(0.0, 1.0),
            None => {
                let target = &self.model.cells[index];
                if target.length_ms <= 0 {
                    return Ok(self.finish(None));
                }
                (target.arriving_time() as f64 / target.length_ms as f64).clamp(0.0, 1.0)
            }
        };

        self.model.seek_all_percent(fraction);
        Ok(self.finish(None))
    }

    /// "Seek Others (Timecode)" (`sync_others_time` → `seek_others_timecode`,
    /// `video_block.py:1115-1118`, `video_blocks.py:1105-1106`): the others to
    /// the leader's moment, raw where seeks are not by the time and each by its
    /// offset where they are. The leader is never moved by it.
    fn user_seek_others_timecode(
        &mut self,
        cell: &str,
        position_ms: Option<i64>,
    ) -> Result<SyncOutcome, SyncError> {
        let index = self.index_of(cell)?;

        let time_ms = match position_ms {
            Some(position_ms) => position_ms,
            None => {
                let target = &self.model.cells[index];
                // `sync_others_time` is `@only_initialized @only_seekable` and
                // reads `int(length * position)` off the active cell.
                if !target.is_video_initialized || !target.is_seekable {
                    return Ok(self.finish(None));
                }
                target.arriving_time()
            }
        };

        self.model.seek_others_timecode(index, time_ms);
        Ok(self.finish(None))
    }

    /// A time one playing is at: upstream's `VideoBlocksManager.follow_clock`
    /// (`video_blocks.py:781-810`), the pass every clock report drives.
    ///
    /// The shell calls this from `controller.report` for the cell that reported:
    /// held cells go back into the shared time when it re-enters their file,
    /// a cell timed to start has its countdown refreshed and its start timer
    /// set, and cells that were just put into the shared time are measured
    /// against the clock (`note_clock`), to be caught up if they started late.
    ///
    /// Answers the effects the pass made; the model's own first
    /// (`note_own_time` runs even when nothing else does).
    pub fn follow_clock(
        &mut self,
        cell: &str,
        time_ms: i64,
        now_ms: i64,
    ) -> Result<SyncOutcome, SyncError> {
        let index = self.index_of(cell)?;
        self.model.set_now_ms(now_ms);
        self.model.follow_clock(index, time_ms);
        Ok(self.finish(None))
    }

    /// Every start, hold check and catch-up seek that is due at `now_ms` fires:
    /// upstream's three timers (`_start_timer`, `_hold_timer`, and the catch-up's
    /// 0 ms single shot) in one turn of the event loop.
    ///
    /// `now_ms` comes from the shell's monotonic clock, so a unit test drives
    /// the whole hold/start/catch-up machinery with plain numbers.
    pub fn tick(&mut self, now_ms: i64) -> SyncOutcome {
        self.model.tick(now_ms);
        self.finish(None)
    }

    /// Played to its end while another it follows by the time plays on:
    /// `hold_at_end` (`video_block_sync.py:288-330`), upstream's callers being
    /// the loop wrap (`video_block.py:1956`) and the `LOOP_FILE` end action
    /// (`:2013`).
    ///
    /// Answers the hold's seek and note when it took one; nothing when it was
    /// held already, is a live stream, loops a part of its own, or no other cell
    /// is a clock to follow.
    pub fn note_end_reached(
        &mut self,
        cell: &str,
        now_ms: i64,
    ) -> Result<SyncOutcome, SyncError> {
        let index = self.index_of(cell)?;
        self.model.set_now_ms(now_ms);
        self.model.hold_at_end(index);
        Ok(self.finish(None))
    }

    /// A fraction seek from the leader.
    fn user_seek_percent(
        &mut self,
        cell: &str,
        fraction: f64,
    ) -> Result<SyncOutcome, SyncError> {
        let index = self.index_of(cell)?;
        let fraction = fraction.clamp(0.0, 1.0);

        {
            let target = &mut self.model.cells[index];
            target.let_go();
            target.seek_percent(fraction);
        }

        let timecode = self.model.cells[index].arriving_time();
        self.model.seek_sync_percent(index, fraction);
        self.model.seek_sync_timecode(index, timecode);
        Ok(self.finish(None))
    }

    /// A relative seek step (`seek_step`, `video_block.py:2908-2912`, with the
    /// steps' seconds turned into milliseconds). The loop-aware wrapping is
    /// `#16`'s `seek_shift_ms`; the shell lands the step and hands the landed
    /// position to [`SyncAction::UserSeek`] when a loop would wrap it.
    fn user_seek_step(
        &mut self,
        cell: &str,
        slot: SeekSlot,
        direction: i32,
    ) -> Result<SyncOutcome, SyncError> {
        let index = self.index_of(cell)?;
        let step_ms = self.model.seek_steps.step_ms(slot) * i64::from(direction.signum());
        let target = &mut self.model.cells[index];
        let length = target.length_ms;
        let position_ms = if length > 0 {
            (target.time_ms + step_ms).clamp(0, length)
        } else {
            (target.time_ms + step_ms).max(0)
        };

        let target = &mut self.model.cells[index];
        target.let_go();
        target.seek(position_ms);

        self.broadcast_seek(index);
        Ok(self.finish(None))
    }

    /// The two signals a manual seek emits (`sync_percent`, `sync_time`).
    fn broadcast_seek(&mut self, index: usize) {
        let (fraction, timecode) = {
            let target = &self.model.cells[index];
            let fraction = if target.length_ms > 0 {
                target.arriving_time() as f64 / target.length_ms as f64
            } else {
                0.0
            };
            (fraction, target.arriving_time())
        };

        self.model.seek_sync_percent(index, fraction.clamp(0.0, 1.0));
        self.model.seek_sync_timecode(index, timecode);
    }

    /// The viewer changed a speed: `sync_rate` (`video_blocks.py:837-846`).
    fn user_rate(&mut self, cell: &str, rate: f64) -> Result<SyncOutcome, SyncError> {
        let index = self.index_of(cell)?;
        self.set_rate_at(index, rate);

        if !self.model.rate_sync {
            return Ok(self.finish(None));
        }

        let token = self.new_token();
        for other_index in 0..self.model.cells.len() {
            if other_index == index {
                continue;
            }
            self.set_rate_at(other_index, rate);
        }

        Ok(self.finish(Some(token)))
    }

    /// `follow_rate` (`video_block.py:3163-3172`): quiet, kept for one still
    /// loading, and never for a live stream.
    ///
    /// Upstream applies the rate to **any** non-live block — "one that is not
    /// playing yet plays at it once it is" — so the command is planned for a
    /// cell whose player is still loading too. The model keeps the value as
    /// well, so a later `file_changed` re-applies it.
    fn set_rate_at(&mut self, index: usize, rate: f64) {
        let target = &mut self.model.cells[index];
        if target.is_live {
            return;
        }
        target.params.rate = rate;
        target.effects.push(SyncEffect::Rate {
            cell: target.id.clone(),
            rate,
        });
    }

    /// The viewer zoomed or moved a picture: `sync_view` /
    /// `sync_view_single` (`video_blocks.py:708-733`).
    fn user_view(
        &mut self,
        cell: &str,
        patch: &ViewPatch,
        is_once: bool,
    ) -> Result<SyncOutcome, SyncError> {
        let index = self.index_of(cell)?;

        if self.model.view_sync {
            let token = self.new_token();
            for (other_index, other) in self.model.cells.iter_mut().enumerate() {
                if other_index == index {
                    continue;
                }
                other.effects.push(SyncEffect::View {
                    cell: other.id.clone(),
                    patch: patch.clone(),
                });
            }
            return Ok(self.finish(Some(token)));
        }

        if is_once {
            for (other_index, other) in self.model.cells.iter_mut().enumerate() {
                if other_index == index {
                    continue;
                }
                other.effects.push(SyncEffect::View {
                    cell: other.id.clone(),
                    patch: patch.clone(),
                });
            }
        }

        Ok(self.finish(None))
    }

    /// A frame step landed: pause the others if the step asks for it, then take
    /// them where it landed (`video_block.py:1083-1106`,
    /// `video_blocks.py:812-834`).
    fn frame_step(&mut self, cell: &str) -> Result<SyncOutcome, SyncError> {
        let index = self.index_of(cell)?;
        let mut token = None;

        // `manual_seek` (`video_block.py:1092-1096`): the step emits its pause
        // **only `if self.video_tracks`** — an audio-only cell steps through
        // nothing and pauses nobody.
        if self.model.cells[index].has_video && self.model.sync_frame_step_pause() {
            token = Some(self.new_token());
            for (other_index, other) in self.model.cells.iter_mut().enumerate() {
                if other_index == index {
                    continue;
                }
                other.set_pause(true);
            }
        }

        let position = {
            let target = &self.model.cells[index];
            if target.length_ms > 0 {
                target.time_ms as f64 / target.length_ms as f64
            } else {
                0.0
            }
        };
        self.model.sync_frame_step(index, position);

        Ok(self.finish(token))
    }

    /// A file loaded into a cell: another file starts at no offset
    /// (`video_block_navigation.py:751`), a reload keeps its hold and offset
    /// (`video_block.py:2612`, `sync.reloaded`).
    fn file_changed(
        &mut self,
        cell: &str,
        uri: &str,
        same_file: bool,
        duration_ms: Option<i64>,
        rate: Option<f64>,
        sync_offset_ms: Option<i64>,
    ) -> Result<SyncOutcome, SyncError> {
        let index = self.index_of(cell)?;
        let group_rate = self.model.cells[index].params.rate;

        {
            let target = &mut self.model.cells[index];
            target.uri = uri.to_owned();
            if let Some(duration_ms) = duration_ms {
                target.length_ms = duration_ms;
            }
            if same_file {
                target.reloaded();
                if let Some(offset_ms) = sync_offset_ms {
                    target.params.sync_offset_ms = offset_ms.clamp(-MAX_OFFSET_MS, MAX_OFFSET_MS);
                }
            } else {
                target.forget_offset();
                target.time_ms = 0;
                target.going_to = None;
                if let Some(rate) = rate {
                    target.params.rate = rate;
                }
            }
        }

        // Speeds synced: a file loaded into a cell joins the group's speed,
        // quietly (`follow_rate`, `video_block.py:3163-3172`; the file's own
        // saved speed is what a cell keeps when speeds are not synced).
        if !same_file && self.model.rate_sync {
            let index = self.index_of(cell)?;
            self.set_rate_at(index, group_rate);
        }

        Ok(self.finish(None))
    }

    /// A `.gpls` opened: settings and offsets apply silently — **no** seeks,
    /// pauses or rate changes, so opening a synced playlist cannot cascade
    /// (issue #19's explicit requirement).
    fn apply_loaded_playlist(
        &mut self,
        config: SyncConfig,
        offsets_ms: &[(String, i64)],
    ) -> Result<SyncOutcome, SyncError> {
        self.model.apply_loaded_config(config);

        for (cell, offset_ms) in offsets_ms {
            if let Some(target) = self.model.cell_mut(cell) {
                target.params.sync_offset_ms = (*offset_ms).clamp(-MAX_OFFSET_MS, MAX_OFFSET_MS);
                target.show_offset();
            }
        }

        Ok(self.finish(None))
    }

    fn cell_mut(&mut self, cell: &str) -> Result<&mut SyncCell, SyncError> {
        let Some(target) = self.model.cell_mut(cell) else {
            return Err(SyncError::UnknownCell(cell.to_owned()));
        };
        Ok(target)
    }

    fn index_of(&self, cell: &str) -> Result<usize, SyncError> {
        self.model
            .index_of(cell)
            .ok_or_else(|| SyncError::UnknownCell(cell.to_owned()))
    }

    fn new_token(&mut self) -> BroadcastToken {
        self.next_token += 1;
        let token = BroadcastToken(self.next_token);
        self.last_token = Some(token);
        token
    }

    /// Turn the effects the rules produced into the commands the shell applies.
    fn finish(&mut self, token: Option<BroadcastToken>) -> SyncOutcome {
        let mut outcome = SyncOutcome {
            token,
            ..SyncOutcome::default()
        };

        for effect in self.model.take_effects() {
            match effect {
                SyncEffect::Seek { cell, position_ms } => {
                    // The seek it is handed is the one on its way
                    // (`block.arriving_time` counts it as there already until it
                    // lands), so a later offset change sees the target.
                    if let Some(target) = self.model.cell_mut(&cell) {
                        target.note_seek_issued(position_ms);
                    }
                    outcome.commands.push(SyncCommand::Seek { cell, position_ms });
                }
                SyncEffect::SeekPercent { cell, fraction } => {
                    outcome
                        .commands
                        .push(SyncCommand::SeekPercent { cell, fraction });
                }
                SyncEffect::Rate { cell, rate } => {
                    outcome.commands.push(SyncCommand::SetRate { cell, rate });
                }
                SyncEffect::Paused { cell, paused } => {
                    outcome.commands.push(if paused {
                        SyncCommand::Pause { cell }
                    } else {
                        SyncCommand::Play { cell }
                    });
                }
                SyncEffect::View { cell, patch } => {
                    outcome.commands.push(SyncCommand::View { cell, patch });
                }
                SyncEffect::Info { .. } => outcome.notes.push(effect),
                SyncEffect::OffsetNote { .. } => outcome.notes.push(effect),
                SyncEffect::PlaylistSet { key, value } => {
                    outcome.playlist_writes.push((key, value));
                }
            }
        }

        outcome
    }
}

/// The observation a descriptor already carries.
fn observation_from(descriptor: &CellDescriptor) -> CellObservation {
    CellObservation {
        cell: descriptor.cell.clone(),
        position_ms: descriptor.position_ms,
        duration_ms: Some(descriptor.duration_ms),
        is_paused: Some(descriptor.is_paused),
        rate: Some(descriptor.rate),
        is_initialized: Some(descriptor.is_initialized),
        is_seekable: Some(descriptor.is_seekable),
        is_live: Some(descriptor.is_live),
        ms_per_frame: Some(descriptor.ms_per_frame),
    }
}

/// The hold boundary: a target at or past `length - END_HOLD_MS` is held on its
/// last frame (kept here so the shell and the docs have one name for it).
pub const END_HOLD_BOUNDARY_MS: i64 = END_HOLD_MS;
