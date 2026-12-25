//! The seek-sync rules across cells (P2.4, issue #19): a faithful port of the
//! relevant `VideoBlocksManager` methods in upstream
//! `gridplayer/player/managers/video_blocks.py` at commit `0d39520`.
//!
//! - `seek_sync_percent` (`:562-573`) and `seek_sync_timecode` (`:575-582`)
//!   gate on the mode and always skip the leader;
//! - `seek_others_timecode` (`:584-609`): a non-timecode call sends the raw
//!   time to every other cell (offsets ignored); a timecode call sends each to
//!   its own `go_to(shared)`, the leader's moment minus the leader's offset;
//! - `set_seek_sync_mode` (`:614-624`): persists, re-shows every cell's offset,
//!   and lets go of every hold when seeks are no longer by the time;
//! - `line_up_offsets` (`:635-655`): every lined-up cell's offset becomes its
//!   arrival less the first (active) cell's shared time, so what each shows now
//!   is the same moment; seeks are then synced by the time;
//! - `has_offsets` (`:657-658`) and `_is_lined_up_on_play` (`:778-779`);
//! - `sync_frame_step_pause` (`:812-817`) and `sync_frame_step` (`:819-834`).
//!
//! The model owns the cells and their shared synchronization state; a caller
//! drains the [`SyncEffect`]s it made. `SyncCoordinator` is the production
//! caller; `tests/sync_oracle.rs` is the verbatim oracle replay.

use serde_json::json;

use crate::sync::control::SyncCell;
use crate::sync::model::{SeekSteps, SeekSyncMode, SyncConfig, SyncEffect};

/// The cells and the synchronization state one playlist's grid owns.
#[derive(Debug, Clone)]
pub struct SyncModel {
    /// The cells, in the order the grid holds them.
    pub cells: Vec<SyncCell>,
    /// How seeks are synced (`_ctx.seek_sync_mode`).
    pub seek_sync_mode: SeekSyncMode,
    /// Whether play/pause is synced (`_ctx.is_pause_sync`).
    pub pause_sync: bool,
    /// Whether speed is synced (`_ctx.is_rate_sync`).
    pub rate_sync: bool,
    /// Whether views are synced (`_ctx.is_view_sync`).
    pub view_sync: bool,
    /// The seek steps, in seconds.
    pub seek_steps: SeekSteps,
    /// Which cell is active (the one the viewer last touched).
    pub active: usize,
    model_effects: Vec<SyncEffect>,
}

impl SyncModel {
    /// A model over `cells`, with `config` in force.
    pub fn new(cells: Vec<SyncCell>, config: SyncConfig) -> Self {
        let mut model = Self {
            cells,
            seek_sync_mode: config.seek_sync_mode,
            pause_sync: config.pause_sync,
            rate_sync: config.rate_sync,
            view_sync: config.view_sync,
            seek_steps: config.seek_steps,
            active: 0,
            model_effects: Vec::new(),
        };
        model.set_cell_modes();
        model
    }

    /// The configuration in force.
    pub fn config(&self) -> SyncConfig {
        SyncConfig {
            seek_sync_mode: self.seek_sync_mode,
            view_sync: self.view_sync,
            pause_sync: self.pause_sync,
            rate_sync: self.rate_sync,
            seek_steps: self.seek_steps,
        }
    }

    fn set_cell_modes(&mut self) {
        for cell in &mut self.cells {
            cell.seek_sync_mode = self.seek_sync_mode;
        }
    }

    /// The cell with `id`, if it is registered.
    pub fn cell(&self, id: &str) -> Option<&SyncCell> {
        self.cells.iter().find(|cell| cell.id == id)
    }

    /// The cell with `id`, mutably.
    pub fn cell_mut(&mut self, id: &str) -> Option<&mut SyncCell> {
        self.cells.iter_mut().find(|cell| cell.id == id)
    }

