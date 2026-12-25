//! `Sync`, the nshm module TSX imports for multi-video synchronization (P2.4,
//! issue #19).
//!
//! One coordinator per handle (`Sync.create()`), so a test can make its own and
//! never touches the app's: `registerCell`, `observe`, `setActive`,
//! `execute(actionJson)`, `onSessionState(cell, paused, token?)`, `snapshot`,
//! `destroy`, `count`. The continuous-clock drivers are here too —
//! `followClock(handle, cell, timeMs, nowMs)` for every position report,
//! `tick(handle, nowMs)` for the shell's timer, and
//! `noteEndReached(handle, cell, nowMs)` for the loop-wrap/end-of-file seam — so
//! a TS caller drives the hold/start/catch-up machinery without this module
//! knowing what a session is. The pure helpers (`offsetText`, `seekStepMs`,
//! `sharedTime`, `goTo`) are here too, and `configFromPlaylist` reads a
//! `.gpls`'s settings through the playlist codec's model.
//!
//! Every answer is a JSON envelope (`{"ok": true, …}` / `{"ok": false,
//! "error": …}`), never a thrown exception or a panic — the shape issue #15's
//! `SettingsStore` and issue #16's `LoopSeek` established.
//!
//! What is deliberately **not** here: applying the commands to real sessions.
//! `execute` answers the planned [`SyncCommand`]s; the shell's controller
//! applies them through `PlayerSession` (`play`, `pause`, `set_rate`,
//! `seek_absolute_ms`) and hands any report back with
//! `onSessionState(..., token)`. That keeps this module free of libmpv, so
//! `cargo test` and pure headless `nsh test` need no player.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

use nsh_core::prelude::*;
use serde_json::{Value, json};

use super::control::offset_txt;
use super::coordinator::SyncCoordinator;
use super::model::{
    BroadcastToken, CellDescriptor, CellObservation, CommandOrigin, SeekSlot, SyncAction,
    SyncConfig, SyncOutcome,
};

/// The coordinators by handle.
struct Coordinators {
    next: u64,
    by_handle: BTreeMap<String, SyncCoordinator>,
}

fn coordinators() -> &'static Mutex<Coordinators> {
    static COORDINATORS: OnceLock<Mutex<Coordinators>> = OnceLock::new();
    COORDINATORS.get_or_init(|| {
        Mutex::new(Coordinators {
            next: 1,
            by_handle: BTreeMap::new(),
        })
    })
}

fn lock() -> MutexGuard<'static, Coordinators> {
    coordinators()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

fn failure(error: impl Into<String>) -> String {
    json!({ "ok": false, "error": error.into() }).to_string()
}

fn ok_outcome(outcome: &SyncOutcome) -> String {
    match serde_json::to_value(outcome) {
        Ok(value) => json!({ "ok": true, "outcome": value }).to_string(),
        Err(error) => failure(format!("the outcome is not serializable: {error}")),
    }
}

fn with_coordinator<T>(
    handle: &str,
    with: impl FnOnce(&mut SyncCoordinator) -> Result<T, String>,
) -> Result<T, String> {
    let mut all = lock();
    let coordinator = all
        .by_handle
        .get_mut(handle)
        .ok_or_else(|| format!("no sync coordinator for handle {handle}"))?;
    with(coordinator)
}

fn parse<T: serde::de::DeserializeOwned>(text: &str, what: &str) -> Result<T, String> {
    serde_json::from_str(text).map_err(|error| format!("{what} is not valid: {error}"))
}

/// The multi-video synchronization coordinator.
#[module]
pub struct Sync;

#[module]
impl Sync {
    /// Create a coordinator: answers its handle (`"sync-1"`).
    pub fn create() -> String {
        let mut all = lock();
        let handle = format!("sync-{}", all.next);
        all.next += 1;
        all.by_handle.insert(handle.clone(), SyncCoordinator::new());
        handle
    }

    /// Destroy a coordinator: whether it was there.
    pub fn destroy(handle: String) -> bool {
        lock().by_handle.remove(&handle).is_some()
    }

