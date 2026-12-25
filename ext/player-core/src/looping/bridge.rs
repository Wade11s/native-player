//! `LoopSeek`, the `#[module]` TSX imports for seeking, frame stepping and
//! A-B loops (issue #16, SPEC §7.5-§7.7).
//!
//! One attached runtime per play session ([`super::session_loop::SessionLoop`]),
//! keyed by the session id Rust created. Attaching is explicit
//! (`LoopSeek.attach(id)`) and detaching is the shell's job when it closes a
//! session (`LoopSeek.detach(id)`), plus `detachAll()` on quit; `count()` is
//! there for the leak test.
//!
//! Every answer is a JSON envelope (`{"ok": true, …}` / `{"ok": false,
//! "error": …}`), never a thrown exception, matching the settings bridge
//! (issue #15): a refused loop set point or an unknown session shows a Toast
//! instead of breaking the cell's UI.
//!
//! What is deliberately **not** here:
//!
//! - the `player/mpv_seek_precision` setting's storage. It is a global setting
//!   upstream (`settings.py:99`) and the settings schema that persists it is
//!   issue #15's file; this module takes the value and keeps it in force, so the
//!   shell reads that key when its settings snapshot has it and otherwise
//!   passes nothing (the default, `exact`, applies).
//! - any signal. Loop state is read on demand by the shell's controller, which
//!   owns the TSX signal; writing a global from the timer's thread would be
//!   unsound (NSH signals are engine-thread only).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use nsh_core::prelude::*;
use serde_json::{json, Value};

use crate::engine::{engine_handle, PlaybackState, SessionSnapshot};

use super::seek_precision::{SeekAim, SeekPrecision};
use super::session_loop::{FrameStepOutcome, LoopSnapshot, ObserveAction, SessionLoop};

/// Every attached runtime, by session id.
fn sessions() -> &'static Mutex<BTreeMap<String, Arc<SessionLoop>>> {
    static SESSIONS: OnceLock<Mutex<BTreeMap<String, Arc<SessionLoop>>>> = OnceLock::new();
    SESSIONS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

/// The seek precision in force (`player/mpv_seek_precision`).
fn precision() -> &'static Mutex<SeekPrecision> {
    static PRECISION: OnceLock<Mutex<SeekPrecision>> = OnceLock::new();
    PRECISION.get_or_init(|| Mutex::new(SeekPrecision::default()))
}

fn lock_sessions() -> MutexGuard<'static, BTreeMap<String, Arc<SessionLoop>>> {
    sessions()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

/// The runtime for `id`, as a clone of the map's handle with the sessions mutex
/// **already released**.
///
/// Every bridge method that may run a synchronous libmpv command goes through
/// this: a command can take as long as mpv takes, and holding the global
/// sessions mutex across it would stall every other session's bridge call (and
/// `observe` in particular). The map only lends the handle, never the command.
fn runtime_of(id: &str) -> Option<Arc<SessionLoop>> {
    lock_sessions().get(id).cloned()
}

fn lock_precision() -> MutexGuard<'static, SeekPrecision> {
    precision()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

/// A failure envelope: never an exception across the bridge.
fn failure(error: impl Into<String>) -> String {
    json!({ "ok": false, "error": error.into() }).to_string()
}

/// The loop as the shell draws it.
fn state_json(state: &LoopSnapshot, precision: SeekPrecision) -> Value {
    json!({
        "loopStartMs": state.loop_start_ms,
        "loopEndMs": state.loop_end_ms,
        "isStartRandom": state.is_start_random,
        "effectiveStartMs": state.effective_start_ms,
        "effectiveEndMs": state.effective_end_ms,
        "durationMs": state.duration_ms,
        "startFraction": state.start_fraction,
        "widthFraction": state.width_fraction,
        "isEndALoop": state.is_end_a_loop,
        "precision": precision.as_str(),
    })
}

/// The loop's state answer for one attached session.
fn state_envelope(id: &str) -> Result<String, String> {
    let sessions = lock_sessions();
    let runtime = sessions
        .get(id)
        .ok_or_else(|| format!("no loop runtime for session {id}"))?;
    let state = runtime.state();
    let precision = runtime.precision();
    Ok(json!({ "ok": true, "loop": state_json(&state, precision) }).to_string())
}

/// The session's snapshot, with the bridge's friendly message.
fn snapshot_of(id: &str) -> Result<SessionSnapshot, String> {
    let session = engine_handle().session(id).map_err(|error| error.to_string())?;
    Ok(session.snapshot())
}

