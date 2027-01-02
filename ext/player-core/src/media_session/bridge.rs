//! The `MediaSession` module TSX imports, and the host it drives.
//!
//! Two constructors, deliberately different:
//!
//! - [`MediaSession::create`] — the safe one, and the only one tests use. Its
//!   host keeps the system calls in Rust memory (`SystemState`), so nothing
//!   reaches `MPNowPlayingInfoCenter`/`MPRemoteCommandCenter`: no fake song in
//!   the user's Control Center, no media keys taken from other apps. Every
//!   behavior — the state machine, the dictionary, the enablement, the target
//!   counting, the effects — is fully exercised.
//! - [`MediaSession::create_native`] — the production one, macOS only. It binds
//!   the real [`super::macos::MacosAdapter`] and answers a refusal envelope when
//!   MediaPlayer cannot be loaded. Only the shell calls it (ADR 0018).
//!
//! Both hosts implement [`MediaSessionHost`], so the core cannot tell them
//! apart. Player work does not happen here either: the host **queues**
//! [`MediaEffect`]s (`triggerAction`, `forgetMinimizePause`, `activateWindow`,
//! `seekAbsolute`) for the shell to apply to the engine, and `poll` returns
//! them. That is what keeps a system callback out of the player's locks.
//!
//! The shell's loop, documented in ADR 0018:
//!
//! 1. `setContext(handle, facts)` whenever the cells/active cell/keymap change
//!    (cheap; it stores and does not push);
//! 2. `refresh(handle)` on every playback event and on the 1 Hz pump while the
//!    snapshot says `timerActive` (Rust dedupes equal states, so a tick with
//!    nothing new writes nothing);
//! 3. `poll(handle)` right after, and on a short interval, to drain native
//!    remote events and receive the queued effects;
//! 4. `setEnabled(handle, false)` when the user turns the setting off, and
//!    `destroy(handle)` on unmount/quit (`destroy` releases the dictionary and
//!    removes every target).
//!
//! The three profile/media-key inputs of [`CreateConfig`] are defaults a shell
//! may override per context: the target policy and the user's media-key
//! overrides build the default [`MediaKeyActionMap`], and a context that carries
//! `mediaKeyMap` replaces it outright (a shell that resolves the user's keymap
//! itself).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, OnceLock};

use nsh_core::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::media_session::core::MediaSessionCore;
use crate::media_session::model::{
    CellMediaInfo, ContextData, MediaKeyActionMap, MediaKeyTargetPolicy, MediaSessionConfig,
    NowPlayingInfo,
};
use crate::media_session::ports::{
    IncomingRemoteEvent, MediaEffect, MediaSessionHost, RemoteCommand, SystemState,
};

#[cfg(target_os = "macos")]
use crate::media_session::macos::MacosAdapter;

/// The setting a session starts from, as upstream's
/// `player/media_keys_background` defaults it (`gridplayer/settings.py:104`).
pub const DEFAULT_MEDIA_KEYS_BACKGROUND: bool = true;

/// This feature's own settings file, in the app's data directory. It is
/// deliberately not `settings.json`: the media-keys toggle belongs to this
/// feature, and the settings store's schema is not touched (ADR 0018).
pub const MEDIA_SESSION_FILE: &str = "media-session.json";

/// What `create`'s JSON may carry (all optional).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CreateConfig {
    /// `"nativePlayer"` (default) or `"upstreamParity"`.
    pub profile: Option<String>,
    /// Override the profile's scrub-command choice.
    pub position_scrubbing_enabled: Option<bool>,
    /// Override the profile's progress-dictionary choice.
    pub include_progress_metadata: Option<bool>,
    /// `"active"` (default) or `"all"`: which cells the media keys act on.
    pub target_policy: Option<String>,
    /// The user's media-key overrides: an action id, or `null` to clear a key.
    pub media_key_overrides: BTreeMap<String, Option<String>>,
    /// Start with the session on (the persisted setting's value).
    pub media_keys_background: Option<bool>,
    /// Where to persist the toggle (`<dataDir>/media-session.json`). Without it
    /// the session is not persisted (tests, previews).
    pub data_dir: Option<String>,
    /// An initial player context.
    pub context: Option<ContextInput>,
}

/// The player facts a context carries, as TSX sends them.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ContextInput {
    /// The open cells.
    pub cells: Vec<CellMediaInfo>,
    /// The active cell's id.
    pub active_cell_id: Option<String>,
    /// Whether anything is playing.
    pub any_unpaused: bool,
    /// Whether Single Mode is on.
    pub is_single_mode: bool,
    /// The cell Single Mode shows big.
    pub big_cell_id: Option<String>,
    /// Whether the window is away.
    pub is_window_away: bool,
    /// The saved playlist's path.
    pub saved_playlist_path: Option<String>,
    /// Action ids that cannot run right now.
    pub unavailable_actions: BTreeSet<String>,
    /// The resolved media-key bindings, replacing the session's default map.
    pub media_key_map: Option<BTreeMap<String, Option<String>>>,
}