    /// How many coordinators exist (the leak test).
    pub fn count() -> u32 {
        u32::try_from(lock().by_handle.len()).unwrap_or(u32::MAX)
    }

    /// The configuration, cells, holds and offsets as TS draws them.
    pub fn snapshot(handle: String) -> String {
        let result = with_coordinator(&handle, |coordinator| {
            serde_json::to_value(coordinator.state())
                .map_err(|error| format!("the state is not serializable: {error}"))
        });
        match result {
            Ok(state) => json!({ "ok": true, "state": state }).to_string(),
            Err(error) => failure(error),
        }
    }

    /// Register a cell (`CellDescriptor` JSON): idempotent.
    pub fn register_cell(handle: String, cell_json: String) -> String {
        let result = with_coordinator(&handle, |coordinator| {
            let descriptor: CellDescriptor = parse(&cell_json, "the cell")?;
            coordinator
                .register_cell(descriptor)
                .map_err(|error| error.to_string())
        });
        match result {
            Ok(()) => json!({ "ok": true }).to_string(),
            Err(error) => failure(error),
        }
    }

    /// Remove a cell: whether it was there.
    pub fn unregister_cell(handle: String, cell: String) -> String {
        let result = with_coordinator(&handle, |coordinator| Ok(coordinator.unregister_cell(&cell)));
        match result {
            Ok(removed) => json!({ "ok": true, "removed": removed }).to_string(),
            Err(error) => failure(error),
        }
    }

    /// Update a cell from an engine report (`CellObservation` JSON).
    pub fn observe(handle: String, observation_json: String) -> String {
        let result = with_coordinator(&handle, |coordinator| {
            let observation: CellObservation = parse(&observation_json, "the observation")?;
            coordinator
                .observe(observation)
                .map_err(|error| error.to_string())
        });
        match result {
            Ok(()) => json!({ "ok": true }).to_string(),
            Err(error) => failure(error),
        }
    }

    /// Which cell the viewer last touched.
    pub fn set_active(handle: String, cell: String) -> String {
        let result =
            with_coordinator(&handle, |coordinator| {
                coordinator.set_active(&cell).map_err(|error| error.to_string())
            });
        match result {
            Ok(()) => json!({ "ok": true }).to_string(),
            Err(error) => failure(error),
        }
    }

    /// Execute one viewer action (`SyncAction` JSON): answers the commands.
    pub fn execute(handle: String, action_json: String) -> String {
        let result = with_coordinator(&handle, |coordinator| {
            let action: SyncAction = parse(&action_json, "the action")?;
            coordinator
                .execute(&action, CommandOrigin::Direct)
                .map(|outcome| ok_outcome(&outcome))
                .map_err(|error| error.to_string())
        });
        match result {
            Ok(answer) => answer,
            Err(error) => failure(error),
        }
    }

    /// A sink's report of a state it applied, with the token of the broadcast
    /// that asked for it (absent for a direct report). Never broadcasts: a
    /// token that is not the last issued one is `suppressed: true`.
    pub fn on_session_state(
        handle: String,
        cell: String,
        paused: bool,
        token: Option<u64>,
    ) -> String {
        let result = with_coordinator(&handle, |coordinator| {
            let origin = token.map_or(CommandOrigin::Direct, |token| {
                CommandOrigin::SyncBroadcast(BroadcastToken(token))
            });
            coordinator
                .on_session_state(&cell, paused, origin)
                .map(|outcome| ok_outcome(&outcome))
                .map_err(|error| error.to_string())
        });
        match result {
            Ok(answer) => answer,
            Err(error) => failure(error),
        }
    }

