//! The values the Now Playing session speaks: upstream's media keys, playback
//! statuses and `MediaState`, the MediaPlayer framework's command methods and
//! status codes, the player context the shell reports, and the two profiles
//! issue #22 asks for.
//!
//! Everything here is pure data or a pure function, so `cargo test` covers it
//! with no Objective-C runtime, no window and no libmpv.
//!
//! Upstream reference (`vzhd1701/gridplayer` at commit
//! `0d395209d6a59a98c64019ab0fbe92d147602f83`):
//!
//! - `gridplayer/utils/media_session.py:18-43` — the six media key strings,
//!   [`MEDIA_KEYS`], `PlaybackStatus` and the frozen `MediaState` dataclass;
//! - `gridplayer/utils/media_session_macos.py:32-101` — the MediaPlayer values
//!   (media type `2`, playback states `1`/`2`/`3`, handler status `0`), the
//!   eight unused commands, and the six command objects the session targets;
//! - `gridplayer/player/managers/media_session.py:19` — `REFRESH_MS = 1000`.
//!
//! The MediaPlayer numeric values are what the SDK headers declare, read from
//! `MediaPlayer.framework/Headers` on macOS 15 (`MPNowPlayingInfoCenter.h`:
//! `MPNowPlayingPlaybackStateUnknown = 0`, `Playing = 1`, `Paused = 2`,
//! `Stopped = 3`; `MPNowPlayingInfoMediaTypeVideo = 2`;
//! `MPRemoteCommand.h`:
//! `MPRemoteCommandHandlerStatusSuccess = 0`, `NoSuchContent = 100`,
//! `CommandFailed = 200`). They are recorded in ADR 0018.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// The keymap's name for the play/pause key (`KEY_PLAY_PAUSE` upstream).
pub const KEY_PLAY_PAUSE: &str = "Toggle Media Play/Pause";
/// The keymap's name for the play key (`KEY_PLAY` upstream).
pub const KEY_PLAY: &str = "Media Play";
/// The keymap's name for the pause key (`KEY_PAUSE` upstream).
pub const KEY_PAUSE: &str = "Media Pause";
/// The keymap's name for the stop key (`KEY_STOP` upstream).
pub const KEY_STOP: &str = "Media Stop";
/// The keymap's name for the next-track key (`KEY_NEXT` upstream).
pub const KEY_NEXT: &str = "Media Next";
/// The keymap's name for the previous-track key (`KEY_PREVIOUS` upstream).
pub const KEY_PREVIOUS: &str = "Media Previous";

/// The six media keys, in upstream's order (`MEDIA_KEYS`).
pub const MEDIA_KEYS: [&str; 6] = [
    KEY_PLAY_PAUSE,
    KEY_PLAY,
    KEY_PAUSE,
    KEY_STOP,
    KEY_NEXT,
    KEY_PREVIOUS,
];

/// `MPNowPlayingInfoMediaTypeVideo`, as the info dictionary's
/// `MPNowPlayingInfoPropertyMediaType` value (`NSNumber` of the enum).
pub const MEDIA_TYPE_VIDEO: i64 = 2;

/// `MPNowPlayingPlaybackStatePlaying`.
pub const STATE_PLAYING: i64 = 1;
/// `MPNowPlayingPlaybackStatePaused`.
pub const STATE_PAUSED: i64 = 2;
/// `MPNowPlayingPlaybackStateStopped`.
pub const STATE_STOPPED: i64 = 3;

/// `MPRemoteCommandHandlerStatusSuccess` — also upstream's `_HANDLED`.
pub const HANDLED: i64 = 0;
/// `MPRemoteCommandHandlerStatusNoSuchContent`: no cell the command could act
/// on (upstream never returns it; the scrub command added by issue #22 does).
pub const NO_SUCH_CONTENT: i64 = 100;
/// `MPRemoteCommandHandlerStatusCommandFailed`: a rejected payload (a scrub to
/// a non-finite or out-of-range timestamp).
pub const COMMAND_FAILED: i64 = 200;