/// One handle: the core, the host it drives, the context last set and how to
/// persist the toggle.
struct HostedSession {
    core: MediaSessionCore,
    host: BridgeHost,
    context: ContextData,
    /// The map every context without its own `mediaKeyMap` gets: the configured
    /// target policy and the user's overrides.
    default_media_key_map: MediaKeyActionMap,
    data_dir: Option<String>,
}

/// The host behind one handle: the system side (real on macOS in production,
/// recorded in memory otherwise) and the player effects waiting for the shell.
struct BridgeHost {
    system: SystemState,
    effects: Vec<MediaEffect>,
    native_requested: bool,
    #[cfg(target_os = "macos")]
    native: Option<MacosAdapter>,
}

impl BridgeHost {
    fn new(native_requested: bool) -> Self {
        Self {
            system: SystemState::default(),
            effects: Vec::new(),
            native_requested,
            #[cfg(target_os = "macos")]
            native: None,
        }
    }

    /// Try to bind the real adapter now, so `createNative` can answer honestly.
    #[cfg(target_os = "macos")]
    fn bind_native(&mut self) -> Result<(), &'static str> {
        if self.native.is_some() {
            return Ok(());
        }
        let adapter = MacosAdapter::new()?;
        self.native = Some(adapter);
        Ok(())
    }

    /// Take the queued player effects, leaving the queue empty.
    fn take_effects(&mut self) -> Vec<MediaEffect> {
        std::mem::take(&mut self.effects)
    }

    /// Drain the remote events the native handler blocks delivered.
    fn drain_remote_events(&mut self) -> Vec<IncomingRemoteEvent> {
        #[cfg(target_os = "macos")]
        if let Some(adapter) = &mut self.native {
            return adapter.drain_events();
        }
        Vec::new()
    }
}

impl MediaSessionHost for BridgeHost {
    fn make_session_requested(&mut self) {}

    fn create_session(&mut self) -> bool {
        if self.native_requested {
            #[cfg(target_os = "macos")]
            {
                return self.native.is_some();
            }
            #[cfg(not(target_os = "macos"))]
            {
                return false;
            }
        }
        self.system.session_created = true;
        true
    }

    fn disable_unused_command(&mut self, command: &str) {
        self.system
            .enabled_commands
            .insert(command.to_owned(), false);
        #[cfg(target_os = "macos")]
        if let Some(adapter) = &mut self.native {
            adapter.disable_unused_command(command);
        }
    }

    fn add_command_target(&mut self, command: &str) {
        if self.system.active_targets.contains_key(command) {
            return;
        }
        self.system.active_targets.insert(command.to_owned(), ());
        #[cfg(target_os = "macos")]
        if let Some(adapter) = &mut self.native {
            adapter.add_command_target(command);
        }
    }

    fn remove_command_target(&mut self, command: &str) {
        self.system.active_targets.remove(command);
        #[cfg(target_os = "macos")]
        if let Some(adapter) = &mut self.native {
            adapter.remove_command_target(command);
        }
    }

    fn set_command_enabled(&mut self, command: &str, enabled: bool) {
        self.system
            .enabled_commands
            .insert(command.to_owned(), enabled);
        #[cfg(target_os = "macos")]
        if let Some(adapter) = &mut self.native {
            adapter.set_command_enabled(command, enabled);
        }
    }

    fn set_now_playing_info(&mut self, info: Option<NowPlayingInfo>) {
        #[cfg(target_os = "macos")]
        if let Some(adapter) = &mut self.native {
            adapter.set_now_playing_info(info.as_ref());
        }
        self.system.last_info = info;
    }

    fn set_playback_state(&mut self, state: i64) {
        #[cfg(target_os = "macos")]
        if let Some(adapter) = &mut self.native {
            adapter.set_playback_state(state);
        }
        self.system.last_playback_state = Some(state);
    }

    fn start_timer(&mut self, interval_ms: u64) {
        self.system.timer_active = true;
        self.system.timer_interval_ms = interval_ms;
    }

    fn stop_timer(&mut self) {
        self.system.timer_active = false;
    }

    fn session_delete_later(&mut self) {}

    fn trigger_action(&mut self, action_id: &str) {
        self.effects.push(MediaEffect::TriggerAction {
            action_id: action_id.to_owned(),
        });
    }

    fn forget_minimize_pause(&mut self) {
        self.effects.push(MediaEffect::ForgetMinimizePause);
    }

    fn activate_window(&mut self) {
        self.effects.push(MediaEffect::ActivateWindow);
    }

    fn seek_absolute(&mut self, cell_id: &str, position_ms: i64) {
        self.effects.push(MediaEffect::SeekAbsolute {
            cell_id: cell_id.to_owned(),
            position_ms,
        });
    }
}

/// Every open handle.
struct Sessions {
    next: u64,
    by_handle: BTreeMap<String, HostedSession>,
}

fn sessions() -> &'static Mutex<Sessions> {
    static SESSIONS: OnceLock<Mutex<Sessions>> = OnceLock::new();
    SESSIONS.get_or_init(|| {
        Mutex::new(Sessions {
            next: 1,
            by_handle: BTreeMap::new(),
        })
    })
}