/// One frame-step answer.
fn step_envelope(outcome: &FrameStepOutcome) -> String {
    let command = match &outcome.command {
        None => Value::Null,
        Some(command) => match command.seek_argv() {
            Some(argv) => json!(argv),
            None => json!(["frame-back-step"]),
        },
    };
    json!({
        "ok": true,
        "paused": outcome.paused,
        "sent": outcome.sent,
        "queued": outcome.queued,
        "command": command,
    })
    .to_string()
}

/// Seeking, frame stepping and the A-B loop, for one attached session.
#[module]
pub struct LoopSeek;

#[module]
impl LoopSeek {
    /// Attach a loop runtime to `id` (idempotent) and answer its loop state.
    pub fn attach(id: String) -> String {
        let session = match engine_handle().session(&id) {
            Ok(session) => session,
            Err(error) => return failure(error.to_string()),
        };

        let mut sessions = lock_sessions();
        if !sessions.contains_key(&id) {
            let runtime = match SessionLoop::attach(session) {
                Ok(runtime) => runtime,
                Err(error) => return failure(error),
            };
            runtime.set_precision(*lock_precision());
            sessions.insert(id.clone(), Arc::new(runtime));
        }
        drop(sessions);

        match state_envelope(&id) {
            Ok(answer) => answer,
            Err(error) => failure(error),
        }
    }

    /// Detach the runtime (its timer worker stops before this returns).
    pub fn detach(id: String) -> bool {
        lock_sessions().remove(&id).is_some()
    }

    /// Detach every runtime: the quit path and the leak test.
    pub fn detach_all() -> u32 {
        let mut sessions = lock_sessions();
        let count = u32::try_from(sessions.len()).unwrap_or(u32::MAX);
        sessions.clear();
        count
    }

    /// How many runtimes are attached.
    pub fn count() -> u32 {
        u32::try_from(lock_sessions().len()).unwrap_or(u32::MAX)
    }

    /// The seek precision in force (`player/mpv_seek_precision`).
    pub fn precision() -> String {
        json!({ "ok": true, "precision": lock_precision().as_str() }).to_string()
    }

    /// Set the seek precision: `exact`, `exact_marks` or `fast`.
    ///
    /// Upstream keeps it as one global setting, so every attached runtime picks
    /// the new value up.
    pub fn set_precision(precision: String) -> String {
        let Some(parsed) = SeekPrecision::parse(&precision) else {
            return failure(format!(
                "`{precision}` is not exact, exact_marks or fast"
            ));
        };
        *lock_precision() = parsed;
        for runtime in lock_sessions().values() {
            runtime.set_precision(parsed);
        }
        json!({ "ok": true, "precision": parsed.as_str() }).to_string()
    }

    /// The loop's parameters, effective bounds and highlight fractions.
    pub fn loop_state(id: String) -> String {
        match state_envelope(&id) {
            Ok(answer) => answer,
            Err(error) => failure(error),
        }
    }

    /// `loop.set_start`: the loop starts where the video is now.
    pub fn set_loop_start(id: String) -> String {
        Self::change(id, |runtime| runtime.set_start_here())
    }

    /// `loop.set_end`: the loop ends where the video is now.
    pub fn set_loop_end(id: String) -> String {
        Self::change(id, |runtime| runtime.set_end_here())
    }

    /// `set_start_time`: an explicit loop start in milliseconds.
    pub fn set_loop_start_time(id: String, ms: Option<i64>) -> String {
        Self::change(id, move |runtime| runtime.set_start_time(ms))
    }

    /// `set_end_time`: an explicit loop end in milliseconds.
    pub fn set_loop_end_time(id: String, ms: Option<i64>) -> String {
        Self::change(id, move |runtime| runtime.set_end_time(ms))
    }

    /// `loop.reset`: clear both sides.
    pub fn reset_loop(id: String) -> String {
        Self::change(id, |runtime| runtime.reset())
    }

    /// `loop.set_random`: each pass starts somewhere at random, or not.
    pub fn set_start_random(id: String, is_start_random: bool) -> String {
        Self::change(id, move |runtime| runtime.set_random(is_start_random))
    }

    /// `loop.toggle_random`.
    pub fn toggle_start_random(id: String) -> String {
        Self::change(id, |runtime| runtime.toggle_random())
    }

