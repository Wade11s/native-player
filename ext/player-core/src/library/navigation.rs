//! Stepping through a cell's list, and what happens when a file ends.
//!
//! Everything here is a **pure reducer**: it takes the cell's list state and
//! an end-of-file report and answers [`ListEffect`] commands. It never
//! touches libmpv, a disk or a clock — [`ListEffect::ScheduleFailAdvance`]
//! tells the caller how long to wait, and the caller schedules it. That is
//! what makes the rules testable without a player, and what keeps a stale
//! event from a replaced file from advancing the new one.
//!
//! The upstream behaviors, each with its source:
//!
//! - **`end_action` at the end of a file** — `gridplayer/widgets/
//!   video_block.py:1995` (`loop_end_action`): `next_file`/`previous_file`/
//!   `shuffle_file` step through the list (or folder), `loop_file` seeks back
//!   to the start and plays, `pause` pauses on the last frame, `stop` stops
//!   with the file loaded, `close` closes the cell.
//! - **`list_end_action` only at the boundary** — `list_navigator.py:197`
//!   (`_is_list_over`): when a step wraps an end of the list **and** this is
//!   the end of a file (`is_end`), `start_over` wraps anyway; `pause`, `stop`
//!   and `close` end it instead. A viewer pressing Next always wraps.
//! - **`list_fail_action`** — `video_block_recovery.py:608-609`: `show_error`
//!   leaves the error up; `play_next` starts a `list_fail_wait_sec * 1000`
//!   timer and then steps on (immediately when the wait is 0). Missing items
//!   are skipped at most `MAX_MISSING_FILES` in a row, so one corrupt file can
//!   never hang the rotation.
//! - **A stale end event is ignored** — the session's `load_generation` must
//!   match the generation the event was reported for (SPEC §7.7); the engine
//!   already counts these, and this layer reports them as
//!   [`ListEffect::IgnoreStaleEnd`].
//! - **Short files** — mpv reports time in 200 ms steps (`player.py:2224`,
//!   `_follow_time`: "only one in 200 ms is sent on"), so a file shorter than
//!   that can end before any position is reported, and a loop's wrap cannot be
//!   inferred from a position going backwards. `is_short_file` marks the
//!   report; the action is taken anyway (a short file's end is a real end),
//!   and a loop seeks to the start rather than trusting a time delta.
//!
//! ## What a cell keeps when it plays another file
//!
//! Upstream `video_block_navigation.py:724` (`switch_to`) keeps the cell and
//! its settings, and drops what was set to fit **that** file: the A-B loop,
//! the sync offset, the position, the audio and subtitle delays, the external
//! audio and subtitle files picked for it, and the title. The
//! [`carried_item_settings`] table is that rule, and the test asserts every
//! line of it.

use serde::{Deserialize, Serialize};

use crate::playlist::enums::{FolderKinds, ListEndAction, ListFailAction, VideoEndAction};
use crate::playlist::model::MediaList;

use super::extensions::MediaKind;
use super::list::{
    ListPlace, PlayItem, ShuffleBag, Step, items_of_list, items_of_scan, list_neighbour, list_place,
};
use super::scan::FolderScan;

/// The value of `MPV_END_FILE_REASON_EOF` (`mpv/client.h:1472`, mirrored in
/// `src/ffi/abi.rs` for the ABI test).
pub const END_FILE_REASON_EOF: i32 = 0;

/// How short a file may be before its position reports are useless for
/// telling a loop's wrap (`player.py:2224`: positions are sent at most once
/// per 200 ms).
pub const SHORT_FILE_GUARD_MS: i64 = 200;

/// Why a file ended, as `mpv_end_file_reason` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndFileReason {
    /// The file played to its end (`MPV_END_FILE_REASON_EOF`, 0).
    Eof,
    /// Stopped by a command (`MPV_END_FILE_REASON_STOP`, 2).
    Stop,
    /// The player is quitting (`MPV_END_FILE_REASON_QUIT`, 3).
    Quit,
    /// Playback failed (`MPV_END_FILE_REASON_ERROR`, 4).
    Error,
    /// A redirect was followed (`MPV_END_FILE_REASON_REDIRECT`, 5).
    Redirect,
}

impl EndFileReason {
    /// The mpv numeric value.
    pub const fn as_code(self) -> i32 {
        match self {
            Self::Eof => 0,
            Self::Stop => 2,
            Self::Quit => 3,
            Self::Error => 4,
            Self::Redirect => 5,
        }
    }

    /// The reason a numeric value names, or `None` for one this build does
    /// not know.
    pub const fn from_code(code: i32) -> Option<Self> {
        match code {
            END_FILE_REASON_EOF => Some(Self::Eof),
            2 => Some(Self::Stop),
            3 => Some(Self::Quit),
            4 => Some(Self::Error),
            5 => Some(Self::Redirect),
            _ => None,
        }
    }

    /// The reason as the bridge reports it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Eof => "eof",
            Self::Stop => "stop",
            Self::Quit => "quit",
            Self::Error => "error",
            Self::Redirect => "redirect",
        }
    }
}