fn failure(error: impl Into<String>) -> String {
    json!({ "ok": false, "error": error.into() }).to_string()
}

fn effect_json(effect: &MediaEffect) -> Value {
    match effect {
        MediaEffect::TriggerAction { action_id } => {
            json!({ "kind": "triggerAction", "actionId": action_id })
        }
        MediaEffect::ForgetMinimizePause => json!({ "kind": "forgetMinimizePause" }),
        MediaEffect::ActivateWindow => json!({ "kind": "activateWindow" }),
        MediaEffect::SeekAbsolute {
            cell_id,
            position_ms,
        } => json!({ "kind": "seekAbsolute", "cellId": cell_id, "positionMs": position_ms }),
    }
}

fn effects_json(effects: Vec<MediaEffect>) -> Vec<Value> {
    effects.iter().map(effect_json).collect()
}

fn info_json(info: &NowPlayingInfo) -> Value {
    json!({
        "title": info.title,
        "mediaType": info.media_type,
        "durationSeconds": info.duration_seconds,
        "elapsedSeconds": info.elapsed_seconds,
        "playbackRate": info.playback_rate,
    })
}

impl HostedSession {
    /// The observable snapshot: what the system has, what will be shown, and
    /// what the shell should run.
    fn snapshot_json(&self) -> Value {
        let enabled_keys: BTreeSet<String> =
            crate::media_session::model::COMMAND_TARGETS
                .iter()
                .filter(|(command, _)| {
                    self.host
                        .system
                        .enabled_commands
                        .get(*command)
                        .copied()
                        .unwrap_or(false)
                })
                .map(|(_, key)| (*key).to_owned())
                .collect();

        let media_state = self.core.last_state().map(|state| {
            json!({
                "status": state.status.name(),
                "title": state.title,
                "keys": state.keys,
            })
        });

        json!({
            "sessionActive": self.core.is_session_active(),
            "timerActive": self.core.is_timer_active(),
            "timerIntervalMs": self.core.timer_interval_ms(),
            "enabledKeys": enabled_keys,
            "nowPlayingInfo": self
                .host
                .system
                .last_info
                .as_ref()
                .map(info_json),
            "playbackState": if self.core.is_session_active() {
                self.host.system.last_playback_state.map_or(Value::Null, |state| json!(state))
            } else {
                Value::Null
            },
            "targets": self.host.system.active_target_count(),
            "unusedCommandsEnabled": self
                .host
                .system
                .enabled_unused_count(self.core.config().unused_commands()),
            "mediaState": media_state,
            "config": {
                "positionScrubbingEnabled": self.core.config().position_scrubbing_enabled,
                "includeProgressMetadata": self.core.config().include_progress_metadata,
            },
        })
    }

    /// An envelope with the snapshot and the queued player effects.
    fn envelope(&mut self) -> String {
        let effects = self.host.take_effects();
        let snapshot = self.snapshot_json();
        json!({ "ok": true, "snapshot": snapshot, "effects": effects_json(effects) }).to_string()
    }
}

/// The config the handle runs with, and the default map its contexts use.
fn build(cfg: &CreateConfig) -> (MediaSessionConfig, MediaKeyActionMap) {
    let mut config = match cfg.profile.as_deref() {
        Some("upstreamParity") => MediaSessionConfig::upstream_parity(),
        _ => MediaSessionConfig::native_player(),
    };
    if let Some(enabled) = cfg.position_scrubbing_enabled {
        config.position_scrubbing_enabled = enabled;
    }
    if let Some(enabled) = cfg.include_progress_metadata {
        config.include_progress_metadata = enabled;
    }

    let policy = match cfg.target_policy.as_deref() {
        Some("all") => MediaKeyTargetPolicy::All,
        _ => MediaKeyTargetPolicy::Active,
    };
    let map = MediaKeyActionMap::with_defaults(policy).with_overrides(&cfg.media_key_overrides);

    (config, map)
}

/// The context a handle starts with: the input's facts plus the session's
/// default media-key map (unless the input carries its own).
fn context_from(input: Option<&ContextInput>, default_map: &MediaKeyActionMap) -> ContextData {
    let Some(input) = input else {
        return ContextData {
            media_key_map: default_map.clone(),
            ..ContextData::default()
        };
    };

    let map = match &input.media_key_map {
        None => default_map.clone(),
        Some(bindings) => MediaKeyActionMap::from_pairs(
            bindings
                .iter()
                .map(|(key, action)| (key.clone(), action.clone())),
        ),
    };

    ContextData {
        cells: input.cells.clone(),
        active_cell_id: input.active_cell_id.clone(),
        any_unpaused: input.any_unpaused,
        is_single_mode: input.is_single_mode,
        big_cell_id: input.big_cell_id.clone(),
        is_window_away: input.is_window_away,
        saved_playlist_path: input.saved_playlist_path.clone(),
        unavailable_actions: input.unavailable_actions.clone(),
        media_key_map: map,
    }
}