/// How often the session is refreshed while it is active
/// (`MediaSessionManager.REFRESH_MS`): 1 Hz, never per frame.
pub const REFRESH_MS: u64 = 1000;

/// The command whose targets cover the six media keys, in upstream's dict
/// order (`NowPlayingSession.__init__`). The order is load-bearing: the oracle
/// records `addTarget`/`removeTarget`/`setEnabled_` in exactly this sequence.
pub const COMMAND_TARGETS: [(&str, &str); 6] = [
    ("togglePlayPauseCommand", KEY_PLAY_PAUSE),
    ("playCommand", KEY_PLAY),
    ("pauseCommand", KEY_PAUSE),
    ("stopCommand", KEY_STOP),
    ("nextTrackCommand", KEY_NEXT),
    ("previousTrackCommand", KEY_PREVIOUS),
];

/// The command issue #22 enables for Control Center's position scrubber.
pub const CHANGE_POSITION_COMMAND: &str = "changePlaybackPositionCommand";

/// The commands a session turns off and never targets (upstream
/// `_UNUSED_COMMANDS`), in header/`_UNUSED_COMMANDS` order.
pub const UNUSED_COMMANDS: [&str; 8] = [
    "changePlaybackPositionCommand",
    "changePlaybackRateCommand",
    "seekForwardCommand",
    "seekBackwardCommand",
    "skipForwardCommand",
    "skipBackwardCommand",
    "changeRepeatModeCommand",
    "changeShuffleModeCommand",
];

/// The commands a session turns off and never targets in the production
/// profile: upstream's eight, less [`CHANGE_POSITION_COMMAND`], which issue #22
/// enables whenever a cell can be scrubbed.
pub const PRODUCTION_UNUSED_COMMANDS: [&str; 7] = [
    "changePlaybackRateCommand",
    "seekForwardCommand",
    "seekBackwardCommand",
    "skipForwardCommand",
    "skipBackwardCommand",
    "changeRepeatModeCommand",
    "changeShuffleModeCommand",
];

/// What the system is told is playing: upstream's `PlaybackStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PlaybackStatus {
    /// Some cell is playing.
    Playing,
    /// Every open cell is paused.
    Paused,
    /// Sent only while releasing the session (upstream `_STATE_STOPPED`).
    Stopped,
}

impl PlaybackStatus {
    /// The `MPNowPlayingPlaybackState` value for this status (`_STATUS`
    /// upstream: `PLAYING: 1`, `PAUSED: 2`, `STOPPED: 3`).
    #[must_use]
    pub fn playback_state(self) -> i64 {
        match self {
            Self::Playing => STATE_PLAYING,
            Self::Paused => STATE_PAUSED,
            Self::Stopped => STATE_STOPPED,
        }
    }

    /// The upstream enum member's name, as the oracle spells it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Playing => "PLAYING",
            Self::Paused => "PAUSED",
            Self::Stopped => "STOPPED",
        }
    }
}

/// What the system is told, and the unit of the "tell it only of a change"
/// rule: upstream's frozen `MediaState` dataclass.
///
/// `keys` is a [`BTreeSet`], so two states with the same keys are equal
/// whatever order they were built in — upstream's `frozenset` semantics.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaState {
    /// Whether the cells are playing or paused, as the system's status.
    pub status: PlaybackStatus,
    /// The title Control Center shows.
    pub title: String,
    /// Which of the six media keys have something to do.
    pub keys: BTreeSet<String>,
}

impl MediaState {
    /// A state with the given status, title and keys.
    #[must_use]
    pub fn new(
        status: PlaybackStatus,
        title: impl Into<String>,
        keys: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            status,
            title: title.into(),
            keys: keys.into_iter().map(Into::into).collect(),
        }
    }

    /// Whether the media key the command method stands for is enabled.
    #[must_use]
    pub fn has_key(&self, key: &str) -> bool {
        self.keys.contains(key)
    }
}

