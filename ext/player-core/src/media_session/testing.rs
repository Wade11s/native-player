//! Test support: a [`RecordingHost`] that records every system and player call
//! the session makes, in order, as the JSON the golden oracle speaks.
//!
//! It is `pub` (and `#[doc(hidden)]`) because the integration tests in
//! `tests/media_session_*.rs` are separate crates and cannot see `#[cfg(test)]`
//! items — while still being pure Rust: it never touches the Objective-C
//! runtime, `MPNowPlayingInfoCenter`, `MPRemoteCommandCenter`, a file or a
//! player. That is deliberate: constructing the real macOS adapter in a test
//! would take the user's media keys away from every other app and put a fake
//! song in their Control Center (ADR 0018).
//!
//! What it models faithfully:
//!
//! - **Target tokens**: `add_command_target` mints one and keeps it; a
//!   `remove_command_target` that has no token (or a second removal) panics, so
//!   a leak or a double release shows up as a failing test, not a silent
//!   difference. The oracle's random token strings are therefore compared by
//!   their pairing, and the events here carry no token value.
//! - **Enablement**: every `set_command_enabled` is recorded, and the system
//!   state keeps the current value so the "unused commands are never enabled"
//!   invariant can be asserted after every step.
//! - **The player**: a triggered action can change playback. Upstream's `ctx`
//!   is live, so the fake shares its `unpaused` flag with whoever drives the
//!   context (`set_trigger_behaviour`), and the refresh that follows a media key
//!   sees the state the action produced.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use serde_json::{Value, json};

use crate::media_session::model::{CellMediaInfo, ContextData, MediaKeyActionMap, NowPlayingInfo};
use crate::media_session::ports::{MediaEffect, MediaSessionHost, SystemState};
use crate::media_session::model::MediaSessionContext;

/// One recorded call, in the shape the oracle writes.
#[derive(Debug, Clone, PartialEq)]
pub struct TraceEvent {
    /// The event's name (`cmdEnabled`, `addTarget`, `info`, …).
    pub ev: String,
    /// The command method name, for command events.
    pub cmd: Option<String>,
    /// The event's payload, for `info`/`playbackState`.
    pub value: Option<Value>,
    /// The action id, for `trigger`.
    pub action: Option<String>,
}

impl TraceEvent {
    fn marker(ev: &str) -> Self {
        Self {
            ev: ev.to_owned(),
            cmd: None,
            value: None,
            action: None,
        }
    }

    fn command(ev: &str, cmd: &str) -> Self {
        Self {
            ev: ev.to_owned(),
            cmd: Some(cmd.to_owned()),
            value: None,
            action: None,
        }
    }

    fn command_value(ev: &str, cmd: &str, value: Value) -> Self {
        Self {
            ev: ev.to_owned(),
            cmd: Some(cmd.to_owned()),
            value: Some(value),
            action: None,
        }
    }

    fn value(ev: &str, value: Value) -> Self {
        Self {
            ev: ev.to_owned(),
            cmd: None,
            value: Some(value),
            action: None,
        }
    }

    fn action(action_id: &str) -> Self {
        Self {
            ev: "trigger".to_owned(),
            cmd: None,
            value: None,
            action: Some(action_id.to_owned()),
        }
    }

    /// The event as the oracle records it (no token: the recording host pairs
    /// tokens instead, see the module docs).
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut object = serde_json::Map::new();
        object.insert("ev".to_owned(), Value::String(self.ev.clone()));
        if let Some(cmd) = &self.cmd {
            object.insert("cmd".to_owned(), Value::String(cmd.clone()));
        }
        if let Some(value) = &self.value {
            object.insert("value".to_owned(), value.clone());
        }
        if let Some(action) = &self.action {
            object.insert("action".to_owned(), Value::String(action.clone()));
        }
        Value::Object(object)
    }
}

/// What a triggered action does to the fake player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerBehaviour {
    /// Flip the playing flag (`Play / Pause`).
    TogglePause,
    /// Play.
    Play,
    /// Pause.
    Pause,
}