/// One command a list transition asks the player for.
///
/// The executor maps each onto existing `PlayerEngine` session commands
/// (`createSession`/`closeSession`, `play`, `pause`, `stop`, `seekAbsolute`)
/// — see `docs/decisions/0008-local-intake-and-lists.md` for the mapping and
/// the seam.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ListEffect {
    /// Load `uri` into the cell (closing and reopening its session) and start
    /// it: `start_index` is the item's place on the list, kept as the cell's
    /// `list_index`.
    LoadPath {
        /// The cell.
        cell_id: String,
        /// The absolute path or list item URI (never a streaming URL).
        uri: String,
        /// The place on the list the loaded item has.
        start_index: i64,
        /// Whether the item came from a playlist list (its key and title are
        /// the list's).
        is_list_item: bool,
    },
    /// Start (or resume) playback.
    Play {
        /// The cell.
        cell_id: String,
    },
    /// Pause, holding the last frame.
    Pause {
        /// The cell.
        cell_id: String,
    },
    /// Stop playback, keeping the file loaded.
    Stop {
        /// The cell.
        cell_id: String,
    },
    /// Seek to the start of the file (the A-B loop's start once P2.1 lands;
    /// `0` in this phase).
    SeekZero {
        /// The cell.
        cell_id: String,
    },
    /// Close the cell's video.
    CloseCell {
        /// The cell.
        cell_id: String,
    },
    /// Show a non-blocking notice (never a modal dialog).
    Notify {
        /// The cell.
        cell_id: String,
        /// `"error"`, `"warning"` or `"info"`.
        severity: String,
        /// A stable code (`list-item-failed`, `no-other-files`, …).
        code: String,
        /// What to say, in the user's words.
        message: String,
    },
    /// Advance to the next item after `after_ms`; the caller schedules it.
    ScheduleFailAdvance {
        /// The cell.
        cell_id: String,
        /// How long the error stays up first.
        after_ms: u64,
    },
    /// The end event belonged to a file the cell no longer plays: ignored.
    IgnoreStaleEnd {
        /// The cell.
        cell_id: String,
    },
}

/// What a file's end reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndFileInput {
    /// The cell.
    pub cell_id: String,
    /// The generation the event was reported for.
    pub load_generation: u64,
    /// The generation the cell is on now.
    pub current_generation: u64,
    /// Why mpv ended the file.
    pub reason: EndFileReason,
    /// mpv's `end-file` `eof_reached` equivalent: whether the file played out.
    pub eof_reached: bool,
    /// The position reported with the end, in milliseconds.
    pub time_pos_ms: i64,
    /// The file's duration, in milliseconds (`0` where unknown).
    pub duration_ms: i64,
}

impl EndFileInput {
    /// Whether the file is short enough that position reports cannot be
    /// trusted (see [`SHORT_FILE_GUARD_MS`]).
    pub fn is_short_file(&self) -> bool {
        self.duration_ms > 0 && self.duration_ms < SHORT_FILE_GUARD_MS
    }
}

/// What the reducer decided.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EndFileOutcome {
    /// The commands to run, in order.
    pub effects: Vec<ListEffect>,
    /// The end belonged to a replaced file and nothing was done.
    pub is_stale: bool,
    /// The file was shorter than a position report interval.
    pub is_short_file: bool,
}

/// One cell's list: the items it steps through and where it is on them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellListState {
    /// The cell's id.
    pub cell_id: String,
    /// The playlist list the items came from, when they did (`None` for the
    /// files of the cell's folder).
    pub list_id: Option<String>,
    /// The items, in play order.
    pub items: Vec<PlayItem>,
    /// The item playing, when the cell is on one.
    pub list_index: Option<i64>,
    /// What the cell does when a file ends.
    pub end_action: VideoEndAction,
    /// What it does when its list has been played through.
    pub list_end_action: ListEndAction,
    /// What it does when an item will not play.
    pub list_fail_action: ListFailAction,
    /// How long the error shows before the next item, in seconds.
    pub list_fail_wait_sec: i64,
    /// Whether the first item is picked at random.
    pub is_start_random: bool,
    /// The random order, kept for the cell's life.
    pub shuffle: ShuffleBag,
}

impl CellListState {
    /// A cell stepping through an explicit playlist list.
    pub fn from_list(cell_id: impl Into<String>, list: &MediaList) -> Self {
        Self {
            cell_id: cell_id.into(),
            list_id: Some(list.id.to_string()),
            items: items_of_list(list),
            list_index: Some(0),
            end_action: VideoEndAction::NextFile,
            list_end_action: ListEndAction::StartOver,
            list_fail_action: ListFailAction::PlayNext,
            list_fail_wait_sec: 2,
            is_start_random: false,
            shuffle: ShuffleBag::default(),
        }
    }

    /// A cell stepping through the files of its folder (the folder-scan
    /// fallback of SPEC §7.12).
    pub fn from_scan(
        cell_id: impl Into<String>,
        scan: &FolderScan,
        kinds: &[MediaKind],
        current: &str,
    ) -> Self {
        let items = items_of_scan(scan, kinds);
        let list_index = items.iter().position(|item| item.uri == current);

        Self {
            cell_id: cell_id.into(),
            list_id: None,
            items,
            list_index: list_index.map(|index| index as i64),
            end_action: VideoEndAction::NextFile,
            list_end_action: ListEndAction::StartOver,
            list_fail_action: ListFailAction::PlayNext,
            list_fail_wait_sec: 2,
            is_start_random: false,
            shuffle: ShuffleBag::default(),
        }
    }