    /// `_seek_loop_start`: go exactly to where a pass starts.
    pub fn seek_to_loop_start(id: String) -> String {
        let Some(runtime) = runtime_of(&id) else {
            return failure(format!("no loop runtime for session {id}"));
        };
        match runtime.seek_to_loop_start() {
            Ok(target) => json!({ "ok": true, "targetMs": target }).to_string(),
            Err(error) => failure(error),
        }
    }

    /// A precision-aware absolute seek: `aim` is `EXACT`, `MARK`, `HAND`,
    /// `NEXT_FRAME` or `PREVIOUS_FRAME`; `fps` is the track's frame rate when
    /// known (the half-frame offset needs it).
    pub fn seek_absolute_for(
        id: String,
        target_ms: i64,
        aim: Option<String>,
        fps: Option<f64>,
    ) -> String {
        let aim = match aim {
            None => SeekAim::Exact,
            Some(text) => match SeekAim::from_name(&text) {
                Some(aim) => aim,
                None => return failure(format!("`{text}` is not a seek aim")),
            },
        };

        let Some(runtime) = runtime_of(&id) else {
            return failure(format!("no loop runtime for session {id}"));
        };
        match runtime.seek_absolute_for(target_ms, aim, fps) {
            Ok(calls) => json!({
                "ok": true,
                "targetMs": target_ms,
                "aim": aim.name(),
                "halfFrameMs": super::session_loop::half_frame_for(fps),
                "calls": calls.len(),
            })
            .to_string(),
            Err(error) => failure(error),
        }
    }

    /// A manual relative seek: shift by `delta_ms`, going round the loop's
    /// segment when it crosses the end (`seek_shift_ms`).
    pub fn seek_shift(id: String, delta_ms: i64, aim: Option<String>) -> String {
        let aim = match aim {
            None => SeekAim::Hand,
            Some(text) => match SeekAim::from_name(&text) {
                Some(aim) => aim,
                None => return failure(format!("`{text}` is not a seek aim")),
            },
        };

        let Some(runtime) = runtime_of(&id) else {
            return failure(format!("no loop runtime for session {id}"));
        };
        match runtime.seek_shift(delta_ms, aim) {
            Ok((target, end_action)) => json!({
                "ok": true,
                "targetMs": target,
                "aim": aim.name(),
                "endAction": end_action,
            })
            .to_string(),
            Err(error) => failure(error),
        }
    }

    /// One frame-step press: `1` forward, `-1` back.
    ///
    /// While playing the first press only pauses (upstream
    /// `VideoBlock.step_frame`); while paused it sends the player's own step
    /// and queues further presses behind it.
    pub fn frame_step(id: String, direction: i32) -> String {
        if direction == 0 {
            return failure("a frame step needs a direction: 1 or -1");
        }
        let Some(runtime) = runtime_of(&id) else {
            return failure(format!("no loop runtime for session {id}"));
        };
        match runtime.frame_step(direction.signum()) {
            Ok(outcome) => step_envelope(&outcome),
            Err(error) => failure(error),
        }
    }

    /// The shell's landing hook: called when the engine publishes a restarted
    /// playback for this session. The next queued step goes, or the burst is
    /// over.
    pub fn step_landed(id: String) -> String {
        let Some(runtime) = runtime_of(&id) else {
            return failure(format!("no loop runtime for session {id}"));
        };
        match runtime.step_landed() {
            Ok(outcome) => step_envelope(&outcome),
            Err(error) => failure(error),
        }
    }

    /// Drop every queued step (an ordinary seek, a reload, a pause).
    pub fn drop_steps(id: String) -> String {
        let Some(runtime) = runtime_of(&id) else {
            return failure(format!("no loop runtime for session {id}"));
        };
        runtime.drop_steps();
        json!({ "ok": true }).to_string()
    }

    /// The shell's position hook: call it for every progress update of this
    /// session (≤ 5 Hz while playing). It notes the report, jumps back to the
    /// loop's start when the report is past its end, and aims the loop timer at
    /// the mark the next report would miss.
    pub fn observe(id: String) -> String {
        let Some(runtime) = runtime_of(&id) else {
            return failure(format!("no loop runtime for session {id}"));
        };
        // A session the engine already reaped: the shell should detach.
        let snapshot = match snapshot_of(&id) {
            Ok(snapshot) => snapshot,
            Err(error) => return failure(error),
        };
        let outcome = runtime.observe();
        let action = match outcome.action {
            ObserveAction::Armed => "armed",
            ObserveAction::Seeking => "seeking",
            ObserveAction::Paused => "paused",
            ObserveAction::Looped => "looped",
            ObserveAction::Idle => "idle",
        };
        json!({
            "ok": true,
            "action": action,
            "dueMs": outcome.due_ms,
            "jumpTargetMs": outcome.jump_target_ms,
            "positionMs": outcome.position_ms,
            "playing": snapshot.playback == PlaybackState::Playing,
            "loopJumps": runtime.loop_jumps(),
        })
        .to_string()
    }

