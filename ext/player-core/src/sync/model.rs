//! The vocabulary of multi-video synchronization (P2.4, issue #19): the seek
//! sync modes, the offset hold enum, the commands a user action turns into,
//! the origin tag that stops a broadcast from echoing, and the load-time
//! configuration the playlist carries.
//!
//! Nothing here touches a session. The rules that decide *what* happens live in
//! [`super::control`] (the offset/hold state machine, upstream
//! `widgets/video_block_sync.py`) and [`super::manager`] (upstream
//! `VideoBlocksManager`'s seek-sync methods); [`super::coordinator`] is the one
//! mediator that turns those decisions into [`SyncCommand`]s for the shell.

use serde::{Deserialize, Serialize};

pub use crate::playlist::enums::SeekSyncMode;

/// The largest offset a video may have, in milliseconds (`MAX_OFFSET_MS` in
/// upstream `params/static.py`: 24 hours less a millisecond). Verified against
/// the committed oracle's `constants`.
pub const MAX_OFFSET_MS: i64 = 86_399_999;

/// Where a video is held when the shared time is out of its file.
///
/// Upstream's `SyncHold` (`widgets/video_block_sync.py:87-91`) is an `Enum`
/// built with `auto()`, so its `.name` is what the oracle records and `.value`
/// is an opaque integer: `"WAITING"` and `"ENDED"` are the wire strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncHold {
    /// Before its start, on its first frame.
    Waiting,
    /// Past its end, on its last frame.
    Ended,
}

impl SyncHold {
    /// The `.name` upstream records (`hold.name`).
    pub const fn name(self) -> &'static str {
        match self {
            Self::Waiting => "WAITING",
            Self::Ended => "ENDED",
        }
    }

    /// The hold a wire name names, if it is one of ours.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "WAITING" => Some(Self::Waiting),
            "ENDED" => Some(Self::Ended),
            _ => None,
        }
    }
}

/// A seek step's slot, as the playlist names it (`playlist/seek_step_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SeekSlot {
    /// The short step (`playlist/seek_step_short`, default 5 s).
    Short,
    /// The medium step (`playlist/seek_step_medium`, default 15 s).
    Medium,
    /// The long step (`playlist/seek_step_long`, default 30 s).
    Long,
}

impl SeekSlot {
    /// The playlist setting the slot is read from.
    pub const fn setting_key(self) -> &'static str {
        match self {
            Self::Short => "playlist/seek_step_short",
            Self::Medium => "playlist/seek_step_medium",
            Self::Long => "playlist/seek_step_long",
        }
    }

    /// The slot a wire name names.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "short" => Some(Self::Short),
            "medium" => Some(Self::Medium),
            "long" => Some(Self::Long),
            _ => None,
        }
    }
}

/// The three seek steps, in **seconds** as the playlist stores them
/// (`utils/step_sizes.py:9-13`: "Set in seconds, to the millisecond").
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeekSteps {
    /// `playlist/seek_step_short`, default 5.0 s.
    pub short_s: f64,
    /// `playlist/seek_step_medium`, default 15.0 s.
    pub medium_s: f64,
    /// `playlist/seek_step_long`, default 30.0 s.
    pub long_s: f64,
}

impl Default for SeekSteps {
    fn default() -> Self {
        // `settings.py:221-223`.
        Self {
            short_s: 5.0,
            medium_s: 15.0,
            long_s: 30.0,
        }
    }
}

impl SeekSteps {
    /// How far one step goes, in milliseconds: `round(seconds * 1000)` with
    /// Python's half-to-even rounding (`step_sizes.py:34-40`).
    pub fn step_ms(self, slot: SeekSlot) -> i64 {
        let seconds = match slot {
            SeekSlot::Short => self.short_s,
            SeekSlot::Medium => self.medium_s,
            SeekSlot::Long => self.long_s,
        };
        round_half_even(seconds * 1000.0)
    }
}

/// Python's `round()` for the values these rules produce: half to even.
///
/// `f64::round` rounds half away from zero, which would turn a 12.5-frame step
/// into one millisecond more than upstream does. Every fractional value here
/// (`shift_offset_frames`, `seek_step_ms`) is rounded the way upstream's
/// Python does it.
pub fn round_half_even(value: f64) -> i64 {
    if !value.is_finite() {
        return 0;
    }
    value.round_ties_even() as i64
}

