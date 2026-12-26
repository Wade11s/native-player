//! The Now Playing session and the manager that drives it: a line-for-line port
//! of upstream GridPlayer's `NowPlayingSession` and `MediaSessionManager` at
//! commit `0d395209d6a59a98c64019ab0fbe92d147602f83`
//! (`gridplayer/utils/media_session_macos.py:104-168`,
//! `gridplayer/player/managers/media_session.py:22-176`), plus the two
//! deliberate extensions issue #22 asks for.
//!
//! Two objects, as upstream has them:
//!
//! - [`NowPlayingSession`] owns the system side of one session: the commands it
//!   targets, the enablement it sets and the dictionary it writes. It exists
//!   only while a session does.
//! - [`MediaSessionCore`] is the manager: it decides *whether* there is a
//!   session, tells the session what to show, and runs the media keys the
//!   session forwards.
//!
//! Every system call goes through [`MediaSessionHost`], so the whole ordering —
//! which the golden oracle records event by event — is testable with no
//! Objective-C object in sight.
//!
//! Issue #22's extensions, both behind [`MediaSessionConfig`], so the upstream
//! profile stays replayable byte for byte:
//!
//! - **Progress metadata** (`include_progress_metadata`): the dictionary also
//!   carries the target cell's duration, elapsed time and rate, which macOS
//!   needs to draw and interpolate the Control Center widget.
//! - **Position scrubbing** (`position_scrubbing_enabled`): the scrub command is
//!   enabled while a cell can seek and handled by seeking it, instead of being
//!   one of upstream's eight permanently disabled commands.

use std::collections::BTreeSet;

use crate::media_session::model::{
    CHANGE_POSITION_COMMAND, COMMAND_TARGETS, CellMediaInfo, HANDLED, KEY_PAUSE,
    KEY_PLAY, KEY_PLAY_PAUSE, MEDIA_KEYS, MEDIA_TYPE_VIDEO, MediaKeyActionMap, MediaSessionConfig,
    MediaSessionContext, MediaState, NowPlayingInfo, PlaybackStatus, REFRESH_MS, STATE_STOPPED,
    COMMAND_FAILED, NO_SUCH_CONTENT, group_thousands, python_path_stem, scrub_position_ms,
    video_shown_alone,
};
use crate::media_session::ports::{IncomingRemoteEvent, MediaSessionHost};

/// The system side of one Now Playing session: upstream's `NowPlayingSession`.
///
/// Opening it turns the unused commands off, registers one handler block per
/// media command and releases the dictionary, exactly as upstream's
/// `__init__` does; closing it releases the dictionary, turns the commands off
/// and removes every target it added. Closing twice is safe: only the targets
/// still registered are removed (upstream's `_targets = {}` after the first
/// close).
#[derive(Debug, Clone, Default)]
pub struct NowPlayingSession {
    /// The commands this session registered a target on, by method name.
    targets: BTreeSet<String>,
}

impl NowPlayingSession {
    /// Open a session on `host`: the unused commands off, the six handlers in,
    /// then `update(None)` (which disables and releases everything, upstream's
    /// `self.update(None)` at the end of `__init__`).
    ///
    /// `None` when the platform has no session to offer: nothing has happened
    /// yet, and the manager keeps no session and starts no timer.
    pub fn open(config: &MediaSessionConfig, host: &mut dyn MediaSessionHost) -> Option<Self> {
        if !host.create_session() {
            return None;
        }

        for command in config.unused_commands() {
            host.disable_unused_command(command);
        }

        let mut session = Self::default();
        for (command, _) in COMMAND_TARGETS {
            host.add_command_target(command);
            session.targets.insert(command.to_owned());
        }

        session.apply_update(None, None, false, config, host);
        Some(session)
    }

    /// The commands this session holds a target on.
    #[must_use]
    pub fn targets(&self) -> &BTreeSet<String> {
        &self.targets
    }

    /// What the system is told for `state`: the six commands enabled for the
    /// keys that have something to do, the dictionary, and the playback state
    /// (`NowPlayingSession.update`).
    ///
    /// In the production profile the scrub command's enablement rides along,
    /// and the dictionary is the one already computed by the manager.
    pub fn update(
        &self,
        state: Option<&MediaState>,
        config: &MediaSessionConfig,
        ctx: &dyn MediaSessionContext,
        host: &mut dyn MediaSessionHost,
    ) {
        let info = match state {
            None => None,
            Some(state) => Some(build_now_playing_info(state, config, ctx)),
        };
        let scrub = scrub_available(config, state.is_some(), ctx);
        self.apply_update(state, info, scrub, config, host);
    }

    /// Apply a computed update: the exact call order of upstream's `update`.
    fn apply_update(
        &self,
        state: Option<&MediaState>,
        info: Option<NowPlayingInfo>,
        scrub_enabled: bool,
        config: &MediaSessionConfig,
        host: &mut dyn MediaSessionHost,
    ) {
        for (command, key) in COMMAND_TARGETS {
            let enabled = state.is_some_and(|state| state.has_key(key));
            host.set_command_enabled(command, enabled);
        }

        // A disabled command with no target shows a dead button, so the scrub
        // command follows the same rule: off unless it can act.
        if config.position_scrubbing_enabled {
            host.set_command_enabled(CHANGE_POSITION_COMMAND, scrub_enabled);
        }

        let Some(state) = state else {
            host.set_now_playing_info(None);
            host.set_playback_state(STATE_STOPPED);
            return;
        };

        host.set_now_playing_info(info);
        host.set_playback_state(state.status.playback_state());
    }