/// The recording host: a [`MediaSessionHost`] that keeps every call.
///
/// `system` is the observable system state a real adapter would produce; the
/// oracle replay reads it for the per-step snapshot.
#[derive(Debug)]
pub struct RecordingHost {
    /// Every call, in order.
    pub events: Vec<TraceEvent>,
    /// The player effects the shell would apply.
    pub effects: Vec<MediaEffect>,
    /// The system state the calls produced.
    pub system: SystemState,
    /// Whether `create_session` may offer a session (the fake framework's
    /// availability: `make_media_session` returning `None` in the oracle).
    pub session_available: bool,
    /// The action behaviours this fake player applies, by action id.
    pub trigger_behaviour: BTreeMap<String, TriggerBehaviour>,
    /// The fake player's playing flag, shared with the caller's context.
    pub unpaused: Option<Rc<Cell<bool>>>,
    tokens: BTreeMap<String, u64>,
    next_token: u64,
    session_requests: u32,
}

impl Default for RecordingHost {
    fn default() -> Self {
        Self {
            events: Vec::new(),
            effects: Vec::new(),
            system: SystemState::default(),
            session_available: true,
            trigger_behaviour: BTreeMap::new(),
            unpaused: None,
            tokens: BTreeMap::new(),
            next_token: 1,
            session_requests: 0,
        }
    }
}

impl RecordingHost {
    /// A host with a session available.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Let a triggered action change the `unpaused` flag the context reads,
    /// as upstream's synchronous player controller does.
    pub fn set_player(&mut self, unpaused: Rc<Cell<bool>>, behaviour: BTreeMap<String, TriggerBehaviour>) {
        self.unpaused = Some(unpaused);
        self.trigger_behaviour = behaviour;
    }

    /// How many times the factory was asked for a session
    /// (`makeSessionRequested`).
    #[must_use]
    pub fn requests(&self) -> u32 {
        self.session_requests
    }

    /// A command's current enablement, if it was ever set.
    #[must_use]
    pub fn enabled(&self, command: &str) -> Option<bool> {
        self.system.enabled_commands.get(command).copied()
    }

    /// Record the fake timer's own fire marker (the oracle's `timerFire`): the
    /// test harness fires the timer, this host does not own one.
    pub fn record_timer_fire(&mut self) {
        self.events.push(TraceEvent::marker("timerFire"));
    }

    /// The events recorded so far as oracle JSON.
    #[must_use]
    pub fn events_json(&self) -> Vec<Value> {
        self.events.iter().map(TraceEvent::to_json).collect()
    }

    /// Give an action's player effect a chance to change playback.
    fn apply_trigger(&mut self, action_id: &str) {
        let Some(behaviour) = self.trigger_behaviour.get(action_id).copied() else {
            return;
        };
        let Some(unpaused) = &self.unpaused else {
            return;
        };
        match behaviour {
            TriggerBehaviour::TogglePause => unpaused.set(!unpaused.get()),
            TriggerBehaviour::Play => unpaused.set(true),
            TriggerBehaviour::Pause => unpaused.set(false),
        }
    }
}

impl MediaSessionHost for RecordingHost {
    fn make_session_requested(&mut self) {
        self.session_requests += 1;
        self.events.push(TraceEvent::marker("makeSessionRequested"));
    }

    fn create_session(&mut self) -> bool {
        if !self.session_available {
            return false;
        }
        self.system.session_created = true;
        self.events.push(TraceEvent::marker("makeSession"));
        true
    }

    fn disable_unused_command(&mut self, command: &str) {
        self.system
            .enabled_commands
            .insert(command.to_owned(), false);
        self.events
            .push(TraceEvent::command_value("cmdEnabled", command, json!(false)));
    }

    fn add_command_target(&mut self, command: &str) {
        assert!(
            !self.tokens.contains_key(command),
            "a session registered a second target on {command}: handlers would stack"
        );
        let token = self.next_token;
        self.next_token += 1;
        self.tokens.insert(command.to_owned(), token);
        self.system.active_targets.insert(command.to_owned(), ());
        self.events.push(TraceEvent::command("addTarget", command));
    }

    fn remove_command_target(&mut self, command: &str) {
        let token = self.tokens.remove(command).unwrap_or_else(|| {
            panic!("removed the target of {command} without a token: it was never added or was already removed")
        });
        assert!(token > 0);
        self.system.active_targets.remove(command);
        self.events.push(TraceEvent::command("removeTarget", command));
    }

