//! Reload All: what every cell must get back after its file is reloaded.
//!
//! Upstream's "Reload All" reloads each video's file so a changed option takes
//! effect, then puts every cell back where it was (position, playing state,
//! volume, rate, aspect, loop). The app's `PlayerSession::reload()`
//! (`engine/session.rs`) does the reload honestly — a new generation, so the
//! replaced file's late events are discarded — but it resets exactly the
//! things this module plans to restore: the position and the duration go to
//! zero and the video size is cleared, while the requested volume, the cap,
//! the mute flag, the rate and the loop bounds survive in the session's core
//! but are **not** re-sent to a fresh libmpv stream.
//!
//! So Reload All is a plan over snapshots and an executor over an injectable
//! [`SessionControl`] port:
//!
//! 1. [`plan_reload_all`] turns each cell's snapshot into the ordered steps the
//!    cell needs (decode mode before the reload, then position, playing state,
//!    volume, cap, mute, rate, loop, and any shell-owned property);
//! 2. [`execute_reload_all`] runs those steps through the port, waiting for the
//!    file (non-blocking: a cell whose load has not finished is **deferred**,
//!    never closed and never failed) and returning an outcome per cell.
//!
//! Two details worth the paragraph:
//!
//! - **The aspect ratio is the renderer's, not mpv's** (ADR `0014` Decision 1:
//!   placement comes from #11's geometry, so `video-aspect-override` is not
//!   used here). Reload All therefore cannot lose it by reloading — and the
//!   planner still carries an explicit override when a caller sets one
//!   ([`SessionControlSnapshot::aspect_override`]), restoring it with the exact
//!   `video-aspect-override` property and proving the step is planned.
//! - **Sync offsets are not on this branch** (#19 is not merged), so the
//!   planner has an explicit [`ReloadPlan::extra_restore`] hook: a shell that
//!   owns per-cell properties (a sync offset after #19, anything else later)
//!   passes them as `(property, value)` pairs and they are forwarded to every
//!   reloaded cell **after** the reload. Nothing here imports `crate::sync`.

use serde::{Deserialize, Serialize};

use super::policy::DecodeMode;

/// The playing state a cell is put back into (`engine::model::PlaybackState`,
/// narrowed to the three the player has).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionPlayback {
    /// Playing: `play()` after the reload.
    Playing,
    /// Paused: `pause()` after the reload.
    Paused,
    /// Stopped: `pause()` as well (a stopped cell is not started by a reload).
    Stopped,
}

/// Everything Reload All needs from one cell, read once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionControlSnapshot {
    /// The session's id.
    pub id: String,
    /// Where it is now, in milliseconds.
    pub position_ms: i64,
    /// The duration in milliseconds (`0` while unknown).
    pub duration_ms: i64,
    /// Whether it was playing, paused or stopped.
    pub playback: SessionPlayback,
    /// The requested volume in percent.
    pub volume_percent: f64,
    /// The volume cap (100/150/200).
    pub volume_max_percent: u16,
    /// Whether it was muted.
    pub muted: bool,
    /// The speed.
    pub rate: f64,
    /// The loop's start, if one was set.
    pub loop_start_ms: Option<i64>,
    /// The loop's end, if one was set.
    pub loop_end_ms: Option<i64>,
    /// An explicit `video-aspect-override`, when the caller keeps one (`None`
    /// in the shipped app: placement is the renderer's, ADR `0014`).
    pub aspect_override: Option<String>,
}

impl SessionControlSnapshot {
    /// A cell at the start of its file, playing, with every default.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            position_ms: 0,
            duration_ms: 0,
            playback: SessionPlayback::Playing,
            volume_percent: 100.0,
            volume_max_percent: 100,
            muted: true,
            rate: 1.0,
            loop_start_ms: None,
            loop_end_ms: None,
            aspect_override: None,
        }
    }

    /// The position to restore: clamped to the duration when it is known, so a
    /// cell that was at (or past) its end does not seek nowhere.
    pub fn restore_position_ms(&self) -> i64 {
        let position = self.position_ms.max(0);
        if self.duration_ms > 0 {
            position.min(self.duration_ms)
        } else {
            position
        }
    }
}