    /// Release the dictionary, disable the commands and remove every target
    /// this session added (`NowPlayingSession.close`).
    ///
    /// The target set is emptied, as upstream does (`self._targets = {}`), so a
    /// second `close()` is safe: it releases the dictionary again and removes
    /// nothing.
    pub fn close(&mut self, config: &MediaSessionConfig, host: &mut dyn MediaSessionHost) {
        self.apply_update(None, None, false, config, host);

        for (command, _) in COMMAND_TARGETS {
            if self.targets.remove(command) {
                host.remove_command_target(command);
            }
        }
    }
}

/// The manager: upstream's `MediaSessionManager`.
///
/// It owns whether a session exists, what the system is told (telling it only
/// of a change), and what a media key does. The shell reports the player
/// through a [`MediaSessionContext`] and applies the player effects through a
/// [`MediaSessionHost`].
#[derive(Debug, Clone)]
pub struct MediaSessionCore {
    config: MediaSessionConfig,
    session: Option<NowPlayingSession>,
    state: Option<MediaState>,
    /// The dictionary last handed to the system, for the change-only rule.
    last_info: Option<NowPlayingInfo>,
    /// The scrub command's last enablement, for the change-only rule.
    last_scrub: bool,
    timer_active: bool,
    timer_interval_ms: u64,
}

impl MediaSessionCore {
    /// A manager with no session (`MediaSessionManager.__init__`).
    #[must_use]
    pub fn new(config: MediaSessionConfig) -> Self {
        Self {
            config,
            session: None,
            state: None,
            last_info: None,
            last_scrub: false,
            timer_active: false,
            timer_interval_ms: REFRESH_MS,
        }
    }

    /// The profile in effect.
    #[must_use]
    pub fn config(&self) -> &MediaSessionConfig {
        &self.config
    }

    /// Whether a session is active (`self._session is not None`).
    #[must_use]
    pub fn is_session_active(&self) -> bool {
        self.session.is_some()
    }

    /// Whether the refresh timer runs.
    #[must_use]
    pub fn is_timer_active(&self) -> bool {
        self.timer_active
    }

    /// The refresh interval, milliseconds.
    #[must_use]
    pub fn timer_interval_ms(&self) -> u64 {
        self.timer_interval_ms
    }

    /// The state last told to the system, `None` before the first push or
    /// after a release.
    #[must_use]
    pub fn last_state(&self) -> Option<&MediaState> {
        self.state.as_ref()
    }

    /// The session's command targets, by method name (empty with no session).
    #[must_use]
    pub fn session_targets(&self) -> BTreeSet<String> {
        self.session
            .as_ref()
            .map(|session| session.targets().clone())
            .unwrap_or_default()
    }

    /// Start from the persisted setting (`MediaSessionManager.init`): turn the
    /// session on when the setting says so, and leave it off otherwise.
    pub fn init(
        &mut self,
        background_keys_enabled: bool,
        ctx: &dyn MediaSessionContext,
        host: &mut dyn MediaSessionHost,
    ) {
        self.set_enabled(background_keys_enabled, ctx, host);
    }

    /// Turn the session on or off; idempotent for the value it already has
    /// (`MediaSessionManager.set_enabled`).
    pub fn set_enabled(
        &mut self,
        is_enabled: bool,
        ctx: &dyn MediaSessionContext,
        host: &mut dyn MediaSessionHost,
    ) {
        if is_enabled == self.is_session_active() {
            return;
        }

        if !is_enabled {
            self.cleanup(host);
            return;
        }

        host.make_session_requested();
        let Some(session) = NowPlayingSession::open(&self.config, host) else {
            // No Now Playing center on this platform, or it could not be
            // loaded: no session, no timer, and the next enable retries.
            return;
        };

        self.session = Some(session);
        self.timer_active = true;
        self.timer_interval_ms = REFRESH_MS;
        host.start_timer(REFRESH_MS);
        self.refresh(ctx, host);
    }

    /// Release the session: the timer stops, the dictionary is cleared, the
    /// commands are disabled and the targets removed (`MediaSessionManager.
    /// cleanup`).
    pub fn cleanup(&mut self, host: &mut dyn MediaSessionHost) {
        host.stop_timer();
        self.timer_active = false;

        if let Some(mut session) = self.session.take() {
            session.close(&self.config, host);
            host.session_delete_later();
        }

        self.state = None;
        self.last_info = None;
        self.last_scrub = false;
    }

    /// Tell the system what is playing, if it differs from what it was last
    /// told (`MediaSessionManager.refresh`): equal states are not told twice.
    ///
    /// In the production profile the comparison includes the progress
    /// dictionary and the scrub command's enablement, so an immediate repeat
    /// with unchanged inputs writes nothing while a playing cell's advancing
    /// position writes once per tick.
    pub fn refresh(&mut self, ctx: &dyn MediaSessionContext, host: &mut dyn MediaSessionHost) {
        if self.session.is_none() {
            return;
        }

        let state = self.media_state(ctx);
        let info = state
            .as_ref()
            .map(|state| build_now_playing_info(state, &self.config, ctx));
        let scrub = scrub_available(&self.config, state.is_some(), ctx);

        if state == self.state && info == self.last_info && scrub == self.last_scrub {
            return;
        }

        self.state = state.clone();
        self.last_info = info.clone();
        self.last_scrub = scrub;

        if let Some(session) = &self.session {
            session.apply_update(state.as_ref(), info, scrub, &self.config, host);
        }
    }