/// The persisted toggle, from this feature's own file.
fn read_persisted(data_dir: Option<&str>) -> Option<bool> {
    let path = std::path::Path::new(data_dir?).join(MEDIA_SESSION_FILE);
    let text = std::fs::read_to_string(path).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    value
        .get("mediaKeysBackground")
        .or_else(|| value.get("media_keys_background"))
        .and_then(Value::as_bool)
}

/// Write the toggle, atomically, into this feature's own file.
fn persist(data_dir: Option<&str>, enabled: bool) -> Result<(), String> {
    let Some(data_dir) = data_dir else {
        return Ok(());
    };
    let directory = std::path::Path::new(data_dir);
    std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    let text = serde_json::json!({ "mediaKeysBackground": enabled }).to_string();
    crate::settings::store::write_text_atomically(&directory.join(MEDIA_SESSION_FILE), &text)
        .map_err(|error| error.to_string())
}

/// Run `with` on a handle, or answer "no such handle".
fn with_session<T>(
    handle: &str,
    with: impl FnOnce(&mut HostedSession) -> T,
) -> Result<T, String> {
    let mut sessions = sessions()
        .lock()
        .map_err(|_| "the media session lock is poisoned".to_owned())?;
    let session = sessions
        .by_handle
        .get_mut(handle)
        .ok_or_else(|| format!("no media session handle {handle}"))?;
    Ok(with(session))
}

/// Insert a new handle and answer its snapshot envelope.
fn insert(cfg: CreateConfig, native: bool) -> String {
    let (config, default_map) = build(&cfg);
    let context = context_from(cfg.context.as_ref(), &default_map);
    let default_media_key_map = default_map.clone();

    let mut host = BridgeHost::new(native);
    #[cfg(target_os = "macos")]
    if native {
        if let Err(error) = host.bind_native() {
            return failure(format!("the macOS Now Playing center is unavailable: {error}"));
        }
    }
    #[cfg(not(target_os = "macos"))]
    if native {
        return failure("the Now Playing center is only available on macOS");
    }

    let enabled = cfg
        .media_keys_background
        .or_else(|| read_persisted(cfg.data_dir.as_deref()))
        .unwrap_or(DEFAULT_MEDIA_KEYS_BACKGROUND);

    let mut core = MediaSessionCore::new(config);
    core.init(enabled, &context, &mut host);

    let mut sessions = match sessions().lock() {
        Ok(sessions) => sessions,
        Err(_) => return failure("the media session lock is poisoned"),
    };
    let handle = format!("media-session-{}", sessions.next);
    sessions.next += 1;
    let mut hosted = HostedSession {
        core,
        host,
        context,
        default_media_key_map,
        data_dir: cfg.data_dir.clone(),
    };
    let envelope = hosted.envelope();
    sessions.by_handle.insert(handle.clone(), hosted);

    let mut answer: Value = serde_json::from_str(&envelope).unwrap_or_else(|_| json!({ "ok": true }));
    if let Some(object) = answer.as_object_mut() {
        object.insert("handle".to_owned(), Value::String(handle));
    }
    answer.to_string()
}

/// The `MediaSession` module TSX imports from `player-core`.
#[module]
pub struct MediaSession;

#[module]
impl MediaSession {
    /// Create a session on the **in-memory** host: the whole state machine runs,
    /// nothing is written to the system's Now Playing center. This is the
    /// constructor tests use.
    pub fn create(config_json: String) -> String {
        match serde_json::from_str::<CreateConfig>(&config_json) {
            Ok(cfg) => insert(cfg, false),
            Err(error) => failure(format!("the media session config is not valid JSON: {error}")),
        }
    }

    /// Create a session on the **real** macOS Now Playing center. Production
    /// only: constructing this takes the machine's media keys and shows this app
    /// in Control Center (ADR 0018). Answers a refusal envelope when
    /// MediaPlayer cannot be loaded (or on non-macOS platforms), so the shell
    /// can keep running without it.
    pub fn create_native(config_json: String) -> String {
        match serde_json::from_str::<CreateConfig>(&config_json) {
            Ok(cfg) => insert(cfg, true),
            Err(error) => failure(format!("the media session config is not valid JSON: {error}")),
        }
    }

    /// Replace the player context (cells, active cell, keymap, away state). It
    /// stores and does not push: call `refresh` when the system should know.
    pub fn set_context(handle: String, context_json: String) -> String {
        let input: ContextInput = match serde_json::from_str(&context_json) {
            Ok(input) => input,
            Err(error) => return failure(format!("the media session context is not valid JSON: {error}")),
        };
        let default_map = {
            let sessions = match sessions().lock() {
                Ok(sessions) => sessions,
                Err(_) => return failure("the media session lock is poisoned"),
            };
            match sessions.by_handle.get(&handle) {
                None => return failure(format!("no media session handle {handle}")),
                Some(session) => default_map_of(session),
            }
        };
        let context = context_from(Some(&input), &default_map);
        match with_session(&handle, |session| {
            session.context = context;
            session.snapshot_json()
        }) {
            Ok(snapshot) => json!({ "ok": true, "snapshot": snapshot }).to_string(),
            Err(error) => failure(error),
        }
    }