    /// A `.gpls`'s synchronization settings as a `SyncConfig`: the text is read
    /// by the real codec (`parse_playlist_text`, issue #8), so a hand-edited
    /// file and a saved one are read the same way.
    pub fn config_from_playlist(playlist_text: String) -> String {
        let document = match crate::playlist::parse_playlist_text(&playlist_text, None) {
            Ok(document) => document,
            Err(error) => return failure(format!("the playlist does not load: {error}")),
        };
        let settings = &document.playlist.settings;
        let config = SyncConfig {
            seek_sync_mode: settings.seek_sync_mode.unwrap_or(super::model::SeekSyncMode::Disabled),
            view_sync: settings.view_sync.unwrap_or(false),
            pause_sync: settings.pause_sync.unwrap_or(false),
            rate_sync: settings.rate_sync.unwrap_or(false),
            seek_steps: super::model::SeekSteps {
                short_s: settings.seek_step_short.unwrap_or(5.0),
                medium_s: settings.seek_step_medium.unwrap_or(15.0),
                long_s: settings.seek_step_long.unwrap_or(30.0),
            },
        };
        match serde_json::to_value(config) {
            Ok(value) => json!({ "ok": true, "config": value }).to_string(),
            Err(error) => failure(format!("the config is not serializable: {error}")),
        }
    }

    /// A `.gpls`'s per-video offsets, by local path. A film that is not on this
    /// machine is read from the codec's kept raw entry, so its offset survives a
    /// round trip that could not open it.
    pub fn offsets_from_playlist(playlist_text: String) -> String {
        let document = match crate::playlist::parse_playlist_text(&playlist_text, None) {
            Ok(document) => document,
            Err(error) => return failure(format!("the playlist does not load: {error}")),
        };

        let mut offsets: Vec<Value> = document
            .playlist
            .videos
            .iter()
            .map(|video| {
                json!({
                    "uri": video.uri,
                    "syncOffsetMs": video.sync_offset_ms,
                })
            })
            .collect();

        for raw in &document.skipped_missing_local_raw {
            let uri = raw.get("uri").and_then(Value::as_str).unwrap_or_default();
            let offset = raw
                .get("sync_offset_ms")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            offsets.push(json!({ "uri": uri, "syncOffsetMs": offset }));
        }

        json!({ "ok": true, "offsets": offsets }).to_string()
    }

    /// A time one playing is at (`follow_clock`, `video_blocks.py:781-810`):
    /// the pass every position report drives. Held cells go back into the shared
    /// time, countdowns refresh, start timers are set, and cells just put into
    /// the shared time are measured for a catch-up.
    ///
    /// `nowMs` is the caller's monotonic clock in milliseconds; answers the same
    /// envelope as `execute` (commands and notes are usually empty — the pass's
    /// own effects are the holds' seeks and notes).
    pub fn follow_clock(handle: String, cell: String, time_ms: i64, now_ms: i64) -> String {
        let result = with_coordinator(&handle, |coordinator| {
            coordinator
                .follow_clock(&cell, time_ms, now_ms)
                .map(|outcome| ok_outcome(&outcome))
                .map_err(|error| error.to_string())
        });
        match result {
            Ok(answer) => answer,
            Err(error) => failure(error),
        }
    }

    /// The periodic tick: every start timer, hold check and catch-up seek due at
    /// `nowMs` fires (upstream's `_start_timer`, `_hold_timer` and the catch-up's
    /// 0 ms single shot). The shell calls it on a UI timer whose period is
    /// `HOLD_CHECK_MS` (400 ms), which is upstream's shortest period.
    pub fn tick(handle: String, now_ms: i64) -> String {
        let result = with_coordinator(&handle, |coordinator| {
            Ok(ok_outcome(&coordinator.tick(now_ms)))
        });
        match result {
            Ok(answer) => answer,
            Err(error) => failure(error),
        }
    }

    /// Played to its end while another plays on: the `hold_at_end` seam
    /// (`video_block_sync.py:288-330`, called from `video_block.py:1956,2013`).
    /// The shell calls it on a loop wrap or an end-of-file whose end action is
    /// a loop, before the player starts over.
    pub fn note_end_reached(handle: String, cell: String, now_ms: i64) -> String {
        let result = with_coordinator(&handle, |coordinator| {
            coordinator
                .note_end_reached(&cell, now_ms)
                .map(|outcome| ok_outcome(&outcome))
                .map_err(|error| error.to_string())
        });
        match result {
            Ok(answer) => answer,
            Err(error) => failure(error),
        }
    }

    /// An offset as the cell's bar writes it (`0:00`, `+0:03`, `-0:00.100`).
    pub fn offset_text(offset_ms: i64) -> String {
        json!({ "ok": true, "text": offset_txt(offset_ms) }).to_string()
    }