/// The who of a command: a direct user action, or a synchronization
/// broadcast already in flight.
///
/// Sessions never call one another. A user command enters
/// [`super::coordinator::SyncCoordinator::execute`], which plans the target
/// cells and stamps every command it produces with a
/// [`BroadcastToken`]. A sink that reports a state back while applying a
/// broadcast hands the same origin in, and the coordinator records it without
/// broadcasting again — the anti-feedback guarantee proved by
/// `tests/sync_coordinator.rs` with 8 cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandOrigin {
    /// The viewer's own action, or an internal one that never broadcasts.
    Direct,
    /// The command was planned by a broadcast carrying this token.
    SyncBroadcast(BroadcastToken),
}

impl CommandOrigin {
    /// Whether this origin must never start another broadcast.
    pub const fn is_broadcast(self) -> bool {
        matches!(self, Self::SyncBroadcast(_))
    }

    /// The token, when this is a broadcast.
    pub const fn token(self) -> Option<BroadcastToken> {
        match self {
            Self::Direct => None,
            Self::SyncBroadcast(token) => Some(token),
        }
    }
}

/// One broadcast's identity: what a sink echoes back with the state it applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BroadcastToken(pub u64);

/// One per-cell side effect the rules produce, before it is applied.
///
/// The oracle replay drains these into its recording lists
/// (`tests/sync_oracle.rs`); the coordinator turns them into [`SyncCommand`]s
/// for the shell; the bridge serializes them for TS.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SyncEffect {
    /// An absolute seek (`block.seek(ms)`).
    Seek {
        /// The cell.
        cell: String,
        /// Where, in milliseconds.
        position_ms: i64,
    },
    /// A fraction seek (`block.seek_percent(fraction)`).
    SeekPercent {
        /// The cell.
        cell: String,
        /// The fraction of its duration (`0.0`..=`1.0`).
        fraction: f64,
    },
    /// A speed the rules set on the cell (`follow_rate`).
    Rate {
        /// The cell.
        cell: String,
        /// The speed.
        rate: f64,
    },
    /// A play/pause the rules set on the cell (`set_own_pause`).
    Paused {
        /// The cell.
        cell: String,
        /// The state asked for.
        paused: bool,
    },
    /// A note beside the cell's time (`info_change`): "Starts in 0:02",
    /// "Ended", "Sync offset: +0:03".
    Info {
        /// The cell.
        cell: String,
        /// The English text.
        text: String,
    },
    /// The offset shown on the cell's bar (`sync_offset_note_change`); `""`
    /// clears it.
    OffsetNote {
        /// The cell.
        cell: String,
        /// The formatted offset, or `""`.
        text: String,
    },
    /// A playlist setting the action persists (`PlaylistSettings().set`).
    PlaylistSet {
        /// The setting key.
        key: String,
        /// The value, as JSON (enum values are their strings).
        value: serde_json::Value,
    },
    /// A state to send to a view/placement sink (`sync_view`): the synced
    /// part of a picture, by cell.
    View {
        /// The cell.
        cell: String,
        /// The patch.
        patch: ViewPatch,
    },
}

/// The picture fields upstream syncs between cells, as
/// `video_parameters.py:309` defines the set:
/// `VIEW_SYNCED = {"zoom", "anchor", "x", "y", "shift", "zoom_at"}`.
///
/// `aspect_ratio`, `cell_view_mode`, `crop` and `transform` are **not** synced
/// by upstream (they are per-cell parameters): putting them here would sync
/// more than GridPlayer does.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ViewPatch {
    /// The zoom multiplier (`zoom`).
    pub zoom: Option<f64>,
    /// The anchor the zoom grows from (`anchor`), upstream's `VideoAnchor`
    /// value string.
    pub anchor: Option<String>,
    /// The pan on x, as a fraction of the picture (`x`).
    pub x: Option<f64>,
    /// The pan on y, as a fraction of the picture (`y`).
    pub y: Option<f64>,
    /// The shift mode (`shift`), upstream's `VideoShift` value string.
    pub shift: Option<String>,
    /// Whether the zoom grows from where it points (`zoom_at`).
    pub zoom_at: Option<bool>,
}