/// The `NowPlayingInfo` dictionary the session sets, before it becomes an
/// `NSDictionary`.
///
/// Upstream writes only the title and the media type. Issue #22 adds the
/// progress the Control Center widget and its scrubber need; those fields are
/// `None` in the parity profile, so an upstream replay writes upstream's exact
/// two keys.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NowPlayingInfo {
    /// `MPMediaItemPropertyTitle`.
    pub title: String,
    /// `MPNowPlayingInfoPropertyMediaType` — always [`MEDIA_TYPE_VIDEO`].
    pub media_type: i64,
    /// `MPNowPlayingInfoPropertyPlaybackDuration`, seconds; omitted when the
    /// cell's duration is unknown or not positive.
    pub duration_seconds: Option<f64>,
    /// `MPNowPlayingInfoPropertyElapsedPlaybackTime`, seconds; omitted when no
    /// cell can be described.
    pub elapsed_seconds: Option<f64>,
    /// `MPNowPlayingInfoPropertyPlaybackRate`: `0.0` paused, the playback rate
    /// playing (macOS interpolates elapsed time between updates with it).
    pub playback_rate: Option<f64>,
}

impl NowPlayingInfo {
    /// The upstream dictionary: the title and the media type only.
    #[must_use]
    pub fn upstream(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            media_type: MEDIA_TYPE_VIDEO,
            duration_seconds: None,
            elapsed_seconds: None,
            playback_rate: None,
        }
    }

    /// The parity view the oracle records: `{title, mediaType}`.
    #[must_use]
    pub fn parity_value(&self) -> serde_json::Value {
        serde_json::json!({ "title": self.title, "mediaType": self.media_type })
    }
}

/// Which media key a command method stands for
/// (`commandMethodToMediaKey` in the oracle).
#[must_use]
pub fn media_key_for_command(command: &str) -> Option<&'static str> {
    COMMAND_TARGETS
        .iter()
        .find(|(method, _)| *method == command)
        .map(|(_, key)| *key)
}

/// The two deliberate profiles of issue #22.
///
/// - **Parity** ([`Self::upstream_parity`]): upstream `NowPlayingSession`'s
///   behavior, used by the oracle replay. All eight unused commands are turned
///   off and the scrub command is one of them; the info dictionary is the
///   title and the media type.
/// - **Production** ([`Self::native_player`], the default): the parity behavior
///   plus Control Center's position scrubber and the progress keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaSessionConfig {
    /// Whether [`CHANGE_POSITION_COMMAND`] is enabled when a cell can be
    /// scrubbed, and handled instead of ignored.
    pub position_scrubbing_enabled: bool,
    /// Whether the info dictionary carries the duration, elapsed time and rate.
    pub include_progress_metadata: bool,
}

impl MediaSessionConfig {
    /// The profile the oracle replays: upstream's exact behavior.
    #[must_use]
    pub fn upstream_parity() -> Self {
        Self {
            position_scrubbing_enabled: false,
            include_progress_metadata: false,
        }
    }

    /// The profile NativePlayer ships (issue #22): scrubber and progress keys.
    #[must_use]
    pub fn native_player() -> Self {
        Self {
            position_scrubbing_enabled: true,
            include_progress_metadata: true,
        }
    }

    /// The commands a session turns off at construction and never targets.
    #[must_use]
    pub fn unused_commands(&self) -> &'static [&'static str] {
        if self.position_scrubbing_enabled {
            &PRODUCTION_UNUSED_COMMANDS
        } else {
            &UNUSED_COMMANDS
        }
    }
}

impl Default for MediaSessionConfig {
    fn default() -> Self {
        Self::native_player()
    }
}

/// One cell as the session sees it: what the shell reports about a video cell.
/// Field names cross the nshm bridge in camelCase.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CellMediaInfo {
    /// The cell's id (`video_blocks` membership and the active cell's id).
    pub id: String,
    /// The user's title for the cell, `""` when it has none
    /// (`vb.title` upstream: a non-empty string is truthy, whitespace
    /// included).
    pub title: String,
    /// The file's or link's name (`vb.video_params.uri_name` upstream).
    pub uri_name: String,
    /// The duration in milliseconds, when known.
    pub duration_ms: Option<u64>,
    /// The playback position in milliseconds.
    pub position_ms: u64,
    /// The playback rate (mpv's `speed`), `1.0` by default.
    pub rate: f64,
    /// Whether the cell is paused.
    pub is_paused: bool,
    /// Whether a media file is loaded.
    pub is_loaded: bool,
    /// Whether the cell can seek (mpv reports `seekable`).
    pub is_seekable: bool,
}

