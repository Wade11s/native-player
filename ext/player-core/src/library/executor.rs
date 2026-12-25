//! Turning [`ListEffect`] commands into `PlayerEngine` session calls.
//!
//! The reducers in [`super::navigation`] decide **what** should happen; this
//! module is the only place that says **how** it reaches libmpv, through the
//! engine's existing public surface:
//!
//! | effect | engine calls |
//! | --- | --- |
//! | `LoadPath` | `closeSession` (the cell's previous session), `createSession(uri, options)` — a new file in a cell is a new session, which is the seam the engine has today; the returned id is kept per cell |
//! | `Play` / `Pause` / `Stop` | `play` / `pause` / `stop` |
//! | `SeekZero` | `seekAbsolute(0, exact)` |
//! | `CloseCell` | `closeSession` and forget the cell's mapping |
//! | `Notify` / `ScheduleFailAdvance` / `IgnoreStaleEnd` | no player call: they go back to the caller, which shows the notice and schedules the advance |
//!
//! Nothing here blocks the caller for long: `createSession` is the engine's
//! own command path (a `loadfile` issued under the session's lock, started
//! paused, played when it says so), and `closeSession` uses the engine's
//! bounded background teardown. No mpv call is made on the render or JS
//! thread.
//!
//! The cell → session map lives in a `static` because an nshm module method
//! is a static function: the engine already owns one map of its own, and this
//! one only remembers which session a grid cell was given (a cell is a UI
//! identity, a session an engine one).

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

use super::navigation::ListEffect;

/// The session calls a cell's effects need. A test drives a fake; the app
/// drives [`EngineGateway`].
pub trait SessionGateway {
    /// Load `uri` in the cell, replacing whatever it played.
    fn load(&mut self, cell_id: &str, uri: &str) -> Result<(), String>;
    /// Close the cell's session, if it has one.
    fn close(&mut self, cell_id: &str) -> Result<(), String>;
    /// Start (or resume) the cell.
    fn play(&mut self, cell_id: &str) -> Result<(), String>;
    /// Pause the cell.
    fn pause(&mut self, cell_id: &str) -> Result<(), String>;
    /// Stop the cell, keeping its file loaded.
    fn stop(&mut self, cell_id: &str) -> Result<(), String>;
    /// Seek the cell to the start.
    fn seek_zero(&mut self, cell_id: &str) -> Result<(), String>;
}

/// What executing one effect did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EffectOutcome {
    /// Whether the engine was asked to do anything.
    pub applied: bool,
    /// A notice for the UI, when the effect is one.
    pub notice: Option<crate::library::navigation::ListEffect>,
    /// How long to wait before advancing, when the effect schedules one.
    pub schedule_after_ms: Option<u64>,
    /// The engine's error, when a call failed (reported, never fatal: the
    /// cell keeps its list and the user sees the error).
    pub error: Option<String>,
}

/// Map one effect onto the engine. The caller shows `notice`s and schedules
/// `schedule_after_ms`.
pub fn execute(gateway: &mut dyn SessionGateway, effect: &ListEffect) -> EffectOutcome {
    use ListEffect::*;

    let cell_id = match effect {
        LoadPath { cell_id, .. }
        | Play { cell_id }
        | Pause { cell_id }
        | Stop { cell_id }
        | SeekZero { cell_id }
        | CloseCell { cell_id }
        | Notify { cell_id, .. }
        | ScheduleFailAdvance { cell_id, .. }
        | IgnoreStaleEnd { cell_id } => cell_id,
    };

    let result = match effect {
        LoadPath { uri, .. } => {
            // A new file in a cell is a new session: the engine has no
            // load-into-an-existing-session command, and a session's
            // render target is bound by the cell after the load.
            let _ = gateway.close(cell_id);
            gateway.load(cell_id, uri)
        }
        Play { .. } => gateway.play(cell_id),
        Pause { .. } => gateway.pause(cell_id),
        Stop { .. } => gateway.stop(cell_id),
        SeekZero { .. } => gateway.seek_zero(cell_id),
        CloseCell { .. } => gateway.close(cell_id),
        Notify { .. } => {
            return EffectOutcome {
                applied: false,
                notice: Some(effect.clone()),
                schedule_after_ms: None,
                error: None,
            };
        }
        ScheduleFailAdvance { after_ms, .. } => {
            return EffectOutcome {
                applied: false,
                notice: None,
                schedule_after_ms: Some(*after_ms),
                error: None,
            };
        }
        IgnoreStaleEnd { .. } => {
            return EffectOutcome {
                applied: false,
                notice: None,
                schedule_after_ms: None,
                error: None,
            };
        }
    };

    match result {
        Ok(()) => EffectOutcome {
            applied: true,
            notice: None,
            schedule_after_ms: None,
            error: None,
        },
        Err(error) => EffectOutcome {
            applied: false,
            notice: None,
            schedule_after_ms: None,
            error: Some(error),
        },
    }
}