    /// The URI playing now.
    pub fn current_uri(&self) -> Option<&str> {
        self.list_index
            .and_then(|index| usize::try_from(index).ok())
            .and_then(|index| self.items.get(index))
            .map(|item| item.uri.as_str())
    }

    /// The item playing now.
    pub fn current_item(&self) -> Option<&PlayItem> {
        self.list_index
            .and_then(|index| usize::try_from(index).ok())
            .and_then(|index| self.items.get(index))
    }

    /// Where the cell is on its list.
    pub fn place(&self) -> ListPlace {
        let uri = self.current_uri().unwrap_or_default();
        let key = self.current_item().and_then(|item| item.list_item_key);

        list_place(&self.items, uri, self.list_index, key)
    }

    /// The scope a shuffle is kept for: a list change or a folder change
    /// starts its order over.
    pub fn shuffle_scope(&self) -> String {
        match self.list_id.as_ref() {
            Some(list_id) => format!("list:{list_id}"),
            None => {
                let folder = self
                    .items
                    .first()
                    .and_then(|item| std::path::Path::new(&item.uri).parent())
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_default();
                format!("folder:{folder}")
            }
        }
    }
}

/// What a step decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepOutcome {
    /// The item at this place is next.
    Applied {
        /// Its place on the list.
        index: usize,
    },
    /// The list has been played through and this is what is done instead.
    EndOfList {
        /// The action set on the cell.
        action: ListEndAction,
    },
    /// There was nothing to step to (every item around is gone).
    Nothing,
}

/// Step through the cell's items — the pure port of upstream's
/// `FolderNavigator._take_step` and `ListNavigator.step`.
///
/// `is_end` is true when the **end of the file** asked for the step, which is
/// the only case `list_end_action` applies to; a viewer pressing Next always
/// wraps.
pub fn step(
    state: &mut CellListState,
    step: Step,
    is_end: bool,
    exists: &dyn Fn(&PlayItem) -> bool,
) -> StepOutcome {
    if state.items.is_empty() {
        return StepOutcome::Nothing;
    }

    let place = state.place();

    match step {
        Step::Next | Step::Previous => {
            let direction = if step == Step::Next { 1 } else { -1 };
            let (found, is_round) = list_neighbour(&state.items, place, direction, exists);

            let Some(index) = found else {
                return StepOutcome::Nothing;
            };

            if is_end && is_round && state.list_end_action != ListEndAction::StartOver {
                return StepOutcome::EndOfList {
                    action: state.list_end_action,
                };
            }

            StepOutcome::Applied { index }
        }
        Step::Random | Step::Back => {
            let files: Vec<String> = state.items.iter().map(|item| item.uri.clone()).collect();
            let current = state.current_uri().unwrap_or_default().to_owned();
            let scope = state.shuffle_scope();
            state.shuffle.sync(&scope, &files, &current);

            // Borrow the items and the bag apart: the bag changes, the
            // items are only read by the "is it still there" test.
            let items = &state.items;
            let is_there = |uri: &str| {
                items
                    .iter()
                    .find(|item| item.uri == uri)
                    .is_some_and(exists)
            };

            let picked = if step == Step::Random {
                if is_end
                    && state.shuffle.is_round_over()
                    && state.list_end_action != ListEndAction::StartOver
                {
                    return StepOutcome::EndOfList {
                        action: state.list_end_action,
                    };
                }

                state.shuffle.next(&Default::default(), &is_there)
            } else {
                // Upstream `_shuffle_step` (`list_navigator.py:220`):
                // `key = bag.previous(exists=exists) or current` — with
                // nothing played before (or every earlier pick gone), the
                // item playing starts over instead of a spurious "nothing on
                // the list".
                state
                    .shuffle
                    .previous(&is_there)
                    .or_else(|| state.current_uri().map(str::to_owned))
            };

            match picked {
                Some(uri) => state
                    .items
                    .iter()
                    .position(|item| item.uri == uri)
                    .map_or(StepOutcome::Nothing, |index| StepOutcome::Applied { index }),
                None => StepOutcome::Nothing,
            }
        }
    }
}

/// The effects that put item `index` in the cell.
fn load_effects(state: &mut CellListState, index: usize) -> Vec<ListEffect> {
    let cell_id = state.cell_id.clone();
    let Some(item) = state.items.get(index).cloned() else {
        return Vec::new();
    };

    state.list_index = Some(index as i64);

    vec![
        ListEffect::LoadPath {
            cell_id: cell_id.clone(),
            uri: item.uri,
            start_index: index as i64,
            is_list_item: item.list_item_key.is_some(),
        },
        ListEffect::Play { cell_id },
    ]
}