impl Default for CellMediaInfo {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            uri_name: String::new(),
            duration_ms: None,
            position_ms: 0,
            rate: 1.0,
            is_paused: false,
            is_loaded: false,
            is_seekable: false,
        }
    }
}

impl CellMediaInfo {
    /// What a cell is called: its title, or its file's name
    /// (`video_name` upstream — an empty title falls through, whitespace does
    /// not, exactly like Python truthiness).
    #[must_use]
    pub fn display_name(&self) -> &str {
        if self.title.is_empty() {
            &self.uri_name
        } else {
            &self.title
        }
    }

    /// Whether the scrub command may target this cell: it holds a loaded,
    /// seekable media file.
    #[must_use]
    pub fn can_seek(&self) -> bool {
        self.is_loaded && self.is_seekable
    }
}

/// What a media-key string resolves to, if anything.
///
/// Upstream asks the action manager (`action_for_key`), which looks the key up
/// in the user's keymap. NativePlayer's shell owns that keymap, so the resolved
/// bindings arrive as this map: a media key's action id, or `None` for a media
/// key deliberately left unbound (`null` in the shell's override map). The
/// three-level fallback of upstream's `_action_for` runs on top of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MediaKeyActionMap {
    bindings: BTreeMap<String, Option<String>>,
}

/// Which cell the media keys act on in the shell's default action map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MediaKeyTargetPolicy {
    /// The active cell (issue #22's goal). The default.
    Active,
    /// Every open cell, through the `[ALL]` actions. Toggle is left unbound so
    /// upstream's fallback picks pause-all while playing and play-all while
    /// paused.
    All,
}

impl MediaKeyActionMap {
    /// A map with no binding at all: every media key falls through upstream's
    /// fallbacks and resolves to nothing when they do not help.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// A map from explicit pairs. A pair whose action id is `None` is a media
    /// key the user cleared, which stops upstream's fallback for it.
    #[must_use]
    pub fn from_pairs<K, V, I>(pairs: I) -> Self
    where
        I: IntoIterator<Item = (K, Option<V>)>,
        K: Into<String>,
        V: Into<String>,
    {
        Self {
            bindings: pairs
                .into_iter()
                .map(|(key, action)| (key.into(), action.map(Into::into)))
                .collect(),
        }
    }

    /// The shell's default map for a target policy (the table is in
    /// [`default_media_key_actions`]).
    #[must_use]
    pub fn with_defaults(policy: MediaKeyTargetPolicy) -> Self {
        Self::from_pairs(default_media_key_actions(policy))
    }

    /// This map with the user's overrides applied: a missing media key keeps
    /// its default, `Some(None)` clears it, `Some(Some(id))` rebinds it.
    #[must_use]
    pub fn with_overrides(self, overrides: &BTreeMap<String, Option<String>>) -> Self {
        let mut bindings = self.bindings;
        for (key, action) in overrides {
            bindings.insert(key.clone(), action.clone());
        }
        Self { bindings }
    }

    /// The action a media key is bound to, `None` when it is unbound.
    #[must_use]
    pub fn lookup(&self, key: &str) -> Option<&str> {
        self.bindings.get(key).and_then(|action| action.as_deref())
    }

    /// Every binding, for the bridge's snapshot and the tests.
    #[must_use]
    pub fn bindings(&self) -> &BTreeMap<String, Option<String>> {
        &self.bindings
    }
}