/// Execute a whole batch in order, stopping at the first failure (a cell that
/// cannot load must not be asked to play).
pub fn execute_all(gateway: &mut dyn SessionGateway, effects: &[ListEffect]) -> Vec<EffectOutcome> {
    let mut outcomes = Vec::with_capacity(effects.len());

    for effect in effects {
        let outcome = execute(gateway, effect);
        let failed = outcome.error.is_some();
        outcomes.push(outcome);

        if failed {
            break;
        }
    }

    outcomes
}

/// The cell → engine session map, for the module's static methods.
fn sessions() -> &'static Mutex<HashMap<String, String>> {
    static SESSIONS: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

/// The real gateway: `PlayerEngine`'s existing commands, one session per
/// cell.
#[derive(Debug, Default)]
pub struct EngineGateway;

impl EngineGateway {
    /// The engine session a cell plays through, if it has one.
    pub fn session_of(cell_id: &str) -> Option<String> {
        locked(sessions()).get(cell_id).cloned()
    }
}

impl SessionGateway for EngineGateway {
    fn load(&mut self, cell_id: &str, uri: &str) -> Result<(), String> {
        let id = crate::engine::bridge::PlayerEngine::create_session(uri.to_owned(), None)?;
        locked(sessions()).insert(cell_id.to_owned(), id);
        Ok(())
    }

    fn close(&mut self, cell_id: &str) -> Result<(), String> {
        let Some(id) = locked(sessions()).remove(cell_id) else {
            return Ok(());
        };
        crate::engine::bridge::PlayerEngine::close_session(id)
    }

    fn play(&mut self, cell_id: &str) -> Result<(), String> {
        let id = EngineGateway::session_of(cell_id)
            .ok_or_else(|| format!("cell {cell_id} has no session"))?;
        crate::engine::bridge::PlayerEngine::play(id)
    }

    fn pause(&mut self, cell_id: &str) -> Result<(), String> {
        let id = EngineGateway::session_of(cell_id)
            .ok_or_else(|| format!("cell {cell_id} has no session"))?;
        crate::engine::bridge::PlayerEngine::pause(id)
    }

    fn stop(&mut self, cell_id: &str) -> Result<(), String> {
        let id = EngineGateway::session_of(cell_id)
            .ok_or_else(|| format!("cell {cell_id} has no session"))?;
        crate::engine::bridge::PlayerEngine::stop(id)
    }