/// The player, as Reload All needs it. Implemented by
/// [`super::session::PlayerSessionControl`] over the real
/// [`crate::engine::PlayerSession`], and by a recorder in tests.
pub trait SessionControl {
    /// This cell's current state.
    fn snapshot(&self) -> SessionControlSnapshot;
    /// Set the `hwdec` option (before the reload, so the new stream uses it).
    fn set_decode_mode(&self, mode: DecodeMode) -> Result<(), String>;
    /// Reload the file on the same handle.
    fn reload(&self) -> Result<(), String>;
    /// Seek exactly.
    fn seek_absolute_ms(&self, position_ms: i64, exact: bool) -> Result<(), String>;
    /// Start playing.
    fn play(&self) -> Result<(), String>;
    /// Pause.
    fn pause(&self) -> Result<(), String>;
    /// Set the requested volume in percent.
    fn set_volume_percent(&self, percent: f64) -> Result<(), String>;
    /// Set the volume cap.
    fn set_volume_max(&self, percent: u16) -> Result<(), String>;
    /// Set the mute flag.
    fn set_muted(&self, muted: bool) -> Result<(), String>;
    /// Set the speed.
    fn set_rate(&self, rate: f64) -> Result<(), String>;
    /// Set both loop bounds (`None` clears a side).
    fn set_loop_range(&self, start_ms: Option<i64>, end_ms: Option<i64>) -> Result<(), String>;
    /// Set one mpv property.
    fn set_av_property(&self, name: &str, value: &str) -> Result<(), String>;
    /// Run one mpv command.
    fn run_av_command(&self, args: &[String]) -> Result<(), String>;
    /// Read one mpv property as a string.
    fn av_property_string(&self, name: &str) -> Result<Option<String>, String>;
}

/// One ordered step of a cell's reload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReloadStep {
    /// Send `hwdec` for the new mode **before** the reload.
    SetDecodeMode {
        /// The mode the reloaded cell gets.
        mode: DecodeMode,
    },
    /// Reload the file.
    Reload,
    /// Seek back to the saved position, exactly.
    RestorePosition {
        /// The clamped position, in milliseconds.
        position_ms: i64,
    },
    /// Restore the playing state.
    RestorePlayback {
        /// Playing, paused or stopped.
        playback: SessionPlayback,
    },
    /// Restore the requested volume.
    RestoreVolume {
        /// Percent.
        percent: f64,
    },
    /// Restore the volume cap.
    RestoreVolumeMax {
        /// Percent.
        percent: u16,
    },
    /// Restore the mute flag.
    RestoreMuted {
        /// Muted.
        muted: bool,
    },
    /// Restore the speed.
    RestoreRate {
        /// The rate.
        rate: f64,
    },
    /// Restore both loop bounds.
    RestoreLoop {
        /// Start, `None` for none.
        start_ms: Option<i64>,
        /// End, `None` for none.
        end_ms: Option<i64>,
    },
    /// Restore a shell-owned mpv property after the reload (the aspect
    /// override, a sync offset once #19 lands).
    RestoreProperty {
        /// The property name.
        name: String,
        /// Its value.
        value: String,
    },
}

/// One cell's plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CellReloadPlan {
    /// The session's id.
    pub id: String,
    /// The mode the cell is reloaded with.
    pub decode_mode: DecodeMode,
    /// The position the plan restores, for the caller's own reporting.
    pub position_ms: i64,
    /// The ordered steps.
    pub steps: Vec<ReloadStep>,
}

/// Every cell's plan, plus the shell-owned properties forwarded to all of them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReloadPlan {
    /// One plan per cell, in the order given.
    pub cells: Vec<CellReloadPlan>,
    /// Extra `(property, value)` restores forwarded after every reload (the
    /// sync offset hook: #19 is not merged on this base).
    pub extra_restore: Vec<(String, String)>,
}

impl ReloadPlan {
    /// The number of cells.
    pub fn len(&self) -> usize {
        self.cells.len()
    }

    /// Whether there is nothing to reload.
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// The cell with this id, if planned.
    pub fn cell(&self, id: &str) -> Option<&CellReloadPlan> {
        self.cells.iter().find(|cell| cell.id == id)
    }
}

