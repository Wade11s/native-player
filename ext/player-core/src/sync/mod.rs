//! Multi-video synchronization (P2.4, issue #19): every clip locked to the same
//! moment, with a per-cell offset for a camera that started late.
//!
//! SPEC §6.3 (the playlist's settings) and §7.11 (sync). The mechanism is
//! upstream GridPlayer's, ported rule for rule from commit `0d39520`:
//!
//! - [`control`] — `SyncControl`: the offset sign convention
//!   (`shared_time(t) = t - offset`, `target = shared + own_offset`), the
//!   `MAX_OFFSET_MS` clamp, the first-frame/last-frame holds with
//!   `END_HOLD_MS = 250`, `forget_offset` on another file, the `reloaded` hold,
//!   the catch-up and hold watchers, and the cell's offset note (`offset_txt`).
//! - [`manager`] — the `VideoBlocksManager` seek-sync methods: percent and
//!   timecode seeks that never re-seek the leader, mode changes that let go of
//!   holds, `line_up_offsets`, `has_offsets`, `_is_lined_up_on_play`, the frame
//!   step's pause and seek, and the silent playlist load.
//! - [`coordinator`] — the one mediator: `execute(action, origin)` with the
//!   [`coordinator::BroadcastToken`] anti-feedback guard, pause/rate/view
//!   broadcast, the scrub rule, the offset commands and the load-time offset
//!   reset, behind the [`coordinator::SessionSink`] and
//!   [`coordinator::ViewSyncSink`] seams.
//! - [`bridge`] — `Sync`, the nshm module TSX imports (JSON envelopes).
//!
//! What is proved where:
//!
//! - `tests/sync_oracle.rs` replays **all 144 scenarios / 2,136 steps** of the
//!   committed upstream golden oracle (`tests/fixtures/sync/sync_oracle.json`,
//!   SHA-256 `b857a31a…`), asserting every recorded field after every step.
//! - `tests/sync_coordinator.rs` proves the anti-feedback guard with 8 cells
//!   (one viewer action, exactly one command per target, bounded termination),
//!   the pause/rate/view broadcasts, the internal-pause rule, the silent
//!   playlist load, and the offset reset on another file.
//! - `tests/sync_playlist.rs` round-trips the sync settings and per-video
//!   offsets through the real `.gpls` codec.
//! - `tests/sync_offset_rules.rs` ports upstream's own concrete
//!   `tests/test_sync_offset.py` cases (sign convention, holds, frames, loops).
//!
//! The architecture, every upstream citation and the shell wiring are in
//! [`docs/decisions/0015-multi-video-sync.md`](../../../docs/decisions/0015-multi-video-sync.md).

pub mod bridge;
pub mod control;
pub mod coordinator;
pub mod manager;
pub mod model;

pub use bridge::Sync;
pub use control::{
    offset_txt, CATCH_UP_AHEAD_MAX_MS, CATCH_UP_GUESS_MAX_MS, CATCH_UP_MS, CATCH_UP_REPORTS,
    CATCH_UP_TRIES, CATCH_UP_WITHIN_MS, CLOCK_REACH_MS, END_HOLD_MS, HOLD_CHECKS, HOLD_CHECK_MS,
    HOLD_OFF_MS, HOLD_SEEKS, START_REACH_MS, SyncCell, VideoParams,
};
pub use coordinator::{
    dispatch, SessionSink, SyncCellView, SyncCoordinator, SyncStateView, ViewSyncSink,
    END_HOLD_BOUNDARY_MS,
};
pub use manager::SyncModel;
pub use model::{
    round_half_even, BroadcastToken, CellDescriptor, CellObservation, CommandOrigin, SeekSlot,
    SeekSteps, SeekSyncMode, SyncAction, SyncCommand, SyncConfig, SyncEffect, SyncError, SyncHold,
    SyncOutcome, ViewPatch, MAX_OFFSET_MS, SYNC_SETTING_KEYS,
};