    fn seek_zero(&mut self, cell_id: &str) -> Result<(), String> {
        let id = EngineGateway::session_of(cell_id)
            .ok_or_else(|| format!("cell {cell_id} has no session"))?;
        crate::engine::bridge::PlayerEngine::seek_absolute(id, 0, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A gateway that only records, so the mapping is proven without mpv.
    #[derive(Default)]
    struct Recorder {
        calls: Vec<String>,
        sessions: HashMap<String, String>,
    }

    impl SessionGateway for Recorder {
        fn load(&mut self, cell_id: &str, uri: &str) -> Result<(), String> {
            self.calls.push(format!("load {cell_id} {uri}"));
            self.sessions
                .insert(cell_id.to_owned(), format!("session-{cell_id}"));
            Ok(())
        }
        fn close(&mut self, cell_id: &str) -> Result<(), String> {
            self.calls.push(format!("close {cell_id}"));
            self.sessions.remove(cell_id);
            Ok(())
        }
        fn play(&mut self, cell_id: &str) -> Result<(), String> {
            self.calls.push(format!("play {cell_id}"));
            Ok(())
        }
        fn pause(&mut self, cell_id: &str) -> Result<(), String> {
            self.calls.push(format!("pause {cell_id}"));
            Ok(())
        }
        fn stop(&mut self, cell_id: &str) -> Result<(), String> {
            self.calls.push(format!("stop {cell_id}"));
            Ok(())
        }
        fn seek_zero(&mut self, cell_id: &str) -> Result<(), String> {
            self.calls.push(format!("seek0 {cell_id}"));
            Ok(())
        }
    }

    fn cell() -> String {
        "cell-1".to_owned()
    }

    #[test]
    fn every_engine_effect_maps_onto_a_call() {
        let mut gateway = Recorder::default();

        let cases: Vec<(ListEffect, &str)> = vec![
            (
                ListEffect::LoadPath {
                    cell_id: cell(),
                    uri: "/v/a.mp4".to_owned(),
                    start_index: 0,
                    is_list_item: true,
                },
                "load cell-1 /v/a.mp4",
            ),
            (ListEffect::Play { cell_id: cell() }, "play cell-1"),
            (ListEffect::Pause { cell_id: cell() }, "pause cell-1"),
            (ListEffect::Stop { cell_id: cell() }, "stop cell-1"),
            (ListEffect::SeekZero { cell_id: cell() }, "seek0 cell-1"),
            (ListEffect::CloseCell { cell_id: cell() }, "close cell-1"),
        ];

        for (effect, expected) in cases {
            let outcome = execute(&mut gateway, &effect);
            assert!(outcome.applied, "{effect:?}");
            assert!(
                gateway.calls.iter().any(|call| call == expected),
                "{effect:?} did not call {expected}: {:?}",
                gateway.calls
            );
        }
    }

    #[test]
    fn a_load_replaces_the_cells_previous_session() {
        let mut gateway = Recorder::default();
        gateway.load("cell-1", "/v/a.mp4").expect("first load");
        gateway.calls.clear();

        execute(
            &mut gateway,
            &ListEffect::LoadPath {
                cell_id: cell(),
                uri: "/v/b.mp4".to_owned(),
                start_index: 1,
                is_list_item: false,
            },
        );

        assert_eq!(
            gateway.calls,
            vec!["close cell-1".to_owned(), "load cell-1 /v/b.mp4".to_owned()],
            "the old session is closed before the new one loads"
        );
    }

    #[test]
    fn notices_and_schedules_go_back_to_the_caller() {
        let mut gateway = Recorder::default();

        let notice = ListEffect::Notify {
            cell_id: cell(),
            severity: "warning".to_owned(),
            code: "no-next-file".to_owned(),
            message: "No other files to play here".to_owned(),
        };
        let outcome = execute(&mut gateway, &notice);
        assert!(!outcome.applied);
        assert_eq!(outcome.notice, Some(notice));

        let schedule = ListEffect::ScheduleFailAdvance {
            cell_id: cell(),
            after_ms: 2000,
        };
        let outcome = execute(&mut gateway, &schedule);
        assert_eq!(outcome.schedule_after_ms, Some(2000));

        let stale = ListEffect::IgnoreStaleEnd { cell_id: cell() };
        let outcome = execute(&mut gateway, &stale);
        assert!(!outcome.applied);
        assert!(outcome.notice.is_none());
        assert!(gateway.calls.is_empty(), "no player call for UI effects");
    }

    #[test]
    fn a_failed_call_stops_the_batch_and_is_reported() {
        struct Failing;
        impl SessionGateway for Failing {
            fn load(&mut self, _: &str, _: &str) -> Result<(), String> {
                Err("no libmpv".to_owned())
            }
            fn close(&mut self, _: &str) -> Result<(), String> {
                Ok(())
            }
            fn play(&mut self, _: &str) -> Result<(), String> {
                panic!("play must not be asked after a failed load")
            }
            fn pause(&mut self, _: &str) -> Result<(), String> {
                Ok(())
            }
            fn stop(&mut self, _: &str) -> Result<(), String> {
                Ok(())
            }
            fn seek_zero(&mut self, _: &str) -> Result<(), String> {
                Ok(())
            }
        }

        let outcomes = execute_all(
            &mut Failing,
            &[
                ListEffect::LoadPath {
                    cell_id: cell(),
                    uri: "/v/a.mp4".to_owned(),
                    start_index: 0,
                    is_list_item: false,
                },
                ListEffect::Play { cell_id: cell() },
            ],
        );

        assert_eq!(outcomes.len(), 1);
        assert_eq!(outcomes[0].error.as_deref(), Some("no libmpv"));
    }
}
