//! The two seams between the pure session logic and the world: the host that
//! performs system and player side effects, and the remote command the system
//! sends back.
//!
//! The host is one trait on purpose. Upstream's `MediaSessionManager` calls the
//! player (`trigger`, `forget_minimize_pause`, `activate_window`) and the system
//! (`setEnabled_`, `setNowPlayingInfo_`, `setPlaybackState_`) in one
//! interleaved order — `run_media_key` triggers, then forgets, then refreshes,
//! and the refresh is what talks to the system. Splitting that into two ports
//! would let a caller reorder the trace; one sink records it exactly as
//! upstream does, which is what the oracle replay compares.
//!
//! The real macOS host is [`super::macos`] (compiled only for macOS and only
//! constructed by the explicit production path); the recording host the tests
//! use is [`super::testing::RecordingHost`]. No test ever constructs the real
//! one: creating it mutates the user's Now Playing center and takes their media
//! keys away from every other app.

use std::collections::BTreeMap;

use crate::media_session::model::{NowPlayingInfo, media_key_for_command};

/// A command the system can send, or that the shell can drive directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RemoteCommand {
    /// The play/pause key (`togglePlayPauseCommand`).
    TogglePlayPause,
    /// `playCommand`.
    Play,
    /// `pauseCommand`.
    Pause,
    /// `stopCommand`.
    Stop,
    /// `nextTrackCommand`.
    NextTrack,
    /// `previousTrackCommand`.
    PreviousTrack,
    /// `changePlaybackPositionCommand`, carrying `positionTime`.
    ChangePlaybackPosition,
}

impl RemoteCommand {
    /// The MediaPlayer selector this command's object is read with
    /// (`MPRemoteCommandCenter`'s property names).
    #[must_use]
    pub fn method_name(self) -> &'static str {
        match self {
            Self::TogglePlayPause => "togglePlayPauseCommand",
            Self::Play => "playCommand",
            Self::Pause => "pauseCommand",
            Self::Stop => "stopCommand",
            Self::NextTrack => "nextTrackCommand",
            Self::PreviousTrack => "previousTrackCommand",
            Self::ChangePlaybackPosition => "changePlaybackPositionCommand",
        }
    }

    /// The media key this command stands for, `None` for the scrub command.
    #[must_use]
    pub fn media_key(self) -> Option<&'static str> {
        media_key_for_command(self.method_name())
    }

    /// The command a method name names (the bridge and the tests speak method
    /// names, the framework speaks selectors).
    #[must_use]
    pub fn from_method_name(method: &str) -> Option<Self> {
        Some(match method {
            "togglePlayPauseCommand" => Self::TogglePlayPause,
            "playCommand" => Self::Play,
            "pauseCommand" => Self::Pause,
            "stopCommand" => Self::Stop,
            "nextTrackCommand" => Self::NextTrack,
            "previousTrackCommand" => Self::PreviousTrack,
            "changePlaybackPositionCommand" => Self::ChangePlaybackPosition,
            _ => return None,
        })
    }
}

/// A command arriving from the system: what the macOS remote-command handler
/// block forwards through its channel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IncomingRemoteEvent {
    /// Which button was pressed.
    pub command: RemoteCommand,
    /// The scrubber's target, seconds (`MPChangePlaybackPositionCommandEvent`'s
    /// `positionTime`), for [`RemoteCommand::ChangePlaybackPosition`] only.
    pub position_time_seconds: Option<f64>,
}

impl IncomingRemoteEvent {
    /// A button press without a payload.
    #[must_use]
    pub fn press(command: RemoteCommand) -> Self {
        Self {
            command,
            position_time_seconds: None,
        }
    }

    /// A scrubber move, in seconds from the start.
    #[must_use]
    pub fn scrub(position_time_seconds: f64) -> Self {
        Self {
            command: RemoteCommand::ChangePlaybackPosition,
            position_time_seconds: Some(position_time_seconds),
        }
    }
}