/// NativePlayer's default media-key action table, per target policy.
///
/// Active (the default, and issue #22's goal — "for the active video cell"):
///
/// | media key | action id |
/// |---|---|
/// | `Toggle Media Play/Pause` | `playback.playPause` |
/// | `Media Play` | `playback.play` |
/// | `Media Pause` | `playback.pause` |
/// | `Media Stop` | `playback.stop` |
/// | `Media Next` | `playback.nextFile` |
/// | `Media Previous` | `playback.previousFile` |
///
/// All: the same list/folder rotation, but Play/Pause select the `[ALL]`
/// actions and Toggle is left unbound on purpose, so upstream's fallback picks
/// `playback.pauseAll` while anything plays and `playback.playAll` while
/// everything is paused.
///
/// Upstream's own macOS default binds Toggle to `Play / Pause [ALL]`; issue #22
/// asks for the active cell, so that is the default and `All` keeps the
/// upstream intent available (ADR 0018).
#[must_use]
pub fn default_media_key_actions(policy: MediaKeyTargetPolicy) -> Vec<(&'static str, Option<&'static str>)> {
    match policy {
        MediaKeyTargetPolicy::Active => vec![
            (KEY_PLAY_PAUSE, Some("playback.playPause")),
            (KEY_PLAY, Some("playback.play")),
            (KEY_PAUSE, Some("playback.pause")),
            (KEY_STOP, Some("playback.stop")),
            (KEY_NEXT, Some("playback.nextFile")),
            (KEY_PREVIOUS, Some("playback.previousFile")),
        ],
        MediaKeyTargetPolicy::All => vec![
            (KEY_PLAY_PAUSE, None),
            (KEY_PLAY, Some("playback.playAll")),
            (KEY_PAUSE, Some("playback.pauseAll")),
            (KEY_STOP, Some("playback.stop")),
            (KEY_NEXT, Some("playback.nextFile")),
            (KEY_PREVIOUS, Some("playback.previousFile")),
        ],
    }
}

/// The player as the session queries it: what is open, what is playing, what
/// each media key is bound to.
///
/// It is a trait rather than a struct so a test can share the `unpaused` flag
/// with its fake player side (a media key's action changes playback *inside*
/// `run_media_key`, before the refresh reads the context again — exactly as
/// upstream's synchronous mpv pause does).
pub trait MediaSessionContext {
    /// The open cells, in `video_blocks` order.
    fn cells(&self) -> &[CellMediaInfo];

    /// `bool(video_blocks.unpaused)` upstream: whether any cell is playing.
    fn any_unpaused(&self) -> bool;

    /// The active cell's id, when the shell has one.
    fn active_cell_id(&self) -> Option<&str>;

    /// Whether Single Mode is on.
    fn is_single_mode(&self) -> bool;

    /// The id of the cell Single Mode shows big, when it still exists.
    fn big_cell_id(&self) -> Option<&str>;

    /// The resolved media-key bindings.
    fn media_key_map(&self) -> &MediaKeyActionMap;

    /// Whether an action can run right now
    /// (`actions_manager.is_action_available`).
    fn is_action_available(&self, action_id: &str) -> bool;

    /// Whether the window is away (minimized or in the tray).
    fn is_window_away(&self) -> bool;

    /// The saved playlist's path, when the document has one
    /// (`commands.saved_playlist_path()`).
    fn saved_playlist_path(&self) -> Option<&str>;
}

/// The owned [`MediaSessionContext`] the bridge and the shell use.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ContextData {
    /// The open cells, in `video_blocks` order.
    pub cells: Vec<CellMediaInfo>,
    /// The active cell's id, when there is one.
    pub active_cell_id: Option<String>,
    /// Whether any cell is playing.
    pub any_unpaused: bool,
    /// Whether Single Mode is on.
    pub is_single_mode: bool,
    /// The cell Single Mode shows big.
    pub big_cell_id: Option<String>,
    /// Whether the window is away.
    pub is_window_away: bool,
    /// The saved playlist's path.
    pub saved_playlist_path: Option<String>,
    /// The resolved media-key bindings.
    pub media_key_map: MediaKeyActionMap,
    /// The action ids that cannot run right now. Upstream's
    /// `is_action_available` is an open-world predicate (`available.get(id,
    /// True)`), so an action is available unless it is named here; an empty set
    /// means every action is available.
    pub unavailable_actions: BTreeSet<String>,
}