impl ViewPatch {
    /// Whether the patch changes nothing.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The synchronization settings a playlist carries (`.gpls` `settings`), plus
/// the seek steps the shell needs to turn a key press into milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SyncConfig {
    /// How seeks are synced (`playlist/seek_sync_mode`).
    pub seek_sync_mode: SeekSyncMode,
    /// Whether views are synced (`playlist/view_sync`).
    pub view_sync: bool,
    /// Whether play/pause is synced (`playlist/pause_sync`).
    pub pause_sync: bool,
    /// Whether speed is synced (`playlist/rate_sync`).
    pub rate_sync: bool,
    /// The three seek steps, in seconds.
    pub seek_steps: SeekSteps,
}

impl Default for SyncConfig {
    fn default() -> Self {
        // `settings.py` defaults: every sync off, seeks unsynced.
        Self {
            seek_sync_mode: SeekSyncMode::Disabled,
            view_sync: false,
            pause_sync: false,
            rate_sync: false,
            seek_steps: SeekSteps::default(),
        }
    }
}

/// The settings keys a configuration change persists, in the order upstream
/// writes them (`PLAYLIST_ATTRS`). The `SyncModel` records one
/// [`SyncEffect::PlaylistSet`] per changed key.
pub const SYNC_SETTING_KEYS: &[(&str, &str)] = &[
    ("playlist/seek_sync_mode", "seek_sync_mode"),
    ("playlist/view_sync", "view_sync"),
    ("playlist/pause_sync", "pause_sync"),
    ("playlist/rate_sync", "rate_sync"),
    ("playlist/seek_step_short", "seek_step_short"),
    ("playlist/seek_step_medium", "seek_step_medium"),
    ("playlist/seek_step_long", "seek_step_long"),
];