    /// A seek step's distance: `round(seconds * 1000)`, half to even
    /// (`utils/step_sizes.py:34-40`).
    pub fn seek_step_ms(seconds: f64) -> String {
        json!({
            "ok": true,
            "ms": super::model::round_half_even(seconds * 1000.0),
        })
        .to_string()
    }

    /// The time shared at a cell's time: `time - offset`.
    pub fn shared_time(handle: String, cell: String, time_ms: i64) -> String {
        let result = with_coordinator(&handle, |coordinator| {
            coordinator
                .model()
                .cell(&cell)
                .map(|cell| cell.shared_time(time_ms))
                .ok_or_else(|| format!("no sync cell {cell}"))
        });
        match result {
            Ok(shared_ms) => json!({ "ok": true, "sharedMs": shared_ms }).to_string(),
            Err(error) => failure(error),
        }
    }

    /// Where a cell goes for a shared time: the `go_to` rule, applied. Answers
    /// every effect it planned — the seek (a hold seeks to the first or last
    /// frame; a move inside the file seeks to `shared + offset`) **and** the
    /// notes: the hold's "Starts in …"/"Ended" and the offset tag. Upstream's
    /// `go_to` emits all of them; dropping the notes here would hide the
    /// countdown from a TS caller.
    pub fn go_to(handle: String, cell: String, shared_ms: i64) -> String {
        let result = with_coordinator(&handle, |coordinator| {
            let Some(target) = coordinator.model_mut().cell_mut(&cell) else {
                return Err(format!("no sync cell {cell}"));
            };
            target.go_to(shared_ms);

            let mut commands = Vec::new();
            let mut notes = Vec::new();
            for effect in coordinator.model_mut().take_effects() {
                match effect {
                    super::model::SyncEffect::Seek {
                        cell,
                        position_ms,
                    } => commands.push(json!({
                        "kind": "seek",
                        "cell": cell,
                        "positionMs": position_ms,
                    })),
                    effect @ (super::model::SyncEffect::Info { .. }
                    | super::model::SyncEffect::OffsetNote { .. }) => notes.push(effect),
                    _ => {}
                }
            }
            Ok(json!({
                "ok": true,
                "commands": commands,
                "notes": notes,
            })
            .to_string())
        });
        match result {
            Ok(answer) => answer,
            Err(error) => failure(error),
        }
    }

    /// A cell's offset and the hold it is in, by id.
    pub fn cell_state(handle: String, cell: String) -> String {
        let result = with_coordinator(&handle, |coordinator| {
            let target = coordinator
                .model()
                .cell(&cell)
                .ok_or_else(|| format!("no sync cell {cell}"))?;
            Ok(json!({
                "ok": true,
                "cell": target.id,
                "sessionId": target.session_id.clone().unwrap_or_else(|| target.id.clone()),
                "syncOffsetMs": target.offset(),
                "offsetTxt": target.get_offset(),
                "hold": target.hold.map(super::model::SyncHold::name),
                "isHeld": target.is_held(),
                "isPausedAfter": target.is_paused_after(),
                "isPaused": target.is_paused_soon(),
                "isInitialized": target.is_video_initialized,
                "positionMs": target.arriving_time(),
                "durationMs": target.length_ms,
                "rate": target.params.rate,
                "sharedMs": target.shared_time(target.arriving_time()),
            })
            .to_string())
        });
        match result {
            Ok(answer) => answer,
            Err(error) => failure(error),
        }
    }

    /// The seek step for a slot, in milliseconds, from a `SyncConfig`'s steps
    /// (`SeekConfig` JSON) — the shell's key press mapping.
    pub fn step_for_slot(config_json: String, slot: String) -> String {
        let config: SyncConfig = match parse(&config_json, "the sync config") {
            Ok(config) => config,
            Err(error) => return failure(error),
        };
        let Some(slot) = SeekSlot::parse(&slot) else {
            return failure(format!("`{slot}` is not short, medium or long"));
        };
        json!({ "ok": true, "ms": config.seek_steps.step_ms(slot) }).to_string()
    }
}