    /// Run a media key: whatever the keymap binds it to, unless the key asks
    /// for a playback state that is already set (`MediaSessionManager.
    /// run_media_key`).
    ///
    /// Answers the handler status upstream's handler block returns: always
    /// [`HANDLED`], whether or not an action ran (a suppressed or unbound key
    /// is a successful no-op, not an error).
    pub fn run_media_key(
        &mut self,
        key: &str,
        ctx: &dyn MediaSessionContext,
        host: &mut dyn MediaSessionHost,
    ) -> i64 {
        let Some(action_id) = self.action_for(key, ctx) else {
            return HANDLED;
        };

        if self.is_done_already(key, &action_id, ctx) {
            return HANDLED;
        }

        host.trigger_action(&action_id);

        // Played or paused while away, minimized or in the tray: the videos
        // stay as left on return.
        if ctx.is_window_away() {
            host.forget_minimize_pause();
        }

        self.refresh(ctx, host);
        HANDLED
    }

    /// Handle an event the system sent: a media key goes through
    /// [`Self::run_media_key`], a scrubber move seeks the target cell.
    pub fn handle_remote_event(
        &mut self,
        event: IncomingRemoteEvent,
        ctx: &dyn MediaSessionContext,
        host: &mut dyn MediaSessionHost,
    ) -> i64 {
        match event.command.media_key() {
            Some(key) => self.run_media_key(key, ctx, host),
            None => self.handle_scrub(event.position_time_seconds, ctx, host),
        }
    }

    /// Handle Control Center's position scrubber
    /// (`changePlaybackPositionCommand`): seek the target cell to the chosen
    /// timestamp, in milliseconds.
    ///
    /// Answers `MPRemoteCommandHandlerStatusSuccess` (`0`) on a seek,
    /// `NoSuchContent` (`100`) with no cell that can be scrubbed, and
    /// `CommandFailed` (`200`) for a non-finite timestamp.
    pub fn handle_scrub(
        &mut self,
        position_time_seconds: Option<f64>,
        ctx: &dyn MediaSessionContext,
        host: &mut dyn MediaSessionHost,
    ) -> i64 {
        if !self.config.position_scrubbing_enabled {
            return NO_SUCH_CONTENT;
        }

        let Some(seconds) = position_time_seconds else {
            return NO_SUCH_CONTENT;
        };

        let Some(cell) = scrub_target(ctx) else {
            return NO_SUCH_CONTENT;
        };

        let Some(position_ms) = scrub_position_ms(seconds, cell.duration_ms) else {
            return COMMAND_FAILED;
        };

        let cell_id = cell.id.clone();
        host.seek_absolute(&cell_id, position_ms);
        HANDLED
    }

    /// Bring the window back (`MediaSessionManager.raise_window`).
    pub fn raise_window(&mut self, host: &mut dyn MediaSessionHost) {
        host.activate_window();
    }

    /// Upstream's `_action_for`: the key's own binding, else the play/pause key
    /// for Play and Pause, else Pause while anything plays and Play while
    /// everything is paused, else nothing.
    #[must_use]
    pub fn action_for(&self, key: &str, ctx: &dyn MediaSessionContext) -> Option<String> {
        let map: &MediaKeyActionMap = ctx.media_key_map();

        if let Some(action_id) = map.lookup(key) {
            return Some(action_id.to_owned());
        }

        // Windows sends the play / pause key as Play or Pause, by what it was
        // told is playing, and headsets may send either: what the key itself
        // does, where they are not set.
        if key == KEY_PLAY || key == KEY_PAUSE {
            return map.lookup(KEY_PLAY_PAUSE).map(str::to_owned);
        }

        if key == KEY_PLAY_PAUSE {
            let is_playing = ctx.any_unpaused();
            let fallback = if is_playing { KEY_PAUSE } else { KEY_PLAY };
            return map.lookup(fallback).map(str::to_owned);
        }

        None
    }

    /// Upstream's `_is_done_already`: Play asked for while playing, or Pause
    /// while paused, of the play/pause action.
    ///
    /// The play/pause key comes as Play on most keyboards and is bound to the
    /// play/pause action, but a Play from the system is to play and a Pause to
    /// pause.
    #[must_use]
    pub fn is_done_already(
        &self,
        key: &str,
        action_id: &str,
        ctx: &dyn MediaSessionContext,
    ) -> bool {
        if key != KEY_PLAY && key != KEY_PAUSE {
            return false;
        }

        if ctx.media_key_map().lookup(KEY_PLAY_PAUSE) != Some(action_id) {
            return false;
        }

        let is_playing = ctx.any_unpaused();
        is_playing == (key == KEY_PLAY)
    }

    /// Upstream's `_media_state`: `None` with no video, else the playing or
    /// paused status, the title and the keys that have something to do.
    #[must_use]
    pub fn media_state(&self, ctx: &dyn MediaSessionContext) -> Option<MediaState> {
        if ctx.cells().is_empty() {
            return None;
        }

        let status = if ctx.any_unpaused() {
            PlaybackStatus::Playing
        } else {
            PlaybackStatus::Paused
        };

        let keys: BTreeSet<String> = MEDIA_KEYS
            .iter()
            .filter(|key| {
                self.action_for(key, ctx)
                    .is_some_and(|action_id| ctx.is_action_available(&action_id))
            })
            .map(|key| (*key).to_owned())
            .collect();

        Some(MediaState {
            status,
            title: self.title(ctx),
            keys,
        })
    }

    /// Upstream's `_title`, through `video_shown_alone` and `video_name`: the
    /// video shown alone, else the saved playlist's stem, else
    /// `"Videos: {count:,}"`.
    #[must_use]
    pub fn title(&self, ctx: &dyn MediaSessionContext) -> String {
        if let Some(cell) = video_shown_alone(ctx) {
            return cell.display_name().to_owned();
        }

        if let Some(path) = ctx.saved_playlist_path() {
            return python_path_stem(path);
        }

        // The title the system's media controls show when the playlist isn't
        // saved; {} is how many videos are open.
        format!("Videos: {}", group_thousands(ctx.cells().len()))
    }
}