/// What the viewer (or the shell on the viewer's behalf) asked for.
///
/// Every action enters [`super::coordinator::SyncCoordinator::execute`], which
/// plans the cells it affects. Nothing here calls a session directly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SyncAction {
    /// The viewer played or paused a cell (overlay button, shortcut, menu).
    UserPause {
        /// The cell the viewer touched.
        cell: String,
        /// The state asked for.
        paused: bool,
    },
    /// The viewer sought a cell to a time (a typed time, a slider release).
    UserSeek {
        /// The cell.
        cell: String,
        /// Where, in milliseconds.
        position_ms: i64,
    },
    /// The viewer dragged a seek bar: one seek per move, synced continuously
    /// as upstream's `tests/real_app/scenarios/seek_sync_scrub.py` proves.
    UserScrub {
        /// The cell.
        cell: String,
        /// Where this move goes, in milliseconds.
        position_ms: i64,
    },
    /// A fraction seek of the leader (a percent bar).
    UserSeekPercent {
        /// The cell.
        cell: String,
        /// The fraction.
        fraction: f64,
    },
    /// A relative seek step ("short"/"medium"/"long" seconds, direction ±1).
    UserSeekStep {
        /// The cell.
        cell: String,
        /// The slot.
        slot: SeekSlot,
        /// `1` forward, `-1` back.
        direction: i32,
    },
    /// The viewer changed a cell's speed.
    UserRate {
        /// The cell.
        cell: String,
        /// The speed.
        rate: f64,
    },
    /// The viewer zoomed or moved a cell's picture (synced where `view_sync`).
    UserView {
        /// The cell.
        cell: String,
        /// What changed.
        patch: ViewPatch,
    },
    /// "Sync Others (Zoom and Position)": the patch goes to the others once,
    /// synced or not (`sync_view_single`, `video_blocks.py:720-728`).
    UserViewOnce {
        /// The cell.
        cell: String,
        /// What changed.
        patch: ViewPatch,
    },
    /// "Sync Others (Timecode)": the others to the moment this one is at, by
    /// its time, each as far into its file as its offset says
    /// (`sync_others_time` → `seek_others_timecode`, `video_block.py:1115-1118`,
    /// `video_blocks.py:1105-1106`).
    ///
    /// The leader is not moved (it is already there). Where seeks do not go by
    /// the time, the others get the raw moment with **no** offsets
    /// (`video_blocks.py:595-598`), and a live stream is never sent anywhere.
    UserSeekOthersTimecode {
        /// The cell the viewer is on.
        cell: String,
        /// The moment to send, in milliseconds; `null`/absent means the
        /// leader's own `arriving_time` — which is what upstream's action
        /// computes (`int(length * position)`).
        #[serde(default)]
        position_ms: Option<i64>,
    },
    /// "Seek Others (Percent)": **every** cell, the leader included, to the
    /// same share of its own duration (`sync_others_percent` →
    /// `all_seek_percent` → every block's `seek_percent`,
    /// `video_block.py:1110-1113`, `video_blocks.py:1105,1119`).
    ///
    /// Unlike `Seek Sync (Percent)`, which skips the leader (already on its
    /// way), this one-shot sends **every** cell to the share, the leader
    /// included: that is what upstream's `all_seek_percent` signal is
    /// connected to, and a player already there simply lands where it is.
    UserSeekOthersPercent {
        /// The cell the viewer is on.
        cell: String,
        /// The share of each duration (`0.0`..=`1.0`); `null`/absent means the
        /// leader's own share of its duration (upstream's `self.position`).
        #[serde(default)]
        fraction: Option<f64>,
    },
    /// The viewer chose a seek sync mode.
    SetSeekSyncMode {
        /// The mode.
        mode: SeekSyncMode,
    },
    /// The viewer switched play/pause syncing.
    SetPauseSync {
        /// On or off.
        enabled: bool,
    },
    /// The viewer switched speed syncing.
    SetRateSync {
        /// On or off.
        enabled: bool,
    },
    /// The viewer switched view syncing.
    SetViewSync {
        /// On or off.
        enabled: bool,
    },
    /// The viewer's seek steps changed (settings dialog).
    SetSeekSteps {
        /// The steps, in seconds.
        steps: SeekSteps,
    },
    /// A typed sync offset.
    SetOffset {
        /// The cell.
        cell: String,
        /// The offset, in milliseconds.
        offset_ms: i64,
    },
    /// A quick offset step (`shift_offset`).
    ShiftOffset {
        /// The cell.
        cell: String,
        /// How far, in milliseconds.
        step_ms: i64,
    },
    /// A quick offset step by frames (`shift_offset_frames`).
    ShiftOffsetFrames {
        /// The cell.
        cell: String,
        /// How many frames.
        frames: i64,
    },
    /// One cell's offset back to 0.
    ResetOffset {
        /// The cell.
        cell: String,
    },
    /// Every cell's offset back to 0 (`clear_offsets`).
    ResetAllOffsets,
    /// "Line Up Here": what every video shows now is the same moment.
    LineUpHere,
    /// A frame step landed: the others go where it did
    /// (`sync_frame_step`, plus the pause broadcast the step asks for).
    FrameStep {
        /// The cell.
        cell: String,
    },
    /// The cell's file changed: another file starts at no offset
    /// (`forget_offset`), a reload keeps it (`reloaded`).
    FileChanged {
        /// The cell.
        cell: String,
        /// The file it now plays.
        uri: String,
        /// Whether it is the same file loaded again.
        same_file: bool,
        /// Its duration, when known.
        duration_ms: Option<i64>,
        /// Its own saved rate (the playlist's per-video value).
        rate: Option<f64>,
        /// Its own saved offset (the playlist's per-video value).
        sync_offset_ms: Option<i64>,
    },
    /// A `.gpls` was opened: its synchronization settings and offsets apply
    /// silently, with no seeks, pauses or rate changes (`apply_loaded_...`).
    ApplyLoadedPlaylist {
        /// The settings the file carries.
        config: SyncConfig,
        /// The offsets the file carries, per cell.
        offsets_ms: Vec<(String, i64)>,
    },
}