/// Plan Reload All for `snapshots`, applying `mode` and the shell's
/// `extra_restore` properties.
pub fn plan_reload_all(
    snapshots: &[SessionControlSnapshot],
    mode: DecodeMode,
    extra_restore: &[(String, String)],
) -> ReloadPlan {
    let cells = snapshots
        .iter()
        .map(|snapshot| {
            let position_ms = snapshot.restore_position_ms();
            let mut steps = vec![
                // Before the reload: the new stream opens with the new decoder.
                ReloadStep::SetDecodeMode { mode },
                ReloadStep::Reload,
                ReloadStep::RestorePosition { position_ms },
                // Always explicit: a reload does not re-send the player's
                // volume/rate/loop to the fresh stream.
                ReloadStep::RestorePlayback {
                    playback: snapshot.playback,
                },
                ReloadStep::RestoreVolume {
                    percent: snapshot.volume_percent,
                },
                ReloadStep::RestoreVolumeMax {
                    percent: snapshot.volume_max_percent,
                },
                ReloadStep::RestoreMuted {
                    muted: snapshot.muted,
                },
                ReloadStep::RestoreRate {
                    rate: snapshot.rate,
                },
                ReloadStep::RestoreLoop {
                    start_ms: snapshot.loop_start_ms,
                    end_ms: snapshot.loop_end_ms,
                },
            ];
            if let Some(aspect) = &snapshot.aspect_override
                && !aspect.is_empty()
                && aspect != "no"
            {
                steps.push(ReloadStep::RestoreProperty {
                    name: "video-aspect-override".to_owned(),
                    value: aspect.clone(),
                });
            }
            for (name, value) in extra_restore {
                steps.push(ReloadStep::RestoreProperty {
                    name: name.clone(),
                    value: value.clone(),
                });
            }
            CellReloadPlan {
                id: snapshot.id.clone(),
                decode_mode: mode,
                position_ms,
                steps,
            }
        })
        .collect();

    ReloadPlan {
        cells,
        extra_restore: extra_restore.to_vec(),
    }
}

/// What one cell's reload ended with.
#[derive(Debug, Clone, PartialEq)]
pub struct CellReloadOutcome {
    /// The session's id.
    pub id: String,
    /// The decode mode the cell's reload was planned with, so a resumed cell
    /// reports the mode it is really in (ADR `0023` §6).
    pub decode_mode: DecodeMode,
    /// Whether every step ran.
    pub ok: bool,
    /// The position the plan restored (or would have).
    pub position_ms: i64,
    /// The error, when a step refused.
    pub error: Option<String>,
}

/// One cell whose reload is still loading: its remaining steps, kept for a
/// later [`resume_restores`] (the cell is never closed or failed for it).
#[derive(Debug, Clone, PartialEq)]
pub struct PendingRestore {
    /// The session's id.
    pub id: String,
    /// The mode the cell's reload was planned with, carried so a resumed cell
    /// reports the mode it is really in rather than a hard-coded default (the
    /// remaining steps never contain `SetDecodeMode`: it already ran).
    pub decode_mode: DecodeMode,
    /// The steps left, in order.
    pub steps: Vec<ReloadStep>,
}

/// The whole run's result.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ReloadOutcome {
    /// One outcome per cell that finished (successfully or not).
    pub cells: Vec<CellReloadOutcome>,
    /// The cells still loading.
    pub pending: Vec<PendingRestore>,
}

impl ReloadOutcome {
    /// How many cells were fully restored.
    pub fn restored(&self) -> usize {
        self.cells.iter().filter(|cell| cell.ok).count()
    }

    /// How many cells failed.
    pub fn failed(&self) -> usize {
        self.cells.iter().filter(|cell| !cell.ok).count()
    }

    /// Whether anything is still loading.
    pub fn is_complete(&self) -> bool {
        self.pending.is_empty()
    }
}

/// The sessions Reload All drives.
pub trait ReloadHost {
    /// The session with this id, while it is open.
    fn session(&self, id: &str) -> Option<&dyn SessionControl>;
    /// Whether the reload finished reading the file: `Some(true)` ready,
    /// `Some(false)` still loading, `None` when the session is gone.
    fn is_ready(&self, id: &str) -> Option<bool>;
}