    fn set_command_enabled(&mut self, command: &str, enabled: bool) {
        self.system
            .enabled_commands
            .insert(command.to_owned(), enabled);
        self.events
            .push(TraceEvent::command_value("cmdEnabled", command, json!(enabled)));
    }

    fn set_now_playing_info(&mut self, info: Option<NowPlayingInfo>) {
        let value = match &info {
            None => Value::Null,
            Some(info) => info.parity_value(),
        };
        self.system.last_info = info;
        self.events.push(TraceEvent::value("info", value));
    }

    fn set_playback_state(&mut self, state: i64) {
        self.system.last_playback_state = Some(state);
        self.events.push(TraceEvent::value("playbackState", json!(state)));
    }

    fn start_timer(&mut self, interval_ms: u64) {
        self.system.timer_active = true;
        self.system.timer_interval_ms = interval_ms;
        self.events.push(TraceEvent::marker("timerStart"));
    }

    fn stop_timer(&mut self) {
        self.system.timer_active = false;
        self.events.push(TraceEvent::marker("timerStop"));
    }

    fn session_delete_later(&mut self) {
        self.events.push(TraceEvent::marker("sessionDeleteLater"));
    }

    fn trigger_action(&mut self, action_id: &str) {
        self.events.push(TraceEvent::action(action_id));
        self.effects.push(MediaEffect::TriggerAction {
            action_id: action_id.to_owned(),
        });
        self.apply_trigger(action_id);
    }

    fn forget_minimize_pause(&mut self) {
        self.events.push(TraceEvent::marker("forgetMinimizePause"));
        self.effects.push(MediaEffect::ForgetMinimizePause);
    }

    fn activate_window(&mut self) {
        self.events.push(TraceEvent::marker("activateWindow"));
        self.effects.push(MediaEffect::ActivateWindow);
    }

    fn seek_absolute(&mut self, cell_id: &str, position_ms: i64) {
        self.events.push(TraceEvent::value(
            "seekAbsolute",
            json!({ "cellId": cell_id, "positionMs": position_ms }),
        ));
        self.effects.push(MediaEffect::SeekAbsolute {
            cell_id: cell_id.to_owned(),
            position_ms,
        });
    }
}

/// A [`ContextData`] whose "anything is playing" answer is shared with the
/// recording host, so a triggered action changes playback *inside* a media-key
/// call, exactly as upstream's synchronous player controller does.
#[derive(Debug, Clone)]
pub struct SharedContext {
    data: ContextData,
    unpaused: Rc<Cell<bool>>,
}

impl SharedContext {
    /// A context over `data` that answers `any_unpaused` from `unpaused`.
    #[must_use]
    pub fn new(data: ContextData, unpaused: Rc<Cell<bool>>) -> Self {
        Self { data, unpaused }
    }

    /// The context's data, for a change between calls (the oracle's `set_ctx`).
    pub fn data_mut(&mut self) -> &mut ContextData {
        &mut self.data
    }

    /// The context's data.
    #[must_use]
    pub fn data(&self) -> &ContextData {
        &self.data
    }

    /// The shared playing flag.
    #[must_use]
    pub fn unpaused_flag(&self) -> Rc<Cell<bool>> {
        self.unpaused.clone()
    }
}

impl MediaSessionContext for SharedContext {
    fn cells(&self) -> &[CellMediaInfo] {
        &self.data.cells
    }

    fn any_unpaused(&self) -> bool {
        self.unpaused.get()
    }

    fn active_cell_id(&self) -> Option<&str> {
        self.data.active_cell_id.as_deref()
    }

    fn is_single_mode(&self) -> bool {
        self.data.is_single_mode
    }

    fn big_cell_id(&self) -> Option<&str> {
        self.data.big_cell_id.as_deref()
    }

    fn media_key_map(&self) -> &MediaKeyActionMap {
        &self.data.media_key_map
    }

    fn is_action_available(&self, action_id: &str) -> bool {
        !self.data.unavailable_actions.contains(action_id)
    }

    fn is_window_away(&self) -> bool {
        self.data.is_window_away
    }

    fn saved_playlist_path(&self) -> Option<&str> {
        self.data.saved_playlist_path.as_deref()
    }
}