/// The dictionary for a state: upstream's title and media type, plus the
/// progress keys in the production profile.
#[must_use]
pub fn build_now_playing_info(
    state: &MediaState,
    config: &MediaSessionConfig,
    ctx: &dyn MediaSessionContext,
) -> NowPlayingInfo {
    if !config.include_progress_metadata {
        return NowPlayingInfo::upstream(&state.title);
    }

    let cell = progress_cell(ctx);
    let duration_seconds = cell
        .and_then(|cell| cell.duration_ms)
        .filter(|duration_ms| *duration_ms > 0)
        .map(|duration_ms| duration_ms as f64 / 1000.0);

    let elapsed_seconds = cell.map(|cell| {
        let position = cell.position_ms as f64 / 1000.0;
        match duration_seconds {
            Some(duration) => position.min(duration),
            None => position,
        }
    });

    let playback_rate = cell.map(|cell| rate_for(state.status, cell));

    NowPlayingInfo {
        title: state.title.clone(),
        media_type: MEDIA_TYPE_VIDEO,
        duration_seconds,
        elapsed_seconds,
        playback_rate,
    }
}

/// macOS interpolates the widget's progress between updates from the rate, so a
/// paused cell reports `0.0` and a playing one its own rate (a nonsense rate —
/// non-finite, zero or negative — is reported as `1.0` rather than letting the
/// system extrapolate wrongly).
fn rate_for(status: PlaybackStatus, cell: &CellMediaInfo) -> f64 {
    if status != PlaybackStatus::Playing || cell.is_paused {
        return 0.0;
    }
    if cell.rate.is_finite() && cell.rate > 0.0 {
        cell.rate
    } else {
        1.0
    }
}

/// The cell the widget's progress describes: the active cell while it holds a
/// loaded file, else the first loaded cell.
///
/// It is deliberately separate from [`scrub_target`]: a cell can be loaded and
/// have a duration without being seekable (a ring-buffered source), and its
/// progress is still worth showing.
#[must_use]
pub fn progress_cell<'a>(ctx: &'a dyn MediaSessionContext) -> Option<&'a CellMediaInfo> {
    if let Some(id) = ctx.active_cell_id() {
        if let Some(cell) = ctx
            .cells()
            .iter()
            .find(|cell| cell.id == id)
            .filter(|cell| cell.is_loaded)
        {
            return Some(cell);
        }
    }

    ctx.cells().iter().find(|cell| cell.is_loaded)
}

/// The cell Control Center's scrubber seeks: the active cell while it is loaded
/// and seekable, else the first seekable cell.
#[must_use]
pub fn scrub_target<'a>(ctx: &'a dyn MediaSessionContext) -> Option<&'a CellMediaInfo> {
    if let Some(id) = ctx.active_cell_id() {
        if let Some(cell) = ctx
            .cells()
            .iter()
            .find(|cell| cell.id == id)
            .filter(|cell| cell.can_seek())
        {
            return Some(cell);
        }
    }

    ctx.cells().iter().find(|cell| cell.can_seek())
}

/// Whether the scrub command may act: the profile has it on, there is a state
/// to show, and a cell can seek.
#[must_use]
pub fn scrub_available(
    config: &MediaSessionConfig,
    has_state: bool,
    ctx: &dyn MediaSessionContext,
) -> bool {
    config.position_scrubbing_enabled && has_state && scrub_target(ctx).is_some()
}

/// One manager's observable state, for the bridge's snapshot and the tests.
#[derive(Debug, Clone, PartialEq)]
pub struct CoreSnapshot {
    /// Whether a session is active.
    pub session_active: bool,
    /// Whether the refresh timer runs.
    pub timer_active: bool,
    /// The refresh interval, milliseconds.
    pub timer_interval_ms: u64,
    /// The state last told to the system.
    pub media_state: Option<MediaState>,
    /// The dictionary last set.
    pub now_playing_info: Option<NowPlayingInfo>,
    /// The commands with a registered target, by method name.
    pub session_targets: BTreeSet<String>,
}