/// The effects that put an item in the cell.
fn effects_for(state: &mut CellListState, outcome: StepOutcome) -> Vec<ListEffect> {
    let cell_id = state.cell_id.clone();

    match outcome {
        StepOutcome::Applied { index } => load_effects(state, index),
        StepOutcome::EndOfList { action } => match action {
            // `step` already wraps for `start_over`; reached only if a future
            // caller hands one over, and then the first item is what plays.
            ListEndAction::StartOver => load_effects(state, 0),
            ListEndAction::Pause => vec![ListEffect::Pause { cell_id }],
            ListEndAction::Stop => vec![ListEffect::Stop { cell_id }],
            ListEndAction::Close => vec![ListEffect::CloseCell { cell_id }],
        },
        StepOutcome::Nothing => {
            // Upstream's own words: `folder_navigator.py` "No other files to
            // play here", `list_navigator`/`video_block_navigation` "Nothing
            // on the list to play".
            let message = if state.list_id.is_some() {
                "Nothing on the list to play"
            } else {
                "No other files to play here"
            };

            vec![ListEffect::Notify {
                cell_id,
                severity: "warning".to_owned(),
                code: "no-next-file".to_owned(),
                message: message.to_owned(),
            }]
        }
    }
}

/// The reducer: what a cell does when a file ends.
pub fn on_end_file(
    state: &mut CellListState,
    input: &EndFileInput,
    exists: &dyn Fn(&PlayItem) -> bool,
) -> EndFileOutcome {
    let cell_id = state.cell_id.clone();
    let is_short_file = input.is_short_file();

    // A stale end is a file the cell no longer plays (it was replaced while
    // its end was on its way): nothing may be advanced by it.
    if input.load_generation != input.current_generation {
        return EndFileOutcome {
            effects: vec![ListEffect::IgnoreStaleEnd { cell_id }],
            is_stale: true,
            is_short_file,
        };
    }

    let effects = match input.reason {
        EndFileReason::Error => return fail_effects(state, is_short_file),
        EndFileReason::Eof => {
            match state.end_action {
                VideoEndAction::LoopFile => {
                    // A short file's position never settled, so a loop goes
                    // to the start rather than trusting it.
                    vec![
                        ListEffect::SeekZero {
                            cell_id: cell_id.clone(),
                        },
                        ListEffect::Play { cell_id },
                    ]
                }
                VideoEndAction::Pause => vec![ListEffect::Pause { cell_id }],
                VideoEndAction::Stop => vec![ListEffect::Stop { cell_id }],
                VideoEndAction::Close => vec![ListEffect::CloseCell { cell_id }],
                VideoEndAction::NextFile => {
                    let outcome = step(state, Step::Next, true, exists);
                    effects_for(state, outcome)
                }
                VideoEndAction::PreviousFile => {
                    let outcome = step(state, Step::Previous, true, exists);
                    effects_for(state, outcome)
                }
                VideoEndAction::ShuffleFile => {
                    let outcome = step(state, Step::Random, true, exists);
                    effects_for(state, outcome)
                }
            }
        }
        // Stopped, quitting or redirected: not the file playing out.
        EndFileReason::Stop | EndFileReason::Quit | EndFileReason::Redirect => Vec::new(),
    };

    EndFileOutcome {
        effects,
        is_stale: false,
        is_short_file,
    }
}

/// What a cell does when an item will not play (`list_fail_action`).
fn fail_effects(state: &mut CellListState, is_short_file: bool) -> EndFileOutcome {
    let cell_id = state.cell_id.clone();
    let title = state
        .current_item()
        .map(PlayItem::display_title)
        .unwrap_or_default();

    let mut effects = vec![ListEffect::Notify {
        cell_id: cell_id.clone(),
        severity: "error".to_owned(),
        code: "list-item-failed".to_owned(),
        message: format!("Could not play {title}"),
    }];

    // `show_error` leaves the error up; `play_next` counts down and steps on
    // (immediately when the wait is 0).
    if state.list_fail_action == ListFailAction::PlayNext {
        effects.push(ListEffect::ScheduleFailAdvance {
            cell_id,
            after_ms: u64::try_from(state.list_fail_wait_sec.max(0))
                .unwrap_or(0)
                .saturating_mul(1000),
        });
    }

    EndFileOutcome {
        effects,
        is_stale: false,
        is_short_file,
    }
}

/// The step taken when [`ListEffect::ScheduleFailAdvance`] fires: along the
/// list the way it goes by itself (`video_block_recovery.py:628 (`_skip`)`).
pub fn fail_advance(
    state: &mut CellListState,
    exists: &dyn Fn(&PlayItem) -> bool,
) -> Vec<ListEffect> {
    let outcome = match state.end_action {
        VideoEndAction::PreviousFile => step(state, Step::Previous, true, exists),
        VideoEndAction::ShuffleFile => step(state, Step::Random, true, exists),
        _ => step(state, Step::Next, true, exists),
    };

    effects_for(state, outcome)
}