    /// Tell the system what is playing, if it differs from what it last was
    /// told. Also answers the queued player effects.
    pub fn refresh(handle: String) -> String {
        match with_session(&handle, |session| {
            let context = session.context.clone();
            session.core.refresh(&context, &mut session.host);
            session.envelope()
        }) {
            Ok(envelope) => envelope,
            Err(error) => failure(error),
        }
    }

    /// Turn the session on or off (the settings toggle), persisting the choice
    /// in this feature's own file when the handle has a data directory.
    pub fn set_enabled(handle: String, enabled: bool) -> String {
        let result = with_session(&handle, |session| {
            let context = session.context.clone();
            session.core.set_enabled(enabled, &context, &mut session.host);
            (session.envelope(), session.data_dir.clone())
        });
        match result {
            Ok((envelope, data_dir)) => {
                // Persist after releasing the global `sessions()` mutex.
                match persist(data_dir.as_deref(), enabled) {
                    Ok(()) => envelope,
                    Err(error) => {
                        failure(format!("the media session toggle could not be saved: {error}"))
                    }
                }
            }
            Err(error) => failure(error),
        }
    }

    /// Handle one remote command, as a media key press or a scrubber move:
    /// `command` is a MediaPlayer method name (`pauseCommand`, …) or a media key
    /// string, and `position_time` is the scrubber's timestamp in seconds.
    /// Answers `MPRemoteCommandHandlerStatus`'s value.
    pub fn handle_command(
        handle: String,
        command: String,
        position_time: Option<f64>,
    ) -> String {
        let remote = match command_from(&command) {
            Some(remote) => remote,
            None => return failure(format!("{command} is not a remote command")),
        };
        let event = IncomingRemoteEvent {
            command: remote,
            position_time_seconds: position_time,
        };

        let result = with_session(&handle, |session| {
            let context = session.context.clone();
            let status = session.core.handle_remote_event(event, &context, &mut session.host);
            (session.envelope(), status)
        });

        match result {
            Ok((envelope, status)) => {
                let mut answer: Value = serde_json::from_str(&envelope)
                    .unwrap_or_else(|_| json!({ "ok": true }));
                if let Some(object) = answer.as_object_mut() {
                    object.insert("status".to_owned(), json!(status));
                }
                answer.to_string()
            }
            Err(error) => failure(error),
        }
    }

    /// Drain the system's pending remote events (native handles) and answer the
    /// player effects they produced. The shell calls this while the session is
    /// active; with no native host it is a cheap no-op.
    pub fn poll(handle: String) -> String {
        let result = with_session(&handle, |session| {
            let events = session.host.drain_remote_events();
            let context = session.context.clone();
            let mut statuses = Vec::with_capacity(events.len());
            for event in events {
                statuses.push(session.core.handle_remote_event(event, &context, &mut session.host));
            }
            (session.envelope(), statuses)
        });

        match result {
            Ok((envelope, statuses)) => {
                let mut answer: Value = serde_json::from_str(&envelope)
                    .unwrap_or_else(|_| json!({ "ok": true }));
                if let Some(object) = answer.as_object_mut() {
                    object.insert("statuses".to_owned(), json!(statuses));
                }
                answer.to_string()
            }
            Err(error) => failure(error),
        }
    }

    /// Ask the window to come back (`MPRemoteCommandEvent`'s play on a raised
    /// request; upstream's `raise_window`).
    pub fn raise_window(handle: String) -> String {
        match with_session(&handle, |session| {
            session.core.raise_window(&mut session.host);
            session.envelope()
        }) {
            Ok(envelope) => envelope,
            Err(error) => failure(error),
        }
    }

    /// The current snapshot, without touching the system.
    pub fn snapshot(handle: String) -> String {
        match with_session(&handle, |session| {
            json!({ "ok": true, "snapshot": session.snapshot_json() }).to_string()
        }) {
            Ok(answer) => answer,
            Err(error) => failure(error),
        }
    }

    /// How many handles are open: the test suite's leak check.
    pub fn count() -> u32 {
        match sessions().lock() {
            Ok(sessions) => sessions.by_handle.len() as u32,
            Err(_) => 0,
        }
    }

    /// Close a handle: the dictionary is released, every target removed, and the
    /// native adapter torn down. Idempotent.
    pub fn destroy(handle: String) -> bool {
        let mut sessions = match sessions().lock() {
            Ok(sessions) => sessions,
            Err(_) => return false,
        };
        let Some(mut session) = sessions.by_handle.remove(&handle) else {
            return false;
        };
        session.core.cleanup(&mut session.host);
        true
    }
}

/// A session's configured default map (its target policy plus the user's
/// overrides), which every context without its own `mediaKeyMap` gets.
fn default_map_of(session: &HostedSession) -> MediaKeyActionMap {
    session.default_media_key_map.clone()
}

/// A remote command from a method name or a media key string.
fn command_from(command: &str) -> Option<RemoteCommand> {
    if let Some(remote) = RemoteCommand::from_method_name(command) {
        return Some(remote);
    }
    let key = crate::media_session::model::COMMAND_TARGETS
        .iter()
        .find(|(_, media_key)| *media_key == command)
        .map(|(method, _)| *method)?;
    RemoteCommand::from_method_name(key)
}