/// The cell a command goes to, and what it is asked to do.
///
/// One command is one session side effect: the shell applies it through
/// [`super::coordinator::SessionSink`]. The leader is never re-seeked by a
/// broadcast (`test_seek_sync.py`, upstream #164): the only `Seek` a user seek
/// produces for the leader is the leader's own move.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SyncCommand {
    /// `PlayerSession::play`.
    Play {
        /// The cell.
        cell: String,
    },
    /// `PlayerSession::pause`.
    Pause {
        /// The cell.
        cell: String,
    },
    /// `PlayerSession::set_rate`.
    SetRate {
        /// The cell.
        cell: String,
        /// The speed.
        rate: f64,
    },
    /// `PlayerSession::seek_absolute_ms`.
    Seek {
        /// The cell.
        cell: String,
        /// Where, in milliseconds.
        position_ms: i64,
    },
    /// A fraction seek, mapped to the target's own duration by the sink (or
    /// here, before dispatch, when the duration is known).
    SeekPercent {
        /// The cell.
        cell: String,
        /// The fraction of the target's duration.
        fraction: f64,
    },
    /// A view/placement patch for the renderer.
    View {
        /// The cell.
        cell: String,
        /// The patch.
        patch: ViewPatch,
    },
}

impl SyncCommand {
    /// The cell the command is for.
    pub fn cell(&self) -> &str {
        match self {
            Self::Play { cell }
            | Self::Pause { cell }
            | Self::SetRate { cell, .. }
            | Self::Seek { cell, .. }
            | Self::SeekPercent { cell, .. }
            | Self::View { cell, .. } => cell,
        }
    }
}

impl SyncAction {
    /// The cell the action names, if it names one: its own command is the
    /// viewer's, not the broadcast's.
    pub fn cell(&self) -> Option<&str> {
        match self {
            SyncAction::UserPause { cell, .. }
            | SyncAction::UserSeek { cell, .. }
            | SyncAction::UserScrub { cell, .. }
            | SyncAction::UserSeekPercent { cell, .. }
            | SyncAction::UserSeekOthersPercent { cell, .. }
            | SyncAction::UserSeekOthersTimecode { cell, .. }
            | SyncAction::UserSeekStep { cell, .. }
            | SyncAction::UserRate { cell, .. }
            | SyncAction::UserView { cell, .. }
            | SyncAction::UserViewOnce { cell, .. }
            | SyncAction::SetOffset { cell, .. }
            | SyncAction::ShiftOffset { cell, .. }
            | SyncAction::ShiftOffsetFrames { cell, .. }
            | SyncAction::ResetOffset { cell }
            | SyncAction::FrameStep { cell }
            | SyncAction::FileChanged { cell, .. } => Some(cell),
            SyncAction::SetSeekSyncMode { .. }
            | SyncAction::SetPauseSync { .. }
            | SyncAction::SetRateSync { .. }
            | SyncAction::SetViewSync { .. }
            | SyncAction::SetSeekSteps { .. }
            | SyncAction::ResetAllOffsets
            | SyncAction::LineUpHere
            | SyncAction::ApplyLoadedPlaylist { .. } => None,
        }
    }
}

/// A cell known to the coordinator: what it plays and where it is.
///
/// The shell registers one per open session and updates it with
/// [`super::coordinator::SyncCoordinator::observe`] from the engine's reports
/// (`SessionSnapshot` fields), so the coordinator can decide targets without
/// touching libmpv.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CellDescriptor {
    /// The cell id (the same id the shell draws the cell by).
    pub cell: String,
    /// The session id, when it is not the cell's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// The file's duration in milliseconds (`0` until known).
    pub duration_ms: i64,
    /// Where it is now.
    pub position_ms: i64,
    /// Whether it is paused.
    pub is_paused: bool,
    /// Its speed.
    pub rate: f64,
    /// Its offset in milliseconds.
    pub sync_offset_ms: i64,
    /// Whether the player is up (upstream `is_video_initialized`).
    pub is_initialized: bool,
    /// Whether it can seek.
    pub is_seekable: bool,
    /// Whether it is a live stream (never synced: its time is the stream's).
    pub is_live: bool,
    /// Whether single mode keeps it paused out of sight.
    pub is_hidden: bool,
    /// Whether it is a still picture (`is_still`, `video_block.py:467-471`): no
    /// time to it, nothing to seek in.
    #[serde(default)]
    pub is_still: bool,
    /// Whether Play/Pause may change it (upstream `is_pausable`,
    /// `video_block.py:1563-1570`: a still that stays, not yet paused, is not).
    #[serde(default = "is_true")]
    pub is_pausable: bool,
    /// Whether it has video tracks (`bool(video_tracks)`, `video_block.py:1095`):
    /// an audio-only cell's frame step pauses nobody.
    #[serde(default = "is_true")]
    pub has_video: bool,
    /// Milliseconds per frame, for frame-relative offsets.
    pub ms_per_frame: f64,
    /// The file it plays (a load into another file resets its offset).
    pub uri: String,
    /// Its loop's start, if the viewer set one (a cell looping a part of its
    /// own is left to its loop).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_start_ms: Option<i64>,
    /// Its loop's end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_end_ms: Option<i64>,
}