impl ContextData {
    /// An empty context: no cell, nothing bound.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// The active cell, when it exists.
    #[must_use]
    pub fn active_cell(&self) -> Option<&CellMediaInfo> {
        let active = self.active_cell_id.as_deref()?;
        self.cells.iter().find(|cell| cell.id == active)
    }
}

impl MediaSessionContext for ContextData {
    fn cells(&self) -> &[CellMediaInfo] {
        &self.cells
    }

    fn any_unpaused(&self) -> bool {
        self.any_unpaused
    }

    fn active_cell_id(&self) -> Option<&str> {
        self.active_cell_id.as_deref()
    }

    fn is_single_mode(&self) -> bool {
        self.is_single_mode
    }

    fn big_cell_id(&self) -> Option<&str> {
        self.big_cell_id.as_deref()
    }

    fn media_key_map(&self) -> &MediaKeyActionMap {
        &self.media_key_map
    }

    fn is_action_available(&self, action_id: &str) -> bool {
        !self.unavailable_actions.contains(action_id)
    }

    fn is_window_away(&self) -> bool {
        self.is_window_away
    }

    fn saved_playlist_path(&self) -> Option<&str> {
        self.saved_playlist_path.as_deref()
    }
}

/// Upstream `video_shown_alone`: the one video in sight on its own, `None` with
/// several.
///
/// In Single Mode it is the cell shown big, and only while that cell is still
/// open (upstream's identity check `any(vb is big for vb in video_blocks)`;
/// cells have unique ids here, so the id is the identity). Otherwise it is the
/// only open cell.
#[must_use]
pub fn video_shown_alone<'a>(ctx: &'a dyn MediaSessionContext) -> Option<&'a CellMediaInfo> {
    let cells = ctx.cells();
    if ctx.is_single_mode() {
        let big = ctx.big_cell_id()?;
        return cells.iter().find(|cell| cell.id == big);
    }

    if cells.len() == 1 {
        cells.first()
    } else {
        None
    }
}

/// Python `PurePath.name` for a path string (Python 3.15): the final component,
/// `""` for an empty or root path, `..` kept as a component.
#[must_use]
pub fn python_path_name(path: &str) -> String {
    let mut name = "";
    for component in path.split('/') {
        if component.is_empty() || component == "." {
            continue;
        }
        name = component;
    }
    name.to_owned()
}

/// Python `PurePath.stem` for a path string (Python 3.15's implementation): the
/// name less its last suffix, where the stem must keep at least one non-dot
/// character.
///
/// Recorded cases (unit-tested): `My Vacation.gpls` → `My Vacation`,
/// `.gpls` → `.gpls`, `a.` → `a`, `..` → `..`, `x.tar.gz` → `x.tar`,
/// `...` → `...`. Rust's `Path::file_stem` differs on `..` (and on trailing
/// dots in older versions), which is why upstream's rule is ported rather than
/// delegated.
#[must_use]
pub fn python_path_stem(path: &str) -> String {
    let name = python_path_name(path);
    if let Some(index) = name.rfind('.') {
        let stem = &name[..index];
        if stem.chars().any(|character| character != '.') {
            return stem.to_owned();
        }
    }
    name
}

/// `f"{count:,}"` in English: the count with `,` thousands separators, which is
/// what upstream's `count_txt` produces for the English locale.
#[must_use]
pub fn group_thousands(count: usize) -> String {
    let digits = count.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, character) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(character);
    }
    grouped
}