impl MediaSessionCore {
    /// This manager's observable state.
    #[must_use]
    pub fn snapshot(&self) -> CoreSnapshot {
        CoreSnapshot {
            session_active: self.is_session_active(),
            timer_active: self.timer_active,
            timer_interval_ms: self.timer_interval_ms,
            media_state: self.state.clone(),
            now_playing_info: self.last_info.clone(),
            session_targets: self.session_targets(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media_session::model::{ContextData, MediaKeyTargetPolicy, KEY_NEXT, KEY_STOP};
    use crate::media_session::ports::MediaEffect;
    use crate::media_session::testing::{RecordingHost, SharedContext, TriggerBehaviour};

    fn config() -> MediaSessionConfig {
        MediaSessionConfig::upstream_parity()
    }

    fn cell(id: &str, title: &str, uri_name: &str) -> CellMediaInfo {
        CellMediaInfo {
            id: id.to_owned(),
            title: title.to_owned(),
            uri_name: uri_name.to_owned(),
            is_loaded: true,
            ..CellMediaInfo::default()
        }
    }

    fn context(cells: Vec<CellMediaInfo>, unpaused: bool) -> ContextData {
        ContextData {
            cells,
            any_unpaused: unpaused,
            media_key_map: MediaKeyActionMap::with_defaults(MediaKeyTargetPolicy::Active),
            ..ContextData::default()
        }
    }

    #[test]
    fn a_manager_starts_with_no_session_and_a_one_second_interval() {
        let core = MediaSessionCore::new(config());
        assert!(!core.is_session_active());
        assert!(!core.is_timer_active());
        assert_eq!(core.timer_interval_ms(), REFRESH_MS);
        assert!(core.session_targets().is_empty());
    }

    #[test]
    fn enabling_opens_a_session_registers_six_targets_and_starts_the_timer() {
        let mut host = RecordingHost::default();
        let mut core = MediaSessionCore::new(config());
        let ctx = context(vec![cell("a", "", "a.mp4")], true);

        core.set_enabled(true, &ctx, &mut host);

        assert!(core.is_session_active());
        assert!(core.is_timer_active());
        assert_eq!(host.system.active_target_count(), 6);
        assert_eq!(host.system.enabled_unused_count(&config().unused_commands()), 0);
        assert_eq!(core.last_state().map(|state| state.title.as_str()), Some("a.mp4"));
        // Upstream's `set_enabled(true)` ends with `timerStart` then `refresh`.
        let names: Vec<&str> = host.events.iter().map(|event| event.ev.as_str()).collect();
        let timer_start = names.iter().position(|name| *name == "timerStart").unwrap();
        assert!(timer_start < names.len() - 1);
    }

    #[test]
    fn disabling_releases_the_dictionary_and_removes_every_target() {
        let mut host = RecordingHost::default();
        let mut core = MediaSessionCore::new(config());
        let ctx = context(vec![cell("a", "", "a.mp4")], true);

        core.set_enabled(true, &ctx, &mut host);
        core.set_enabled(false, &ctx, &mut host);

        assert!(!core.is_session_active());
        assert!(!core.is_timer_active());
        assert_eq!(host.system.active_target_count(), 0);
        assert_eq!(host.system.last_info, None);
        assert_eq!(host.system.last_playback_state, Some(STATE_STOPPED));
        assert!(core.last_state().is_none());
    }

    #[test]
    fn enabling_twice_and_disabling_twice_do_nothing_the_second_time() {
        let mut host = RecordingHost::default();
        let mut core = MediaSessionCore::new(config());
        let ctx = context(vec![cell("a", "", "a.mp4")], true);

        core.set_enabled(true, &ctx, &mut host);
        let after_enable = host.events.len();
        core.set_enabled(true, &ctx, &mut host);
        assert_eq!(host.events.len(), after_enable);

        core.set_enabled(false, &ctx, &mut host);
        let after_disable = host.events.len();
        core.set_enabled(false, &ctx, &mut host);
        assert_eq!(host.events.len(), after_disable);
    }

    #[test]
    fn an_unavailable_session_keeps_nothing_and_the_next_enable_retries() {
        let mut host = RecordingHost::default();
        host.session_available = false;
        let mut core = MediaSessionCore::new(config());
        let ctx = context(vec![cell("a", "", "a.mp4")], true);

        core.set_enabled(true, &ctx, &mut host);
        assert!(!core.is_session_active());
        assert!(!core.is_timer_active());
        assert_eq!(host.system.active_target_count(), 0);

        core.set_enabled(true, &ctx, &mut host);
        assert_eq!(host.requests(), 2, "every enable asks the factory again");

        host.session_available = true;
        core.set_enabled(true, &ctx, &mut host);
        assert!(core.is_session_active());
    }

    #[test]
    fn equal_states_are_not_told_twice_and_a_change_is() {
        let mut host = RecordingHost::default();
        let mut core = MediaSessionCore::new(config());
        let ctx = context(vec![cell("a", "", "a.mp4")], true);

        core.set_enabled(true, &ctx, &mut host);
        core.refresh(&ctx, &mut host);
        let writes = host.events.len();
        core.refresh(&ctx, &mut host);
        assert_eq!(host.events.len(), writes, "an equal state writes nothing");

        let paused = context(vec![cell("a", "", "a.mp4")], false);
        core.refresh(&paused, &mut host);
        assert!(host.events.len() > writes);
        assert_eq!(host.system.last_playback_state, Some(2));
    }

    #[test]
    fn media_keys_trigger_the_active_cells_action_and_refresh_afterwards() {
        let mut host = RecordingHost::default();
        let mut core = MediaSessionCore::new(config());

        // The fake player toggles playback when the action runs, as upstream's
        // synchronous mpv pause does: the refresh after the trigger sees it.
        let unpaused = std::rc::Rc::new(std::cell::Cell::new(true));
        host.set_player(
            unpaused.clone(),
            [("playback.playPause".to_owned(), TriggerBehaviour::TogglePause)]
                .into_iter()
                .collect(),
        );
        let ctx = SharedContext::new(context(vec![cell("a", "", "a.mp4")], true), unpaused);

        core.set_enabled(true, &ctx, &mut host);
        let before = host.events.len();
        let status = core.run_media_key(KEY_PLAY_PAUSE, &ctx, &mut host);

        assert_eq!(status, HANDLED);
        let events: Vec<&str> = host.events[before..]
            .iter()
            .map(|event| event.ev.as_str())
            .collect();
        assert_eq!(events[0], "trigger");
        assert_eq!(host.events[before].action.as_deref(), Some("playback.playPause"));
        assert!(events.contains(&"playbackState"));
        assert_eq!(host.system.last_playback_state, Some(2));
    }

    #[test]
    fn play_while_playing_and_pause_while_paused_are_suppressed() {
        let mut host = RecordingHost::default();
        let mut core = MediaSessionCore::new(config());
        let mut map = MediaKeyActionMap::with_defaults(MediaKeyTargetPolicy::Active);
        let overrides = [
            (KEY_PLAY.to_owned(), Some("playback.playPause".to_owned())),
            (KEY_PAUSE.to_owned(), Some("playback.playPause".to_owned())),
        ]
        .into_iter()
        .collect::<std::collections::BTreeMap<_, _>>();
        map = map.with_overrides(&overrides);

        let ctx = ContextData {
            cells: vec![cell("a", "", "a.mp4")],
            any_unpaused: true,
            media_key_map: map,
            ..ContextData::default()
        };

        core.set_enabled(true, &ctx, &mut host);
        let before = host.events.len();
        assert_eq!(core.run_media_key(KEY_PLAY, &ctx, &mut host), HANDLED);
        assert_eq!(host.events.len(), before, "Play while playing does nothing");

        // Pause while playing is not "done already": it triggers.
        core.run_media_key(KEY_PAUSE, &ctx, &mut host);
        assert_eq!(host.events[before].action.as_deref(), Some("playback.playPause"));
    }

    #[test]
    fn a_media_key_while_away_forgets_the_minimize_pause() {
        let mut host = RecordingHost::default();
        let mut core = MediaSessionCore::new(config());
        let ctx = ContextData {
            cells: vec![cell("a", "", "a.mp4")],
            any_unpaused: true,
            is_window_away: true,
            media_key_map: MediaKeyActionMap::with_defaults(MediaKeyTargetPolicy::Active),
            ..ContextData::default()
        };

        core.set_enabled(true, &ctx, &mut host);
        let before = host.events.len();
        core.run_media_key(KEY_PLAY_PAUSE, &ctx, &mut host);
        let events: Vec<&str> = host.events[before..]
            .iter()
            .map(|event| event.ev.as_str())
            .collect();
        assert_eq!(&events[..2], ["trigger", "forgetMinimizePause"]);
    }

    #[test]
    fn raise_window_asks_the_window_to_come_back() {
        let mut host = RecordingHost::default();
        let mut core = MediaSessionCore::new(config());
        core.raise_window(&mut host);
        assert_eq!(host.events.last().map(|event| event.ev.as_str()), Some("activateWindow"));
    }

    #[test]
    fn titles_follow_upstreams_four_rules() {
        let core = MediaSessionCore::new(config());

        let alone = context(vec![cell("a", "", "only.mp4")], false);
        assert_eq!(core.title(&alone), "only.mp4");

        let titled = context(vec![cell("a", "Alpha", "only.mp4")], false);
        assert_eq!(core.title(&titled), "Alpha");

        let mut single = context(
            vec![cell("a", "First", "one.mp4"), cell("b", "Second", "two.mp4")],
            true,
        );
        single.is_single_mode = true;
        single.big_cell_id = Some("b".to_owned());
        assert_eq!(core.title(&single), "Second");

        // The big one closed while Single Mode has not heard of it: falls
        // through to the playlist's name.
        single.big_cell_id = Some("gone".to_owned());
        single.saved_playlist_path = Some("/Users/alice/Movies/My Vacation.gpls".to_owned());
        assert_eq!(core.title(&single), "My Vacation");

        let many = context(
            (0..1234)
                .map(|index| cell(&format!("c{index}"), "", "v.mp4"))
                .collect(),
            true,
        );
        assert_eq!(core.title(&many), "Videos: 1,234");
    }

    #[test]
    fn action_fallback_prefers_the_toggle_then_pause_while_playing() {
        let core = MediaSessionCore::new(config());
        // Play and Pause unbound, the toggle bound: upstream's second rule.
        let toggle_only = MediaKeyActionMap::from_pairs([(KEY_PLAY_PAUSE, Some("Toggle"))]);
        let playing = ContextData {
            cells: vec![cell("a", "", "a.mp4")],
            any_unpaused: true,
            media_key_map: toggle_only,
            ..ContextData::default()
        };
        assert_eq!(core.action_for(KEY_PLAY, &playing).as_deref(), Some("Toggle"));
        assert_eq!(core.action_for(KEY_PAUSE, &playing).as_deref(), Some("Toggle"));

        // With the toggle unbound, Toggle itself falls back by playback state.
        let unbound_toggle = MediaKeyActionMap::from_pairs([
            (KEY_PAUSE, Some("Pause Action")),
            (KEY_PLAY, Some("Play Action")),
        ]);
        let playing = ContextData {
            media_key_map: unbound_toggle.clone(),
            ..playing
        };
        assert_eq!(
            core.action_for(KEY_PLAY_PAUSE, &playing).as_deref(),
            Some("Pause Action")
        );
        let paused = ContextData {
            any_unpaused: false,
            ..playing
        };
        assert_eq!(
            core.action_for(KEY_PLAY_PAUSE, &paused).as_deref(),
            Some("Play Action")
        );

        // An unknown key resolves to nothing.
        assert_eq!(core.action_for("Media Fast Forward", &paused), None);
    }

    #[test]
    fn unavailable_actions_are_not_enabled() {
        let core = MediaSessionCore::new(config());
        let map = MediaKeyActionMap::from_pairs([
            (KEY_STOP, Some("Stop")),
            (KEY_NEXT, Some("Next")),
        ]);
        let ctx = ContextData {
            cells: vec![cell("a", "A", "a.mp4")],
            any_unpaused: true,
            media_key_map: map,
            // Upstream's open-world predicate: only the action named here is
            // unavailable, everything else still is.
            unavailable_actions: ["Stop".to_owned()].into_iter().collect(),
            ..ContextData::default()
        };

        let state = core.media_state(&ctx).expect("a state with one cell");
        assert_eq!(state.keys.len(), 1, "only Media Next is available");
        assert!(state.keys.contains("Media Next"));
        assert!(!state.keys.contains("Media Stop"));
    }

    #[test]
    fn a_production_dictionary_carries_duration_elapsed_and_rate() {
        let core = MediaSessionCore::new(MediaSessionConfig::native_player());
        let mut playing = cell("a", "A", "a.mp4");
        playing.duration_ms = Some(90_500);
        playing.position_ms = 12_500;
        playing.rate = 1.5;
        let mut ctx = ContextData {
            cells: vec![playing],
            any_unpaused: true,
            active_cell_id: Some("a".to_owned()),
            media_key_map: MediaKeyActionMap::with_defaults(MediaKeyTargetPolicy::Active),
            ..ContextData::default()
        };

        let state = core.media_state(&ctx).unwrap();
        let info = build_now_playing_info(&state, core.config(), &ctx);
        assert_eq!(info.title, "A");
        assert_eq!(info.media_type, MEDIA_TYPE_VIDEO);
        assert_eq!(info.duration_seconds, Some(90.5));
        assert_eq!(info.elapsed_seconds, Some(12.5));
        assert_eq!(info.playback_rate, Some(1.5));

        // Paused reports rate 0.0 so macOS stops extrapolating.
        ctx.any_unpaused = false;
        ctx.cells[0].is_paused = true;
        let state = core.media_state(&ctx).unwrap();
        let info = build_now_playing_info(&state, core.config(), &ctx);
        assert_eq!(info.playback_rate, Some(0.0));

        // Unknown duration omits the key; elapsed is then the position.
        ctx.cells[0].duration_ms = None;
        ctx.cells[0].position_ms = 3_000;
        let state = core.media_state(&ctx).unwrap();
        let info = build_now_playing_info(&state, core.config(), &ctx);
        assert_eq!(info.duration_seconds, None);
        assert_eq!(info.elapsed_seconds, Some(3.0));
    }

    #[test]
    fn elapsed_is_clamped_to_a_known_duration_and_rate_falls_back_to_one() {
        let mut cell = cell("a", "A", "a.mp4");
        cell.duration_ms = Some(10_000);
        cell.position_ms = 11_000;
        cell.rate = f64::NAN;
        let ctx = ContextData {
            cells: vec![cell],
            any_unpaused: true,
            ..ContextData::default()
        };
        let core = MediaSessionCore::new(MediaSessionConfig::native_player());
        let state = core.media_state(&ctx).unwrap();
        let info = build_now_playing_info(&state, core.config(), &ctx);
        assert_eq!(info.elapsed_seconds, Some(10.0));
        assert_eq!(info.playback_rate, Some(1.0));
    }

    #[test]
    fn the_parity_profile_writes_only_the_title_and_the_media_type() {
        let core = MediaSessionCore::new(config());
        let mut cell = cell("a", "A", "a.mp4");
        cell.duration_ms = Some(1_000);
        cell.position_ms = 500;
        let ctx = ContextData {
            cells: vec![cell],
            any_unpaused: true,
            ..ContextData::default()
        };
        let state = core.media_state(&ctx).unwrap();
        let info = build_now_playing_info(&state, core.config(), &ctx);
        assert_eq!(info.duration_seconds, None);
        assert_eq!(info.elapsed_seconds, None);
        assert_eq!(info.playback_rate, None);
        assert_eq!(
            info.parity_value(),
            serde_json::json!({ "title": "A", "mediaType": 2 })
        );
    }

    #[test]
    fn an_immediate_repeat_writes_nothing_and_an_advanced_position_writes_once() {
        let mut host = RecordingHost::default();
        let mut core = MediaSessionCore::new(MediaSessionConfig::native_player());
        let mut playing = cell("a", "A", "a.mp4");
        playing.duration_ms = Some(60_000);
        playing.is_seekable = true;
        let mut ctx = ContextData {
            cells: vec![playing],
            any_unpaused: true,
            active_cell_id: Some("a".to_owned()),
            media_key_map: MediaKeyActionMap::with_defaults(MediaKeyTargetPolicy::Active),
            ..ContextData::default()
        };

        core.set_enabled(true, &ctx, &mut host);
        let writes = host.events.len();
        core.refresh(&ctx, &mut host);
        core.refresh(&ctx, &mut host);
        assert_eq!(host.events.len(), writes, "unchanged inputs write nothing");

        ctx.cells[0].position_ms = 1_000;
        core.refresh(&ctx, &mut host);
        let info_events = host.events[writes..]
            .iter()
            .filter(|event| event.ev == "info")
            .count();
        assert_eq!(info_events, 1, "the advanced position writes once");

        ctx.cells[0].position_ms = 2_000;
        core.refresh(&ctx, &mut host);
        let elapsed = host
            .system
            .last_info
            .as_ref()
            .and_then(|info| info.elapsed_seconds);
        assert_eq!(elapsed, Some(2.0));
    }

    #[test]
    fn a_scrub_seeks_the_active_cell_and_answers_success() {
        let mut host = RecordingHost::default();
        let mut core = MediaSessionCore::new(MediaSessionConfig::native_player());
        let mut active = cell("a", "A", "a.mp4");
        active.is_seekable = true;
        let mut other = cell("b", "B", "b.mp4");
        other.is_seekable = true;
        let ctx = ContextData {
            cells: vec![active, other],
            any_unpaused: true,
            active_cell_id: Some("a".to_owned()),
            media_key_map: MediaKeyActionMap::with_defaults(MediaKeyTargetPolicy::Active),
            ..ContextData::default()
        };

        assert_eq!(core.handle_scrub(Some(12.345), &ctx, &mut host), HANDLED);
        assert_eq!(
            host.effects.last(),
            Some(&MediaEffect::SeekAbsolute {
                cell_id: "a".to_owned(),
                position_ms: 12_345
            })
        );
    }

    #[test]
    fn a_scrub_falls_back_to_the_first_seekable_cell() {
        let mut host = RecordingHost::default();
        let mut core = MediaSessionCore::new(MediaSessionConfig::native_player());
        let mut unseekable = cell("a", "A", "a.mp4");
        unseekable.is_seekable = false;
        let mut seekable = cell("b", "B", "b.mp4");
        seekable.is_seekable = true;
        seekable.duration_ms = Some(10_000);
        let ctx = ContextData {
            cells: vec![unseekable, seekable],
            any_unpaused: true,
            active_cell_id: Some("a".to_owned()),
            ..ContextData::default()
        };

        assert_eq!(core.handle_scrub(Some(99.0), &ctx, &mut host), HANDLED);
        assert_eq!(
            host.effects.last(),
            Some(&MediaEffect::SeekAbsolute {
                cell_id: "b".to_owned(),
                position_ms: 10_000,
            })
        );
    }

    #[test]
    fn a_scrub_with_no_seekable_cell_answers_no_such_content() {
        let mut host = RecordingHost::default();
        let mut core = MediaSessionCore::new(MediaSessionConfig::native_player());
        let ctx = ContextData {
            cells: vec![cell("a", "A", "a.mp4")],
            ..ContextData::default()
        };
        assert_eq!(core.handle_scrub(Some(1.0), &ctx, &mut host), NO_SUCH_CONTENT);
        assert!(host.effects.is_empty());
    }

    #[test]
    fn a_non_finite_scrub_answers_command_failed() {
        let mut host = RecordingHost::default();
        let mut core = MediaSessionCore::new(MediaSessionConfig::native_player());
        let mut cell = cell("a", "A", "a.mp4");
        cell.is_seekable = true;
        let ctx = ContextData {
            cells: vec![cell],
            ..ContextData::default()
        };
        assert_eq!(core.handle_scrub(Some(f64::NAN), &ctx, &mut host), COMMAND_FAILED);
        assert_eq!(
            core.handle_scrub(Some(f64::INFINITY), &ctx, &mut host),
            COMMAND_FAILED
        );
        assert!(host.effects.is_empty());
    }

    #[test]
    fn the_parity_profile_never_scrubs() {
        let mut host = RecordingHost::default();
        let mut core = MediaSessionCore::new(config());
        let mut cell = cell("a", "A", "a.mp4");
        cell.is_seekable = true;
        let ctx = ContextData {
            cells: vec![cell],
            ..ContextData::default()
        };
        assert_eq!(core.handle_scrub(Some(1.0), &ctx, &mut host), NO_SUCH_CONTENT);
        assert!(host.effects.is_empty());
    }

    #[test]
    fn the_scrub_command_is_enabled_only_while_a_cell_can_seek() {
        let mut host = RecordingHost::default();
        let mut core = MediaSessionCore::new(MediaSessionConfig::native_player());
        let mut cell = cell("a", "A", "a.mp4");
        cell.is_seekable = false;
        let mut ctx = ContextData {
            cells: vec![cell],
            any_unpaused: true,
            media_key_map: MediaKeyActionMap::with_defaults(MediaKeyTargetPolicy::Active),
            ..ContextData::default()
        };

        core.set_enabled(true, &ctx, &mut host);
        assert_eq!(host.enabled(CHANGE_POSITION_COMMAND), Some(false));

        ctx.cells[0].is_seekable = true;
        core.refresh(&ctx, &mut host);
        assert_eq!(host.enabled(CHANGE_POSITION_COMMAND), Some(true));

        ctx.cells.clear();
        core.refresh(&ctx, &mut host);
        assert_eq!(host.enabled(CHANGE_POSITION_COMMAND), Some(false));
    }

    #[test]
    fn closing_a_session_twice_is_safe() {
        let mut host = RecordingHost::default();
        let mut core = MediaSessionCore::new(config());
        let ctx = context(vec![cell("a", "", "a.mp4")], true);
        core.set_enabled(true, &ctx, &mut host);
        core.set_enabled(false, &ctx, &mut host);
        let removals = host
            .events
            .iter()
            .filter(|event| event.ev == "removeTarget")
            .count();
        assert_eq!(removals, 6);
        assert_eq!(host.system.active_target_count(), 0);
    }

    #[test]
    fn twenty_open_and_close_cycles_leave_exactly_six_targets_and_one_trigger() {
        let mut host = RecordingHost::default();
        let mut core = MediaSessionCore::new(MediaSessionConfig::native_player());
        let ctx = context(vec![cell("a", "", "a.mp4")], true);

        for _ in 0..20 {
            core.set_enabled(true, &ctx, &mut host);
            assert_eq!(host.system.active_target_count(), 6);
            core.set_enabled(false, &ctx, &mut host);
            assert_eq!(host.system.active_target_count(), 0);
        }

        core.set_enabled(true, &ctx, &mut host);
        let before = host.events.len();
        assert_eq!(core.run_media_key(KEY_PLAY_PAUSE, &ctx, &mut host), HANDLED);
        let triggers = host.events[before..]
            .iter()
            .filter(|event| event.ev == "trigger")
            .count();
        assert_eq!(triggers, 1, "one press, one action");
        assert_eq!(host.system.active_target_count(), 6);
    }
}