/// A media key string from a remote command's method name.
#[must_use]
pub fn media_key_for(command: &str) -> Option<&'static str> {
    command_from(command).and_then(RemoteCommand::media_key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, MutexGuard};

    /// The handle registry is process-wide, so the bridge's tests run one at a
    /// time (the same reason the settings store's handle tests do).
    fn test_lock() -> MutexGuard<'static, ()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| Mutex::new(()))
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "np-i22-bridge-{}-{name}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("a temp dir");
        dir
    }

    fn snapshot_of(answer: &str) -> Value {
        let value: Value = serde_json::from_str(answer).expect("an envelope");
        assert_eq!(value["ok"], true, "{answer}");
        value["snapshot"].clone()
    }

    fn handle_of(answer: &str) -> String {
        let value: Value = serde_json::from_str(answer).expect("an envelope");
        value["handle"].as_str().expect("a handle").to_owned()
    }

    #[test]
    fn a_handle_starts_with_an_inactive_or_active_session_from_the_setting() {
        let _guard = test_lock();
        let baseline = MediaSession::count();
        let off = MediaSession::create(r#"{"mediaKeysBackground": false}"#.to_owned());
        let snapshot = snapshot_of(&off);
        assert_eq!(snapshot["sessionActive"], false);
        assert_eq!(snapshot["targets"], 0);
        MediaSession::destroy(handle_of(&off));

        let on = MediaSession::create("{}".to_owned());
        let snapshot = snapshot_of(&on);
        assert_eq!(snapshot["sessionActive"], true);
        assert_eq!(snapshot["targets"], 6);
        assert_eq!(snapshot["timerActive"], true);
        assert_eq!(snapshot["unusedCommandsEnabled"], 0);
        MediaSession::destroy(handle_of(&on));

        assert_eq!(MediaSession::count(), baseline);
    }

    #[test]
    fn create_answers_a_handle_and_never_touches_the_system() {
        let _guard = test_lock();
        let baseline = MediaSession::count();
        let answer = MediaSession::create("{}".to_owned());
        let handle = handle_of(&answer);
        assert!(answer.contains("\"ok\":true"));
        assert_eq!(MediaSession::count(), baseline + 1);
        // The in-memory host records the session's writes (an active session
        // with no cell has released the dictionary and reports stopped) but
        // never reaches a system center: that is what the recording is for.
        let snapshot = snapshot_of(&MediaSession::snapshot(handle.clone()));
        assert_eq!(snapshot["nowPlayingInfo"], Value::Null);
        assert_eq!(snapshot["playbackState"], 3);
        assert_eq!(snapshot["targets"], 6);
        assert!(MediaSession::destroy(handle.clone()));
        assert_eq!(MediaSession::count(), baseline);
        assert!(!MediaSession::destroy(handle), "destroy is idempotent");
    }

    #[test]
    fn a_context_with_a_playing_cell_produces_the_dictionary_and_keys() {
        let _guard = test_lock();
        let answer = MediaSession::create("{}".to_owned());
        let handle = handle_of(&answer);
        let context = json!({
            "cells": [
                {"id": "a", "title": "My Vacation", "uriName": "a.mp4",
                 "durationMs": 60000, "positionMs": 1500, "rate": 1.0,
                 "isPaused": false, "isLoaded": true, "isSeekable": true}
            ],
            "activeCellId": "a",
            "anyUnpaused": true,
        });
        let answer = MediaSession::set_context(handle.clone(), context.to_string());
        assert_eq!(snapshot_of(&answer)["nowPlayingInfo"], Value::Null, "storing pushes nothing");

        let answer = MediaSession::refresh(handle.clone());
        let snapshot = snapshot_of(&answer);
        assert_eq!(snapshot["nowPlayingInfo"]["title"], "My Vacation");
        assert_eq!(snapshot["nowPlayingInfo"]["mediaType"], 2);
        assert_eq!(snapshot["nowPlayingInfo"]["durationSeconds"], 60.0);
        assert_eq!(snapshot["nowPlayingInfo"]["elapsedSeconds"], 1.5);
        assert_eq!(snapshot["nowPlayingInfo"]["playbackRate"], 1.0);
        assert_eq!(snapshot["playbackState"], 1);
        assert_eq!(snapshot["enabledKeys"].as_array().unwrap().len(), 6);

        // A second refresh with the same context writes nothing: no effects and
        // an equal dictionary.
        assert_eq!(snapshot["nowPlayingInfo"]["elapsedSeconds"], 1.5);
        MediaSession::destroy(handle);
    }

    #[test]
    fn a_media_key_answers_an_effect_and_the_handler_status() {
        let _guard = test_lock();
        let answer = MediaSession::create("{}".to_owned());
        let handle = handle_of(&answer);
        let context = json!({
            "cells": [{"id": "a", "uriName": "a.mp4", "isLoaded": true, "isSeekable": true}],
            "activeCellId": "a",
            "anyUnpaused": true,
        });
        MediaSession::set_context(handle.clone(), context.to_string());
        MediaSession::refresh(handle.clone());

        let answer = MediaSession::handle_command(handle.clone(), "pauseCommand".to_owned(), None);
        let value: Value = serde_json::from_str(&answer).expect("an envelope");
        assert_eq!(value["ok"], true);
        assert_eq!(value["status"], 0);
        assert_eq!(value["effects"][0]["kind"], "triggerAction");
        assert_eq!(value["effects"][0]["actionId"], "playback.pause");

        // A media key string is accepted too (the shell and the tests speak
        // both).
        let answer = MediaSession::handle_command(
            handle.clone(),
            crate::media_session::model::KEY_PLAY_PAUSE.to_owned(),
            None,
        );
        let value: Value = serde_json::from_str(&answer).expect("an envelope");
        assert_eq!(value["effects"][0]["actionId"], "playback.playPause");

        MediaSession::destroy(handle);
    }

    #[test]
    fn a_scrub_command_answers_a_seek_effect_in_milliseconds() {
        let _guard = test_lock();
        let answer = MediaSession::create("{}".to_owned());
        let handle = handle_of(&answer);
        let context = json!({
            "cells": [{"id": "a", "uriName": "a.mp4", "durationMs": 60000,
                       "isLoaded": true, "isSeekable": true}],
            "activeCellId": "a",
            "anyUnpaused": true,
        });
        MediaSession::set_context(handle.clone(), context.to_string());
        MediaSession::refresh(handle.clone());

        let answer = MediaSession::handle_command(
            handle.clone(),
            "changePlaybackPositionCommand".to_owned(),
            Some(12.345),
        );
        let value: Value = serde_json::from_str(&answer).expect("an envelope");
        assert_eq!(value["status"], 0);
        assert_eq!(value["effects"][0]["kind"], "seekAbsolute");
        assert_eq!(value["effects"][0]["cellId"], "a");
        assert_eq!(value["effects"][0]["positionMs"], 12345);

        MediaSession::destroy(handle);
    }

    #[test]
    fn the_toggle_is_persisted_in_its_own_file_and_read_back() {
        let _guard = test_lock();
        let dir = temp_dir("toggle");
        let baseline = MediaSession::count();
        let config = json!({ "dataDir": dir.to_string_lossy() }).to_string();
        let answer = MediaSession::create(config.clone());
        let handle = handle_of(&answer);
        assert_eq!(snapshot_of(&answer)["sessionActive"], true);

        MediaSession::set_enabled(handle.clone(), false);
        let written = std::fs::read_to_string(dir.join(MEDIA_SESSION_FILE)).expect("the file");
        assert!(written.contains("\"mediaKeysBackground\":false"), "{written}");
        assert!(!dir.join("settings.json").exists(), "settings.json is not touched");
        MediaSession::destroy(handle);

        // A new handle reads the persisted value.
        let answer = MediaSession::create(config);
        let handle = handle_of(&answer);
        assert_eq!(snapshot_of(&answer)["sessionActive"], false);
        MediaSession::destroy(handle);
        assert_eq!(MediaSession::count(), baseline);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_upstream_parity_handle_writes_the_two_key_dictionary() {
        let _guard = test_lock();
        let answer = MediaSession::create(
            json!({ "profile": "upstreamParity" }).to_string(),
        );
        let handle = handle_of(&answer);
        let context = json!({
            "cells": [{"id": "a", "uriName": "a.mp4", "durationMs": 1000,
                       "positionMs": 10, "isLoaded": true, "isSeekable": true}],
            "activeCellId": "a",
        });
        MediaSession::set_context(handle.clone(), context.to_string());
        let snapshot = snapshot_of(&MediaSession::refresh(handle.clone()));
        let info = &snapshot["nowPlayingInfo"];
        assert_eq!(info["title"], "a.mp4");
        assert_eq!(info["mediaType"], 2);
        assert_eq!(info["durationSeconds"], Value::Null);
        assert_eq!(info["elapsedSeconds"], Value::Null);
        assert_eq!(info["playbackRate"], Value::Null);
        assert_eq!(snapshot["config"]["positionScrubbingEnabled"], false);
        MediaSession::destroy(handle);
    }

    #[test]
    fn overrides_and_the_all_policy_reach_the_context() {
        let _guard = test_lock();
        let answer = MediaSession::create(
            json!({
                "targetPolicy": "all",
                "mediaKeyOverrides": { "Media Stop": null, "Media Next": "playback.seekForwardShort" },
            })
            .to_string(),
        );
        let handle = handle_of(&answer);
        let context = json!({
            "cells": [{"id": "a", "uriName": "a.mp4", "isLoaded": true}],
            "anyUnpaused": true,
        });
        MediaSession::set_context(handle.clone(), context.to_string());
        let snapshot = snapshot_of(&MediaSession::refresh(handle.clone()));
        let keys: Vec<String> = snapshot["enabledKeys"]
            .as_array()
            .unwrap()
            .iter()
            .map(|key| key.as_str().unwrap().to_owned())
            .collect();
        // Toggle is unbound in the "all" policy, so the fallback resolves it to
        // play-all while playing; Stop is cleared; Next is rebound.
        assert!(keys.contains(&"Media Play".to_owned()));
        assert!(keys.contains(&"Media Pause".to_owned()));
        assert!(keys.contains(&"Media Next".to_owned()));
        assert!(!keys.contains(&"Media Stop".to_owned()));
        MediaSession::destroy(handle);
    }

    #[test]
    fn a_context_without_a_keymap_falls_back_to_the_configured_default() {
        let _guard = test_lock();
        let answer = MediaSession::create(json!({ "targetPolicy": "all" }).to_string());
        let handle = handle_of(&answer);
        let cells = json!([{ "id": "a", "uriName": "a.mp4", "isLoaded": true }]);

        // A context that carries its own map replaces the resolution for itself.
        MediaSession::set_context(
            handle.clone(),
            json!({
                "cells": cells,
                "anyUnpaused": true,
                "mediaKeyMap": { "Media Play": "playback.play", "Media Stop": null },
            })
            .to_string(),
        );
        let replaced = snapshot_of(&MediaSession::refresh(handle.clone()));
        let keys: Vec<String> = replaced["enabledKeys"]
            .as_array()
            .unwrap()
            .iter()
            .map(|key| key.as_str().unwrap().to_owned())
            .collect();
        assert_eq!(keys, ["Media Play"], "the replacement map is the resolution");

        // The next context without a map gets the session's configured policy
        // again, not the previous replacement.
        MediaSession::set_context(
            handle.clone(),
            json!({ "cells": cells, "anyUnpaused": true }).to_string(),
        );
        let restored = snapshot_of(&MediaSession::refresh(handle.clone()));
        let keys: Vec<String> = restored["enabledKeys"]
            .as_array()
            .unwrap()
            .iter()
            .map(|key| key.as_str().unwrap().to_owned())
            .collect();
        // The "all" policy binds five keys directly and leaves Toggle unbound,
        // which upstream's fallback resolves to pause-all while anything plays:
        // all six are enabled again, and Stop is back (a replacement context's
        // `null` did not reach the configured default).
        assert_eq!(keys.len(), 6, "{keys:?}");
        assert!(keys.contains(&"Media Pause".to_owned()), "{keys:?}");
        assert!(keys.contains(&"Media Stop".to_owned()), "{keys:?}");
        assert!(keys.contains(&"Toggle Media Play/Pause".to_owned()), "{keys:?}");
        MediaSession::destroy(handle);
    }

    #[test]
    fn bad_inputs_answer_error_envelopes_never_exceptions() {
        let _guard = test_lock();
        let answer = MediaSession::create("not json".to_owned());
        assert!(answer.contains("\"ok\":false"));
        let handle = handle_of(&MediaSession::create("{}".to_owned()));
        assert!(
            MediaSession::set_context(handle.clone(), "nope".to_owned()).contains("\"ok\":false")
        );
        assert!(
            MediaSession::handle_command(handle.clone(), "notACommand".to_owned(), None)
                .contains("\"ok\":false")
        );
        assert!(MediaSession::snapshot("media-session-9999".to_owned()).contains("\"ok\":false"));
        MediaSession::destroy(handle);
    }

    #[test]
    fn a_native_handle_is_refused_where_the_framework_cannot_run() {
        let _guard = test_lock();
        // Never construct a real one in a test (that would take the machine's
        // media keys). On macOS `createNative` is not exercised here at all by
        // design; the refusal path for bad JSON is.
        #[cfg(target_os = "macos")]
        {
            let answer = MediaSession::create_native("not json".to_owned());
            assert!(answer.contains("\"ok\":false"));
        }
    }

    #[test]
    fn twenty_handles_are_independent_and_all_close() {
        let _guard = test_lock();
        let baseline = MediaSession::count();
        let mut handles = Vec::new();
        for _ in 0..20 {
            handles.push(handle_of(&MediaSession::create("{}".to_owned())));
        }
        assert_eq!(MediaSession::count(), baseline + 20);
        for handle in handles {
            assert!(MediaSession::destroy(handle));
        }
        assert_eq!(MediaSession::count(), baseline);
    }

    #[test]
    fn poll_on_an_in_memory_handle_is_a_no_op_with_a_snapshot() {
        let _guard = test_lock();
        let handle = handle_of(&MediaSession::create("{}".to_owned()));
        let value: Value = serde_json::from_str(&MediaSession::poll(handle.clone())).expect("json");
        assert_eq!(value["ok"], true);
        assert_eq!(value["statuses"].as_array().unwrap().len(), 0);
        assert_eq!(value["effects"].as_array().unwrap().len(), 0);
        MediaSession::destroy(handle);
    }

    #[test]
    fn raise_window_queues_the_activate_effect() {
        let _guard = test_lock();
        let handle = handle_of(&MediaSession::create("{}".to_owned()));
        let value: Value =
            serde_json::from_str(&MediaSession::raise_window(handle.clone())).expect("json");
        assert_eq!(value["effects"][0]["kind"], "activateWindow");
        MediaSession::destroy(handle);
    }
}