/// Convert a Control Center scrubber's timestamp (seconds, `positionTime`) to
/// milliseconds: rounded to the nearest millisecond, negative clamped to `0`,
/// and clamped to the duration when one is known.
///
/// `None` for a non-finite value (NaN or an infinity), which the caller answers
/// with [`COMMAND_FAILED`].
#[must_use]
pub fn scrub_position_ms(position_seconds: f64, duration_ms: Option<u64>) -> Option<i64> {
    if !position_seconds.is_finite() {
        return None;
    }
    let mut milliseconds = (position_seconds * 1000.0).round();
    if milliseconds < 0.0 {
        milliseconds = 0.0;
    }
    if let Some(duration) = duration_ms {
        if milliseconds > duration as f64 {
            milliseconds = duration as f64;
        }
    }
    Some(milliseconds as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_keys_are_upstreams_six_in_order() {
        assert_eq!(
            MEDIA_KEYS,
            [
                "Toggle Media Play/Pause",
                "Media Play",
                "Media Pause",
                "Media Stop",
                "Media Next",
                "Media Previous"
            ]
        );
    }

    #[test]
    fn command_methods_map_to_media_keys_in_upstream_order() {
        assert_eq!(COMMAND_TARGETS.len(), 6);
        assert_eq!(
            media_key_for_command("togglePlayPauseCommand"),
            Some(KEY_PLAY_PAUSE)
        );
        assert_eq!(media_key_for_command("playCommand"), Some(KEY_PLAY));
        assert_eq!(media_key_for_command("pauseCommand"), Some(KEY_PAUSE));
        assert_eq!(media_key_for_command("stopCommand"), Some(KEY_STOP));
        assert_eq!(media_key_for_command("nextTrackCommand"), Some(KEY_NEXT));
        assert_eq!(
            media_key_for_command("previousTrackCommand"),
            Some(KEY_PREVIOUS)
        );
        assert_eq!(media_key_for_command("changePlaybackPositionCommand"), None);
    }

    #[test]
    fn playback_state_values_are_the_header_values() {
        assert_eq!(PlaybackStatus::Playing.playback_state(), 1);
        assert_eq!(PlaybackStatus::Paused.playback_state(), 2);
        assert_eq!(PlaybackStatus::Stopped.playback_state(), 3);
        assert_eq!(MEDIA_TYPE_VIDEO, 2);
        assert_eq!(HANDLED, 0);
        assert_eq!(NO_SUCH_CONTENT, 100);
        assert_eq!(COMMAND_FAILED, 200);
        assert_eq!(REFRESH_MS, 1000);
    }

    #[test]
    fn media_state_equality_ignores_the_key_order() {
        let one = MediaState::new(
            PlaybackStatus::Playing,
            "A",
            [KEY_NEXT, KEY_STOP, KEY_PLAY],
        );
        let other = MediaState::new(
            PlaybackStatus::Playing,
            "A",
            [KEY_PLAY, KEY_NEXT, KEY_STOP],
        );
        assert_eq!(one, other);
        assert!(one.has_key(KEY_NEXT));
        assert!(!one.has_key(KEY_PAUSE));
    }

    #[test]
    fn parity_profile_disables_all_eight_unused_commands() {
        let config = MediaSessionConfig::upstream_parity();
        assert_eq!(config.unused_commands().len(), 8);
        assert!(config.unused_commands().contains(&CHANGE_POSITION_COMMAND));
        assert_eq!(config.unused_commands(), &UNUSED_COMMANDS);
    }

    #[test]
    fn production_profile_keeps_the_scrub_command_out_of_the_unused_set() {
        let config = MediaSessionConfig::native_player();
        assert_eq!(config.unused_commands().len(), 7);
        assert!(!config.unused_commands().contains(&CHANGE_POSITION_COMMAND));
        for command in UNUSED_COMMANDS {
            if command != CHANGE_POSITION_COMMAND {
                assert!(config.unused_commands().contains(&command), "{command}");
            }
        }
    }

    #[test]
    fn the_default_profile_is_the_production_one() {
        assert_eq!(MediaSessionConfig::default(), MediaSessionConfig::native_player());
    }

    #[test]
    fn python_stem_matches_the_recorded_python_cases() {
        for (path, stem) in [
            ("/Users/alice/Movies/My Vacation.gpls", "My Vacation"),
            ("My Vacation.gpls", "My Vacation"),
            (".gpls", ".gpls"),
            ("a.", "a"),
            ("a", "a"),
            ("..", ".."),
            ("...", "..."),
            ("x.tar.gz", "x.tar"),
            (".config.json", ".config"),
            ("/a/b/", "b"),
            (".", ""),
            ("", ""),
            ("/", ""),
            ("a..b", "a."),
        ] {
            assert_eq!(python_path_stem(path), stem, "stem of {path:?}");
        }
    }

    #[test]
    fn thousands_grouping_matches_english_number_formatting() {
        assert_eq!(group_thousands(0), "0");
        assert_eq!(group_thousands(40), "40");
        assert_eq!(group_thousands(999), "999");
        assert_eq!(group_thousands(1000), "1,000");
        assert_eq!(group_thousands(1234), "1,234");
        assert_eq!(group_thousands(1_000_000), "1,000,000");
    }

    #[test]
    fn scrub_positions_round_clamp_and_reject_non_finite_values() {
        assert_eq!(scrub_position_ms(1234.56, None), Some(1_234_560));
        assert_eq!(scrub_position_ms(0.0004, None), Some(0));
        assert_eq!(scrub_position_ms(0.0006, None), Some(1));
        assert_eq!(scrub_position_ms(-3.0, None), Some(0));
        assert_eq!(scrub_position_ms(999.0, Some(12_000)), Some(12_000));
        assert_eq!(scrub_position_ms(f64::NAN, None), None);
        assert_eq!(scrub_position_ms(f64::INFINITY, None), None);
        assert_eq!(scrub_position_ms(f64::NEG_INFINITY, Some(10)), None);
    }

    #[test]
    fn default_active_map_binds_the_six_media_keys_to_the_active_cell_actions() {
        let map = MediaKeyActionMap::with_defaults(MediaKeyTargetPolicy::Active);
        assert_eq!(map.lookup(KEY_PLAY_PAUSE), Some("playback.playPause"));
        assert_eq!(map.lookup(KEY_PLAY), Some("playback.play"));
        assert_eq!(map.lookup(KEY_PAUSE), Some("playback.pause"));
        assert_eq!(map.lookup(KEY_STOP), Some("playback.stop"));
        assert_eq!(map.lookup(KEY_NEXT), Some("playback.nextFile"));
        assert_eq!(map.lookup(KEY_PREVIOUS), Some("playback.previousFile"));
    }

    #[test]
    fn all_policy_leaves_toggle_unbound_and_uses_the_all_actions() {
        let map = MediaKeyActionMap::with_defaults(MediaKeyTargetPolicy::All);
        assert_eq!(map.lookup(KEY_PLAY_PAUSE), None);
        assert_eq!(map.lookup(KEY_PLAY), Some("playback.playAll"));
        assert_eq!(map.lookup(KEY_PAUSE), Some("playback.pauseAll"));
        assert_eq!(map.lookup(KEY_NEXT), Some("playback.nextFile"));
    }

    #[test]
    fn overrides_replace_and_clear_bindings_while_missing_keys_keep_defaults() {
        let mut overrides = BTreeMap::new();
        overrides.insert(KEY_PLAY.to_owned(), Some("playback.playAll".to_owned()));
        overrides.insert(KEY_STOP.to_owned(), None);
        let map = MediaKeyActionMap::with_defaults(MediaKeyTargetPolicy::Active)
            .with_overrides(&overrides);
        assert_eq!(map.lookup(KEY_PLAY), Some("playback.playAll"));
        assert_eq!(map.lookup(KEY_STOP), None);
        assert_eq!(map.lookup(KEY_PAUSE), Some("playback.pause"));
        assert!(map.bindings().contains_key(KEY_STOP));
    }

    #[test]
    fn a_cell_named_by_its_title_or_its_file_name() {
        let mut cell = CellMediaInfo {
            uri_name: "clip.mp4".to_owned(),
            ..CellMediaInfo::default()
        };
        assert_eq!(cell.display_name(), "clip.mp4");
        cell.title = " ".to_owned();
        assert_eq!(cell.display_name(), " ", "whitespace is truthy upstream");
        cell.title = "My Vacation".to_owned();
        assert_eq!(cell.display_name(), "My Vacation");
    }
}