/// Run every cell's plan through its session, deferring any cell whose file is
/// still loading.
pub fn execute_reload_all(plan: &ReloadPlan, host: &dyn ReloadHost) -> ReloadOutcome {
    let mut outcome = ReloadOutcome::default();
    for cell in &plan.cells {
        run_cell(cell, host, &mut outcome);
    }
    outcome
}

/// Retry the deferred cells of an earlier run.
pub fn resume_restores(outcome: &mut ReloadOutcome, host: &dyn ReloadHost) {
    let pending = std::mem::take(&mut outcome.pending);
    for cell in pending {
        // The remaining steps still carry the position the cell is being put
        // back to, so the resumed outcome reports it rather than a zero.
        let position_ms = cell
            .steps
            .iter()
            .find_map(|step| match step {
                ReloadStep::RestorePosition { position_ms } => Some(*position_ms),
                _ => None,
            })
            .unwrap_or(0);
        let plan = CellReloadPlan {
            id: cell.id.clone(),
            decode_mode: cell.decode_mode,
            position_ms,
            steps: cell.steps,
        };
        let mut rest = ReloadOutcome::default();
        run_cell(&plan, host, &mut rest);
        outcome.cells.extend(rest.cells);
        outcome.pending.extend(rest.pending);
    }
}

fn run_cell(cell: &CellReloadPlan, host: &dyn ReloadHost, outcome: &mut ReloadOutcome) {
    let Some(session) = host.session(&cell.id) else {
        outcome.cells.push(CellReloadOutcome {
            id: cell.id.clone(),
            decode_mode: cell.decode_mode,
            ok: false,
            position_ms: cell.position_ms,
            error: Some(format!("no session {}", cell.id)),
        });
        return;
    };

    let mut index = 0;
    while index < cell.steps.len() {
        let step = &cell.steps[index];
        if let Err(error) = apply_step(session, step) {
            outcome.cells.push(CellReloadOutcome {
                id: cell.id.clone(),
                decode_mode: cell.decode_mode,
                ok: false,
                position_ms: cell.position_ms,
                error: Some(error),
            });
            return;
        }
        if matches!(step, ReloadStep::Reload) {
            match host.is_ready(&cell.id) {
                Some(true) => {}
                Some(false) => {
                    outcome.pending.push(PendingRestore {
                        id: cell.id.clone(),
                        decode_mode: cell.decode_mode,
                        steps: cell.steps[index + 1..].to_vec(),
                    });
                    return;
                }
                None => {
                    outcome.cells.push(CellReloadOutcome {
                        id: cell.id.clone(),
                        decode_mode: cell.decode_mode,
                        ok: false,
                        position_ms: cell.position_ms,
                        error: Some(format!("session {} closed during the reload", cell.id)),
                    });
                    return;
                }
            }
        }
        index += 1;
    }

    outcome.cells.push(CellReloadOutcome {
        id: cell.id.clone(),
        decode_mode: cell.decode_mode,
        ok: true,
        position_ms: cell.position_ms,
        error: None,
    });
}

fn apply_step(session: &dyn SessionControl, step: &ReloadStep) -> Result<(), String> {
    match step {
        ReloadStep::SetDecodeMode { mode } => session.set_decode_mode(*mode),
        ReloadStep::Reload => session.reload(),
        ReloadStep::RestorePosition { position_ms } => session.seek_absolute_ms(*position_ms, true),
        ReloadStep::RestorePlayback { playback } => match playback {
            SessionPlayback::Playing => session.play(),
            SessionPlayback::Paused | SessionPlayback::Stopped => session.pause(),
        },
        ReloadStep::RestoreVolume { percent } => session.set_volume_percent(*percent),
        ReloadStep::RestoreVolumeMax { percent } => session.set_volume_max(*percent),
        ReloadStep::RestoreMuted { muted } => session.set_muted(*muted),
        ReloadStep::RestoreRate { rate } => session.set_rate(*rate),
        ReloadStep::RestoreLoop { start_ms, end_ms } => {
            session.set_loop_range(*start_ms, *end_ms)
        }
        ReloadStep::RestoreProperty { name, value } => session.set_av_property(name, value),
    }
}