    /// How many loop jumps the timer made for `id` (a trace and test counter).
    pub fn loop_jumps(id: String) -> String {
        let Some(runtime) = runtime_of(&id) else {
            return failure(format!("no loop runtime for session {id}"));
        };
        json!({ "ok": true, "loopJumps": runtime.loop_jumps() }).to_string()
    }
}

impl LoopSeek {
    /// Apply a loop change, commit it to the session and answer the new state.
    fn change(id: String, change: impl FnOnce(&SessionLoop) -> super::loop_control::LoopEvent) -> String {
        // The sessions mutex is released before the change commits: the commit
        // is a synchronous libmpv property set, and holding the global map
        // across it would stall every other session's bridge call.
        let Some(runtime) = runtime_of(&id) else {
            return failure(format!("no loop runtime for session {id}"));
        };
        let event = change(&runtime);
        if let Err(error) = runtime.commit_to_session() {
            return failure(error);
        }

        let detail = json!({
            "loopStartMs": event.loop_start,
            "loopEndMs": event.loop_end,
            "isStartRandom": event.is_start_random,
            "shareStart": event.share_start,
            "shareEnd": event.share_end,
        });

        match state_envelope(&id) {
            Ok(state) => {
                let mut answer: Value = serde_json::from_str(&state).unwrap_or_else(|_| json!({}));
                if let Value::Object(ref mut map) = answer {
                    map.insert("event".to_owned(), detail);
                }
                answer.to_string()
            }
            Err(error) => failure(error),
        }
    }
}

/// The aim a manually dispatched seek command gets (`_MANUAL_SEEK_AIMS`).
///
/// Exposed for the shell's action adapter: a seek key or the bar is the
/// viewer's own (`HAND`), a typed-in time is a `MARK`, and everything else is
/// exact.
pub fn seek_aim_for_command(command: &str) -> SeekAim {
    SeekAim::for_command_or_exact(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_precision_envelope_round_trips_and_refuses_junk() {
        *lock_precision() = SeekPrecision::default();
        assert!(LoopSeek::precision().contains("\"exact\""));

        let fast: Value = serde_json::from_str(&LoopSeek::set_precision("fast".to_owned())).unwrap();
        assert_eq!(fast["ok"], json!(true));
        assert_eq!(fast["precision"], json!("fast"));
        assert!(LoopSeek::precision().contains("fast"));

        let bad: Value =
            serde_json::from_str(&LoopSeek::set_precision("keyframe".to_owned())).unwrap();
        assert_eq!(bad["ok"], json!(false));
        assert!(
            bad["error"].as_str().unwrap().contains("exact_marks"),
            "{bad}"
        );

        // Back to the upstream default for the rest of the test binary.
        LoopSeek::set_precision("exact".to_owned());
    }

    #[test]
    fn an_unknown_session_is_an_envelope_and_never_a_panic() {
        for answer in [
            LoopSeek::attach("no-such-session".to_owned()),
            LoopSeek::loop_state("no-such-session".to_owned()),
            LoopSeek::frame_step("no-such-session".to_owned(), 1),
            LoopSeek::observe("no-such-session".to_owned()),
        ] {
            let value: Value = serde_json::from_str(&answer).expect("JSON");
            assert_eq!(value["ok"], json!(false));
            assert!(value["error"].as_str().is_some());
        }
    }

    #[test]
    fn the_manual_seek_aims_match_upstream() {
        assert_eq!(seek_aim_for_command("seek_step"), SeekAim::Hand);
        assert_eq!(seek_aim_for_command("seek"), SeekAim::Mark);
        assert_eq!(seek_aim_for_command("loop.reset"), SeekAim::Exact);
    }

    #[test]
    fn a_zero_direction_step_is_refused() {
        let value: Value =
            serde_json::from_str(&LoopSeek::frame_step("x".to_owned(), 0)).unwrap();
        assert_eq!(value["ok"], json!(false));
    }
}