    /// The index of `id`, if registered.
    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.cells.iter().position(|cell| cell.id == id)
    }

    /// Drain what the rules made, the model's own effects first.
    pub fn take_effects(&mut self) -> Vec<SyncEffect> {
        let mut effects = std::mem::take(&mut self.model_effects);
        for cell in &mut self.cells {
            effects.append(&mut cell.effects);
        }
        effects
    }

    /// Every cell's offset (a quick read for the state snapshot).
    pub fn offsets(&self) -> Vec<(String, i64)> {
        self.cells
            .iter()
            .map(|cell| (cell.id.clone(), cell.offset()))
            .collect()
    }

    // The manager's seek-sync methods --------------------------------------

    /// `seek_sync_percent` (`:562-573`): the others by percent, in percent
    /// mode only, never the leader.
    pub fn seek_sync_percent(&mut self, leader: usize, percent: f64) {
        if self.seek_sync_mode != SeekSyncMode::Percent {
            return;
        }

        for (index, cell) in self.cells.iter_mut().enumerate() {
            if index != leader {
                cell.seek_percent(percent);
            }
        }
    }

    /// `seek_sync_timecode` (`:575-582`): the others by time, in timecode mode
    /// only.
    pub fn seek_sync_timecode(&mut self, leader: usize, timecode: i64) {
        if self.seek_sync_mode != SeekSyncMode::Timecode {
            return;
        }

        self.seek_others_timecode(leader, timecode);
    }

    /// `seek_others_timecode` (`:584-609`).
    pub fn seek_others_timecode(&mut self, leader: usize, timecode: i64) {
        let Some(leader_cell) = self.cells.get(leader) else {
            return;
        };
        if !leader_cell.is_seekable || !leader_cell.is_video_initialized {
            return;
        }

        if self.seek_sync_mode != SeekSyncMode::Timecode {
            for (index, cell) in self.cells.iter_mut().enumerate() {
                if index != leader {
                    cell.seek(timecode);
                }
            }
            return;
        }

        let shared_ms = leader_cell.shared_time(timecode);

        // Where it went is where the others are to be, caught up to it.
        if let Some(leader_cell) = self.cells.get_mut(leader) {
            leader_cell.stop_catching_up();
        }

        for (index, cell) in self.cells.iter_mut().enumerate() {
            if index != leader {
                cell.go_to(shared_ms);
            }
        }
    }

    /// `set_seek_sync_mode` (`:614-624`): persist it, show every cell's offset,
    /// and let go of a hold out of a time no longer shared.
    pub fn set_seek_sync_mode(&mut self, mode: SeekSyncMode) {
        self.model_effects.push(SyncEffect::PlaylistSet {
            key: "playlist/seek_sync_mode".to_owned(),
            value: json!(mode.as_str()),
        });

        self.seek_sync_mode = mode;
        self.set_cell_modes();

        for cell in &mut self.cells {
            cell.show_offset();
            if mode != SeekSyncMode::Timecode {
                cell.let_go();
            }
        }
    }

    /// `_lined_up` (`:692-698`, as the harness supplies it): the initialized,
    /// seekable cells.
    pub fn lined_up(&self) -> Vec<usize> {
        self.cells
            .iter()
            .enumerate()
            .filter(|(_, cell)| cell.is_video_initialized && cell.is_seekable)
            .map(|(index, _)| index)
            .collect()
    }

    /// `line_up_offsets` (`:635-655`): what each video shows now is the same
    /// moment, the active one's kept; seeks are synced by the time from now on.
    pub fn line_up_offsets(&mut self) {
        let blocks = self.lined_up();
        if blocks.len() < 2 {
            return;
        }

        let first = if blocks.contains(&self.active) {
            self.active
        } else {
            blocks[0]
        };

        let shared_ms = {
            let first_cell = &self.cells[first];
            first_cell.shared_time(first_cell.arriving_time())
        };

        for &index in &blocks {
            let cell = &mut self.cells[index];
            let offset = cell.arriving_time() - shared_ms;
            cell.take_offset(offset, false);
            cell.let_go();
        }

        if self.seek_sync_mode != SeekSyncMode::Timecode {
            self.set_seek_sync_mode(SeekSyncMode::Timecode);
        }
    }

    /// `has_offsets` (`:657-658`).
    pub fn has_offsets(&self) -> bool {
        self.cells.iter().any(|cell| cell.offset() != 0)
    }

    /// `_is_lined_up_on_play` (`:778-779`): by the time, with offsets, a play
    /// lines the others up first.
    pub fn is_lined_up_on_play(&self) -> bool {
        self.seek_sync_mode == SeekSyncMode::Timecode && self.has_offsets()
    }

    /// `sync_frame_step_pause` (`:812-817`): whether a frame step pauses the
    /// others (play/pause synced, or seeks synced at all).
    pub fn sync_frame_step_pause(&self) -> bool {
        self.pause_sync || self.seek_sync_mode != SeekSyncMode::Disabled
    }

    /// `sync_frame_step` (`:819-834`): the others to where the leader's step
    /// landed. `leader_position` is what upstream's `leader.position` gives —
    /// a fraction of its duration — which the oracle's cell fixture models as
    /// its time in milliseconds (see `tests/sync_oracle.rs`).
    pub fn sync_frame_step(&mut self, leader: usize, leader_position: f64) {
        match self.seek_sync_mode {
            SeekSyncMode::Timecode => {
                let Some(time_ms) = self.cells.get(leader).map(|cell| cell.time_ms) else {
                    return;
                };
                self.seek_others_timecode(leader, time_ms);
            }
            SeekSyncMode::Percent => {
                for (index, cell) in self.cells.iter_mut().enumerate() {
                    if index != leader {
                        cell.seek_percent(leader_position);
                    }
                }
            }
            SeekSyncMode::Disabled => {}
        }
    }

    /// A `.gpls` opened: its settings and offsets apply **silently** — no
    /// seek, pause or rate command is made while it loads (issue #19: opening
    /// a synced playlist must not cascade). Upstream's playlist manager sets
    /// the `playlist/*_sync` settings from the session (`playlist.py:618-624`)
    /// and each video carries its own `sync_offset_ms` from the file
    /// (`models/video.py:195-197`): neither seeks.
    pub fn apply_loaded_config(&mut self, config: SyncConfig) {
        self.seek_sync_mode = config.seek_sync_mode;
        self.pause_sync = config.pause_sync;
        self.rate_sync = config.rate_sync;
        self.view_sync = config.view_sync;
        self.seek_steps = config.seek_steps;
        self.set_cell_modes();

        for cell in &mut self.cells {
            let offset = cell.offset();
            cell.take_offset(offset, true);
        }
    }

    /// A configuration change the viewer asked for, persisted like upstream's
    /// toggles (`toggle_pause_sync` and friends, `:684-698`).
    pub fn persist(&mut self, key: &str, value: serde_json::Value) {
        self.model_effects.push(SyncEffect::PlaylistSet {
            key: key.to_owned(),
            value,
        });
    }
}