/// A cell loaded with `paths`, starting at `start_index`: the state and the
/// effects that put the first item in the cell.
///
/// This is the "all of these in this cell, as a list" action the intake plan
/// asks for (`one_cell`, or a folder played in the cell it was dropped on):
/// the caller builds the state once, then steps it with [`next_file`] and
/// [`on_end_file`].
pub fn load_items_in_cell(
    cell_id: impl Into<String>,
    items: Vec<PlayItem>,
    start_index: i64,
) -> (CellListState, Vec<ListEffect>) {
    let start = start_index.clamp_signed(items.len() as i64);

    let mut state = CellListState {
        cell_id: cell_id.into(),
        list_id: None,
        items,
        list_index: Some(start as i64),
        end_action: VideoEndAction::NextFile,
        list_end_action: ListEndAction::StartOver,
        list_fail_action: ListFailAction::PlayNext,
        list_fail_wait_sec: 2,
        is_start_random: false,
        shuffle: ShuffleBag::default(),
    };

    let effects = load_effects(&mut state, start);
    (state, effects)
}

/// A signed start index clamped into `0..count` (a saved playlist's index may
/// be out of range after its list was edited).
trait ClampSigned {
    /// The value clamped into `0..count`; `0` for an empty list.
    fn clamp_signed(self, count: i64) -> usize;
}

impl ClampSigned for i64 {
    fn clamp_signed(self, count: i64) -> usize {
        if count <= 0 {
            return 0;
        }
        self.clamp(0, count - 1) as usize
    }
}

/// The viewer's Next (`navigation.next`): always wraps, never ends the list,
/// and steps back through the shuffle when the cell plays at random.
pub fn next_file(state: &mut CellListState, exists: &dyn Fn(&PlayItem) -> bool) -> Vec<ListEffect> {
    let step = if state.end_action == VideoEndAction::ShuffleFile {
        Step::Random
    } else {
        Step::Next
    };
    let outcome = self::step(state, step, false, exists);
    effects_for(state, outcome)
}

/// The viewer's Previous (`navigation.previous`): back through the shuffle
/// when the cell plays at random, else the item before.
///
/// Upstream has **no restart-if-played threshold**: `Previous` always steps
/// to the previous file (`params/actions.py:202`,
/// `video_block_navigation.py:151`; `git grep -n "restart"` over upstream's
/// player finds only mpv's own playback restart handling). [`previous_policy`]
/// records that, and the optional threshold is `None` for parity.
pub fn previous_file(
    state: &mut CellListState,
    exists: &dyn Fn(&PlayItem) -> bool,
) -> Vec<ListEffect> {
    let step = if state.end_action == VideoEndAction::ShuffleFile {
        Step::Back
    } else {
        Step::Previous
    };
    let outcome = self::step(state, step, false, exists);
    effects_for(state, outcome)
}

/// A random file (`navigation.shuffle`).
pub fn play_random_file(
    state: &mut CellListState,
    exists: &dyn Fn(&PlayItem) -> bool,
) -> Vec<ListEffect> {
    let outcome = self::step(state, Step::Random, false, exists);
    effects_for(state, outcome)
}

/// Whether Previous restarts the file or steps back.
///
/// Upstream never restarts (see [`previous_file`]): the threshold is
/// `None`, and a phase that wants the other behavior can set one. Documented
/// here so a later issue does not have to guess which behavior is the port.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreviousPolicy {
    /// Restart the file instead of stepping back once more than this many
    /// seconds have played. `None` (upstream's behavior): always step back.
    pub restart_after_sec: Option<f64>,
}

/// Upstream parity: no restart threshold.
pub const PREVIOUS_POLICY: PreviousPolicy = PreviousPolicy {
    restart_after_sec: None,
};

/// What is dropped with the file that was playing, and what the new one
/// starts with — upstream `video_block_navigation.py:724` (`switch_to`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CarriedItemSettings {
    /// The position the new file starts at.
    pub current_position_ms: i64,
    /// The A-B loop is dropped.
    pub clear_loop: bool,
    /// The seek-sync offset is forgotten.
    pub forget_sync_offset: bool,
    /// The audio delay the old file needed is dropped.
    pub audio_delay_ms: i64,
    /// The subtitle delay the old file needed is dropped.
    pub subtitle_delay_ms: i64,
    /// External audio picked for the old file is dropped.
    pub drop_external_audio: bool,
    /// External subtitles picked for the old file are dropped.
    pub drop_external_subtitles: bool,
    /// The title goes with the item (it is the new item's).
    pub clear_title: bool,
    /// How the new file starts.
    pub playback_state: &'static str,
}

/// The settings a cell keeps when it plays another file: everything else
/// (volume, mute, rate, view mode, aspect, crop, zoom, transform,
/// deinterlace, picture effects, audio/subtitle selection and style, the end
/// actions, folder kinds and recursion) stays as it was.
///
/// Upstream `switch_to` keeps the cell's `video_params` and resets these
/// fields on it; the list is the same and the test asserts it line by line
/// against the source.
pub fn carried_item_settings() -> CarriedItemSettings {
    CarriedItemSettings {
        current_position_ms: 0,
        clear_loop: true,
        forget_sync_offset: true,
        audio_delay_ms: 0,
        subtitle_delay_ms: 0,
        drop_external_audio: true,
        drop_external_subtitles: true,
        clear_title: true,
        playback_state: "playing",
    }
}