impl CellDescriptor {
    /// A loaded, seekable local file at its start, offset 0, paused.
    pub fn new(cell: impl Into<String>, duration_ms: i64) -> Self {
        Self {
            cell: cell.into(),
            session_id: None,
            duration_ms,
            position_ms: 0,
            is_paused: true,
            rate: 1.0,
            sync_offset_ms: 0,
            is_initialized: true,
            is_seekable: true,
            is_live: false,
            is_hidden: false,
            is_still: false,
            is_pausable: true,
            has_video: true,
            ms_per_frame: 1000.0 / 25.0,
            uri: String::new(),
            loop_start_ms: None,
            loop_end_ms: None,
        }
    }

    /// The session the commands go to (the cell's, unless one is named).
    pub fn session(&self) -> &str {
        self.session_id.as_deref().unwrap_or(&self.cell)
    }
}

/// `#[serde(default = "is_true")]`'s answer: the upstream default for a cell
/// whose descriptor predates the field.
fn is_true() -> bool {
    true
}

/// One engine report, as the coordinator keeps it (a subset of
/// `SessionSnapshot` plus the offset the playlist holds).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CellObservation {
    /// The cell.
    pub cell: String,
    /// The live position, in milliseconds.
    pub position_ms: i64,
    /// The duration, in milliseconds.
    #[serde(default)]
    pub duration_ms: Option<i64>,
    /// Whether it is paused.
    #[serde(default)]
    pub is_paused: Option<bool>,
    /// The speed.
    #[serde(default)]
    pub rate: Option<f64>,
    /// Whether the player is up.
    #[serde(default)]
    pub is_initialized: Option<bool>,
    /// Whether it can seek.
    #[serde(default)]
    pub is_seekable: Option<bool>,
    /// Whether it is live.
    #[serde(default)]
    pub is_live: Option<bool>,
    /// Milliseconds per frame, from the container/estimated fps.
    #[serde(default)]
    pub ms_per_frame: Option<f64>,
}

/// What the coordinator decides, and what the shell applies.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncOutcome {
    /// The session side effects, in the order the rules made them.
    pub commands: Vec<SyncCommand>,
    /// The playlist settings to persist (`PlaylistSettings().set`).
    pub playlist_writes: Vec<(String, serde_json::Value)>,
    /// Notes for the cells' status lines (hold countdown, "Ended", offsets).
    pub notes: Vec<SyncEffect>,
    /// The broadcast the commands belong to, when the action broadcast.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<BroadcastToken>,
    /// The cell the viewer acted on, when the action named one.
    ///
    /// Its own command is the viewer's (**`Direct`**), not the broadcast's: the
    /// leader is never a target of its own action (upstream #164), so a sink
    /// applies it as a direct command and its report is not an echo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Whether a re-entrant broadcast was refused (the anti-feedback guard).
    pub suppressed: bool,
}

impl SyncOutcome {
    /// An outcome that does nothing.
    pub fn none() -> Self {
        Self::default()
    }

    /// A refused re-entrant broadcast.
    pub fn suppressed() -> Self {
        Self {
            suppressed: true,
            ..Self::default()
        }
    }

    /// Whether the outcome has nothing to apply.
    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
            && self.playlist_writes.is_empty()
            && self.notes.is_empty()
    }
}

/// Why an action was refused. The bridge turns these into `{"ok": false}`
/// envelopes; nothing panics.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SyncError {
    /// No cell by that id.
    #[error("no sync cell {0}")]
    UnknownCell(String),
    /// No coordinator for that handle.
    #[error("no sync handle {0}")]
    UnknownHandle(String),
    /// The JSON did not have the shape the bridge expects.
    #[error("bad sync request: {0}")]
    BadRequest(String),
}