/// A side effect the shell must apply to the player. The system side is
/// performed by the host itself (it owns the ObjC objects); the player side is
/// queued and drained by the shell, because the player lives in the engine and
/// must not be touched from a system callback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaEffect {
    /// Run this action id through the action registry (`trigger(action_id)`).
    TriggerAction {
        /// The NativePlayer action id.
        action_id: String,
    },
    /// A media key acted while the window was away: undo the pause the app
    /// applied when it went away (`forget_minimize_pause`).
    ForgetMinimizePause,
    /// Bring the window back (`activate_window`).
    ActivateWindow,
    /// Seek a cell to an absolute position (`PlayerEngine.seekAbsolute`).
    SeekAbsolute {
        /// The cell to seek.
        cell_id: String,
        /// Where, in milliseconds from the start.
        position_ms: i64,
    },
}

/// Everything the session needs the outside world to do, in the order it must
/// happen.
pub trait MediaSessionHost {
    /// Upstream called `make_media_session(self)` here; a recording host marks
    /// the request, the production one does nothing (the session object is
    /// [`super::core::NowPlayingSession`], which lives in Rust).
    fn make_session_requested(&mut self);

    /// Create the platform session's system side. Answers `false` where there is
    /// none to be had (upstream's `make_media_session` returning `None`): the
    /// manager then keeps no session, starts no timer and shows nothing.
    fn create_session(&mut self) -> bool;

    /// Turn one media command off without ever targeting it.
    fn disable_unused_command(&mut self, command: &str);

    /// Register the session's handler block on a media command, keeping the
    /// returned target token so it can be removed on teardown. Never called
    /// twice for one command in a session.
    fn add_command_target(&mut self, command: &str);

    /// Remove a command's handler block using its retained token.
    fn remove_command_target(&mut self, command: &str);

    /// Enable or disable a command's button.
    fn set_command_enabled(&mut self, command: &str, enabled: bool);

    /// Set (or clear) the Now Playing dictionary.
    fn set_now_playing_info(&mut self, info: Option<NowPlayingInfo>);

    /// Set `MPNowPlayingInfoCenter.playbackState`.
    fn set_playback_state(&mut self, state: i64);

    /// Start the session's refresh timer. The shell runs the 1 Hz pump (see
    /// [`MediaSessionHost::timer_active`]); this records the intent.
    fn start_timer(&mut self, interval_ms: u64);

    /// Stop the refresh timer.
    fn stop_timer(&mut self);

    /// Upstream's `self._session.deleteLater()`.
    fn session_delete_later(&mut self);

    /// Run a NativePlayer action (`actions_manager.trigger`).
    fn trigger_action(&mut self, action_id: &str);

    /// `commands.forget_minimize_pause()`.
    fn forget_minimize_pause(&mut self);

    /// `commands.activate_window()`.
    fn activate_window(&mut self);

    /// Seek a cell (`PlayerEngine.seekAbsolute`).
    fn seek_absolute(&mut self, cell_id: &str, position_ms: i64);
}

/// The system calls a recording host remembers, so `snapshot` can answer what
/// the system was last told (and a test can count targets and unused commands).
///
/// This is bookkeeping shared by the two hosts: the recording one keeps every
/// event as JSON for the oracle replay, the production bridge keeps these same
/// fields as its observable state.
#[derive(Debug, Clone, Default)]
pub struct SystemState {
    /// Whether a session was created by the platform.
    pub session_created: bool,
    /// The command handlers currently registered, by command method name.
    pub active_targets: BTreeMap<String, ()>,
    /// The commands currently enabled, by method name.
    pub enabled_commands: BTreeMap<String, bool>,
    /// The last dictionary set, `None` after a release.
    pub last_info: Option<NowPlayingInfo>,
    /// The last playback state set.
    pub last_playback_state: Option<i64>,
    /// Whether the refresh timer is running, and at what interval.
    pub timer_active: bool,
    /// The refresh interval the timer was started with.
    pub timer_interval_ms: u64,
}

impl SystemState {
    /// How many media-key command targets are registered.
    #[must_use]
    pub fn active_target_count(&self) -> usize {
        self.active_targets.len()
    }

    /// How many of `unused` are enabled right now (must always be zero: a
    /// command without a target that is enabled shows a dead button).
    #[must_use]
    pub fn enabled_unused_count(&self, unused: &[&str]) -> usize {
        unused
            .iter()
            .filter(|command| self.enabled_commands.get(**command).copied().unwrap_or(false))
            .count()
    }
}