/// Which folder kinds a fresh folder scan keeps for the cell (upstream
/// `scan_rules` + `cell_kinds`).
pub fn scan_kinds(folder_kinds: FolderKinds) -> Vec<MediaKind> {
    use MediaKind::{Audio, Picture, Video};

    match folder_kinds {
        FolderKinds::Same | FolderKinds::Videos => vec![Video],
        FolderKinds::Music => vec![Audio],
        FolderKinds::Pictures => vec![Picture],
        FolderKinds::VideosMusic => vec![Video, Audio],
        FolderKinds::VideosPictures => vec![Video, Picture],
        FolderKinds::MusicPictures => vec![Audio, Picture],
        FolderKinds::Everything => MediaKind::ALL.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playlist::model::{Extra, ListItem, MediaList};

    fn media_list(uris: &[&str]) -> MediaList {
        let mut list: MediaList = serde_json::from_str(
            r#"{"id": "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb", "name": "", "items": []}"#,
        )
        .expect("a minimal list");

        list.items = uris
            .iter()
            .enumerate()
            .map(|(index, uri)| ListItem {
                uri: (*uri).to_owned(),
                title: None,
                duration_ms: None,
                group: None,
                http_headers: None,
                shape: None,
                is_added: false,
                is_renamed: false,
                details: None,
                key: index as i64,
                extra: Extra::new(),
            })
            .collect();

        list
    }

    fn state(uris: &[&str]) -> CellListState {
        CellListState::from_list("cell-1", &media_list(uris))
    }

    fn eof(cell: &CellListState) -> EndFileInput {
        EndFileInput {
            cell_id: cell.cell_id.clone(),
            load_generation: 1,
            current_generation: 1,
            reason: EndFileReason::Eof,
            eof_reached: true,
            time_pos_ms: 1000,
            duration_ms: 5000,
        }
    }

    #[test]
    fn every_end_action_has_its_effect() {
        let all = |_: &PlayItem| true;

        let cases: [(VideoEndAction, Vec<ListEffect>); 7] = [
            (
                VideoEndAction::LoopFile,
                vec![
                    ListEffect::SeekZero {
                        cell_id: "cell-1".to_owned(),
                    },
                    ListEffect::Play {
                        cell_id: "cell-1".to_owned(),
                    },
                ],
            ),
            (
                VideoEndAction::Pause,
                vec![ListEffect::Pause {
                    cell_id: "cell-1".to_owned(),
                }],
            ),
            (
                VideoEndAction::Stop,
                vec![ListEffect::Stop {
                    cell_id: "cell-1".to_owned(),
                }],
            ),
            (
                VideoEndAction::Close,
                vec![ListEffect::CloseCell {
                    cell_id: "cell-1".to_owned(),
                }],
            ),
            (
                VideoEndAction::NextFile,
                vec![
                    ListEffect::LoadPath {
                        cell_id: "cell-1".to_owned(),
                        uri: "/media/b.mp4".to_owned(),
                        start_index: 1,
                        is_list_item: true,
                    },
                    ListEffect::Play {
                        cell_id: "cell-1".to_owned(),
                    },
                ],
            ),
            (
                VideoEndAction::PreviousFile,
                vec![
                    ListEffect::LoadPath {
                        cell_id: "cell-1".to_owned(),
                        uri: "/media/c.mp4".to_owned(),
                        start_index: 2,
                        is_list_item: true,
                    },
                    ListEffect::Play {
                        cell_id: "cell-1".to_owned(),
                    },
                ],
            ),
            (
                VideoEndAction::ShuffleFile,
                vec![], // random: the target is the bag's pick, asserted below
            ),
        ];

        for (action, expected) in cases {
            let mut cell = state(&["/media/a.mp4", "/media/b.mp4", "/media/c.mp4"]);
            cell.end_action = action;
            let input = eof(&cell);
            let outcome = on_end_file(&mut cell, &input, &all);

            if action == VideoEndAction::ShuffleFile {
                assert!(
                    matches!(outcome.effects.first(), Some(ListEffect::LoadPath { .. })),
                    "shuffle_file loads an item"
                );
                assert_eq!(outcome.effects.len(), 2);
            } else {
                assert_eq!(outcome.effects, expected, "{action:?}");
            }
        }
    }

    #[test]
    fn every_list_end_action_at_the_last_item() {
        let all = |_: &PlayItem| true;

        let cases = [
            (
                ListEndAction::StartOver,
                vec![
                    ListEffect::LoadPath {
                        cell_id: "cell-1".to_owned(),
                        uri: "/media/a.mp4".to_owned(),
                        start_index: 0,
                        is_list_item: true,
                    },
                    ListEffect::Play {
                        cell_id: "cell-1".to_owned(),
                    },
                ],
            ),
            (
                ListEndAction::Pause,
                vec![ListEffect::Pause {
                    cell_id: "cell-1".to_owned(),
                }],
            ),
            (
                ListEndAction::Stop,
                vec![ListEffect::Stop {
                    cell_id: "cell-1".to_owned(),
                }],
            ),
            (
                ListEndAction::Close,
                vec![ListEffect::CloseCell {
                    cell_id: "cell-1".to_owned(),
                }],
            ),
        ];

        for (action, expected) in cases {
            let mut cell = state(&["/media/a.mp4", "/media/b.mp4", "/media/c.mp4"]);
            cell.end_action = VideoEndAction::NextFile;
            cell.list_end_action = action;
            cell.list_index = Some(2);

            let input = eof(&cell);
            let outcome = on_end_file(&mut cell, &input, &all);
            assert_eq!(outcome.effects, expected, "{action:?}");
        }
    }

    #[test]
    fn shuffle_previous_with_no_history_restarts_the_current_file() {
        let all = |_: &PlayItem| true;
        let mut cell = state(&["/media/a.mp4", "/media/b.mp4", "/media/c.mp4"]);
        cell.end_action = VideoEndAction::ShuffleFile;
        cell.list_index = Some(1);

        // Upstream `_shuffle_step`: `bag.previous(exists=exists) or current`.
        // Nothing was played before this file, so Previous restarts it — no
        // warning, no other item.
        let effects = previous_file(&mut cell, &all);
        assert_eq!(
            effects,
            vec![
                ListEffect::LoadPath {
                    cell_id: "cell-1".to_owned(),
                    uri: "/media/b.mp4".to_owned(),
                    start_index: 1,
                    is_list_item: true,
                },
                ListEffect::Play {
                    cell_id: "cell-1".to_owned(),
                },
            ]
        );
    }

    #[test]
    fn shuffle_previous_on_an_empty_list_still_says_nothing_to_play() {
        let all = |_: &PlayItem| true;
        let mut cell = state(&[]);
        cell.end_action = VideoEndAction::ShuffleFile;

        // No current item at all: there is nothing to restart.
        let effects = previous_file(&mut cell, &all);
        assert!(matches!(
            effects.as_slice(),
            [ListEffect::Notify { code, message, .. }]
                if code == "no-next-file" && message == "Nothing on the list to play"
        ));
    }

    #[test]
    fn a_viewers_next_wraps_whatever_the_list_end_action_says() {
        let all = |_: &PlayItem| true;
        let mut cell = state(&["/media/a.mp4", "/media/b.mp4"]);
        cell.list_end_action = ListEndAction::Stop;
        cell.list_index = Some(1);

        let effects = next_file(&mut cell, &all);
        assert!(matches!(
            effects.first(),
            Some(ListEffect::LoadPath { start_index: 0, .. })
        ));
    }

    #[test]
    fn show_error_keeps_the_error_and_play_next_counts_down() {
        let all = |_: &PlayItem| true;
        let mut cell = state(&["/media/a.mp4", "/media/b.mp4"]);

        let mut input = eof(&cell);
        input.reason = EndFileReason::Error;

        let outcome = on_end_file(&mut cell, &input, &all);
        assert!(matches!(
            outcome.effects.first(),
            Some(ListEffect::Notify { severity, code, .. })
                if severity == "error" && code == "list-item-failed"
        ));
        assert!(matches!(
            outcome.effects.last(),
            Some(ListEffect::ScheduleFailAdvance { after_ms: 2000, .. })
        ));

        cell.list_fail_action = ListFailAction::ShowError;
        let outcome = on_end_file(&mut cell, &input, &all);
        assert_eq!(outcome.effects.len(), 1, "no advance for show_error");
    }

    #[test]
    fn a_zero_wait_advances_at_once_and_a_failed_step_skips_broken_items() {
        let only_b_and_c = |item: &PlayItem| !item.uri.ends_with("a.mp4");
        let mut cell = state(&["/media/a.mp4", "/media/b.mp4", "/media/c.mp4"]);
        cell.list_fail_wait_sec = 0;
        cell.list_index = Some(0);

        let mut input = eof(&cell);
        input.reason = EndFileReason::Error;
        let outcome = on_end_file(&mut cell, &input, &only_b_and_c);
        assert!(matches!(
            outcome.effects.last(),
            Some(ListEffect::ScheduleFailAdvance { after_ms: 0, .. })
        ));

        let effects = fail_advance(&mut cell, &only_b_and_c);
        assert!(matches!(
            effects.first(),
            Some(ListEffect::LoadPath { start_index: 1, .. })
        ));
    }

    #[test]
    fn a_stale_end_is_ignored() {
        let all = |_: &PlayItem| true;
        let mut cell = state(&["/media/a.mp4", "/media/b.mp4"]);
        let mut input = eof(&cell);
        input.current_generation = 9;

        let outcome = on_end_file(&mut cell, &input, &all);
        assert!(outcome.is_stale);
        assert_eq!(
            outcome.effects,
            vec![ListEffect::IgnoreStaleEnd {
                cell_id: "cell-1".to_owned()
            }]
        );
        assert_eq!(cell.list_index, Some(0), "the cell did not move");
    }

    #[test]
    fn a_short_file_is_marked_and_still_acts() {
        let all = |_: &PlayItem| true;
        let mut cell = state(&["/media/a.mp4"]);
        cell.end_action = VideoEndAction::LoopFile;

        let mut input = eof(&cell);
        input.duration_ms = 120;
        input.time_pos_ms = 0;

        let outcome = on_end_file(&mut cell, &input, &all);
        assert!(outcome.is_short_file);
        assert!(matches!(
            outcome.effects.first(),
            Some(ListEffect::SeekZero { .. })
        ));
        // A long file is not marked.
        input.duration_ms = 5000;
        assert!(!on_end_file(&mut cell, &input, &all).is_short_file);
    }

    #[test]
    fn stop_quit_and_redirect_are_not_the_end_of_the_file() {
        let all = |_: &PlayItem| true;
        for reason in [
            EndFileReason::Stop,
            EndFileReason::Quit,
            EndFileReason::Redirect,
        ] {
            let mut cell = state(&["/media/a.mp4", "/media/b.mp4"]);
            cell.end_action = VideoEndAction::NextFile;
            let mut input = eof(&cell);
            input.reason = reason;
            assert!(on_end_file(&mut cell, &input, &all).effects.is_empty());
            assert_eq!(cell.list_index, Some(0));
        }
    }

    #[test]
    fn end_file_reason_codes_are_mpvs() {
        assert_eq!(EndFileReason::Eof.as_code(), 0);
        assert_eq!(EndFileReason::from_code(0), Some(EndFileReason::Eof));
        assert_eq!(EndFileReason::from_code(4), Some(EndFileReason::Error));
        assert_eq!(EndFileReason::from_code(1), None);
        assert_eq!(
            crate::ffi::abi::end_file_reason::EOF,
            END_FILE_REASON_EOF,
            "the constant matches the FFI bindings"
        );
    }

    #[test]
    fn nothing_to_step_to_says_so_in_upstreams_words() {
        let all = |_: &PlayItem| false;
        let mut cell = state(&["/media/a.mp4"]);
        cell.end_action = VideoEndAction::NextFile;

        let input = eof(&cell);
        let outcome = on_end_file(&mut cell, &input, &all);
        assert!(matches!(
            outcome.effects.first(),
            Some(ListEffect::Notify { message, .. }) if message == "Nothing on the list to play"
        ));

        let mut folder_cell = state(&["/media/a.mp4"]);
        folder_cell.list_id = None;
        folder_cell.end_action = VideoEndAction::NextFile;
        let input = eof(&folder_cell);
        let outcome = on_end_file(&mut folder_cell, &input, &all);
        assert!(matches!(
            outcome.effects.first(),
            Some(ListEffect::Notify { message, .. }) if message == "No other files to play here"
        ));
    }

    #[test]
    fn carried_settings_match_upstream_switch_to() {
        let carried = carried_item_settings();

        assert_eq!(carried.current_position_ms, 0);
        assert!(carried.clear_loop);
        assert!(carried.forget_sync_offset);
        assert_eq!(carried.audio_delay_ms, 0);
        assert_eq!(carried.subtitle_delay_ms, 0);
        assert!(carried.drop_external_audio);
        assert!(carried.drop_external_subtitles);
        assert!(carried.clear_title);
        assert_eq!(carried.playback_state, "playing");
        // Upstream never restarts the file on Previous.
        assert_eq!(PREVIOUS_POLICY.restart_after_sec, None);
    }

    #[test]
    fn a_folder_snapshot_steps_through_its_items() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(dir.path().join("a.mp4"), b"x").expect("a");
        std::fs::write(dir.path().join("b.mp4"), b"x").expect("b");
        std::fs::write(dir.path().join("c.mp4"), b"x").expect("c");

        let scan = crate::library::scan::scan_folder(
            dir.path(),
            false,
            crate::library::scan::ScanRules::default(),
        );
        let current = dir.path().join("a.mp4").to_string_lossy().into_owned();
        let mut cell = CellListState::from_scan("cell-2", &scan, &[MediaKind::Video], &current);
        cell.end_action = VideoEndAction::NextFile;

        let all = |_: &PlayItem| true;
        let effects = next_file(&mut cell, &all);

        assert!(matches!(
            effects.first(),
            Some(ListEffect::LoadPath { uri, start_index: 1, .. }) if uri.ends_with("b.mp4")
        ));
        // The scan's order is the natural one: no `clip10` before `clip2`.
        assert_eq!(cell.items.len(), 3);
    }

    #[test]
    fn loading_items_in_a_cell_starts_where_asked() {
        let items = vec![
            PlayItem::local("/v/a.mp4"),
            PlayItem::local("/v/b.mp4"),
            PlayItem::local("/v/c.mp4"),
        ];

        let (state, effects) = load_items_in_cell("cell-3", items, 2);
        assert_eq!(state.list_index, Some(2));
        assert!(matches!(
            effects.first(),
            Some(ListEffect::LoadPath { uri, start_index: 2, .. }) if uri == "/v/c.mp4"
        ));

        // An out-of-range index (an edited playlist) clamps to the last item.
        let items = vec![PlayItem::local("/v/a.mp4")];
        let (state, _) = load_items_in_cell("cell-4", items, 99);
        assert_eq!(state.list_index, Some(0));

        // And an empty list loads nothing.
        let (state, effects) = load_items_in_cell("cell-5", Vec::new(), 0);
        assert_eq!(state.list_index, Some(0));
        assert!(effects.is_empty());
    }

    #[test]
    fn scan_kinds_maps_every_folder_kind() {
        assert_eq!(scan_kinds(FolderKinds::Videos), vec![MediaKind::Video]);
        assert_eq!(scan_kinds(FolderKinds::Music), vec![MediaKind::Audio]);
        assert_eq!(scan_kinds(FolderKinds::Everything), MediaKind::ALL.to_vec());
    }
}
