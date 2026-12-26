//! Moving a file to the Trash safely (P3.5, issue #29).
//!
//! The port of upstream GridPlayer's `player/managers/delete_file.py`
//! (`is_active_deletable`, `cmd_delete_active_file`, `_cells_of`,
//! `_go_on_from`) with Issue #29's **safety boundary** on top: NativePlayer
//! never deletes permanently. The only way a user's file leaves its folder is
//! macOS's own `NSFileManager trashItemAtURL:resultingItemURL:error:` (see
//! [`super::trash_macos`]), which puts it in the Trash where **Put Back**
//! restores it. There is no `unlink` path, no "delete permanently?" prompt and
//! no fallback when the move fails: a failure reloads the cells it released
//! and says why.
//!
//! This module is the pure half: the policy and the orchestration, over ports
//! (`TrashFlowPorts`) the app supplies and the oracle replay fakes. That is
//! what makes the 444 `delete_cases` replayable without touching a file, a
//! cell or a dialog.
//!
//! Upstream facts pinned here:
//!
//! - `DeleteMode` has exactly two values, `"trash"` and `"permanent"`; there
//!   is **no "disabled" value**. The settings defaults are
//!   `player/delete_mode = "trash"` and `player/ask_before_delete = true`.
//! - One predicate, [`is_active_deletable`], decides whether the action is
//!   offered at all: not while a delete is in flight, an active cell with a
//!   local file that is neither read as a list nor a list file or folder.
//!   Menus, the context menu and the shortcut dispatcher all ask it.
//! - The cells let go of the file **before** it moves, and go on to their next
//!   video (upstream `go_on_from_deleted`) — or are closed when there is none;
//!   a failed move reloads them.
//! - Every list the file was on loses it (all its occurrences), so reading a
//!   list again does not bring it back.
//! - The file's **bookmarks are kept**: Put Back restores the video with its
//!   marks, so the trash flow never touches the bookmark store.

use crate::bookmarks::file_key;

/// The value `player/delete_mode` has by default (upstream `settings.py`).
pub const DELETE_MODE_DEFAULT: &str = "trash";

/// The value `player/ask_before_delete` has by default.
pub const ASK_BEFORE_DELETE_DEFAULT: bool = true;

/// What the app says when the stored mode is `permanent`, which this app does
/// not do.
pub const PERMANENT_BLOCKED_NOTICE: &str = "Permanent deletion is disabled in NativePlayer. Set delete mode to Trash to move files to the macOS Trash.";

/// What upstream's `DeleteMode` holds, and the only two values that exist
/// (`params/static.py`): there is no `"disabled"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DeleteMode {
    /// Move the file to the macOS Trash (the default, and the only mode this
    /// app acts on).
    #[default]
    Trash,
    /// Delete the file outright — **blocked** here: NativePlayer never
    /// bypasses the Trash.
    Permanent,
}

impl DeleteMode {
    /// The setting's exact string.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Trash => "trash",
            Self::Permanent => "permanent",
        }
    }

    /// The mode a stored string names, when it names one.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "trash" => Some(Self::Trash),
            "permanent" => Some(Self::Permanent),
            _ => None,
        }
    }
}

/// The deletion settings the flow reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeleteSettings {
    /// `player/delete_mode`.
    pub mode: DeleteMode,
    /// `player/ask_before_delete`.
    pub ask_before_delete: bool,
}

impl Default for DeleteSettings {
    fn default() -> Self {
        Self {
            mode: DeleteMode::default(),
            ask_before_delete: ASK_BEFORE_DELETE_DEFAULT,
        }
    }
}

/// What a cell's file is, as the predicate needs it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeleteVideoParams {
    /// The file's path (or, for a link, its URI).
    pub uri: String,
    /// Whether `uri` is a path.
    pub uri_is_path: bool,
    /// Whether the cell is stepping through a list read from it.
    pub read_as_list: bool,
}

/// One cell, as the delete rules see it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeleteBlock {
    /// The cell's id.
    pub id: String,
    /// Whether it is the active cell.
    pub is_active: bool,
    /// Whether its file is a local one.
    pub is_local_file: bool,
    /// What it has open.
    pub video_params: Option<DeleteVideoParams>,
    /// The file a `.strm` link of its own points at, when it is one.
    pub played_uri: Option<String>,
}

/// One item of a list, as removal sees it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeleteListItem {
    /// The file or link.
    pub uri: String,
    /// Whether it is a path (upstream's `isinstance(item.uri, Path)` guard).
    pub uri_is_path: bool,
    /// Put there by hand rather than read from the source.
    pub is_added: bool,
}

/// One list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeleteList {
    /// The list's id (the oracle's `lid`).
    pub id: i64,
    /// Its items, in order.
    pub items: Vec<DeleteListItem>,
}

/// One cell event of the flow, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowEvent {
    /// `"release"`, `"reload"` or `"go_on"`.
    pub event: &'static str,
    /// The cell it happened to.
    pub block_id: String,
}

/// What the flow did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrashFlowOutcome {
    /// Whether a move was attempted (the policy allowed one and it was
    /// confirmed).
    pub deletion_attempted: bool,
    /// Whether the file ended up in the Trash.
    pub file_trashed: bool,
    /// The non-blocking notice to show, when there is one.
    pub notice: Option<String>,
    /// The cells' events, in order.
    pub events: Vec<FlowEvent>,
    /// How many bookmark entries were removed — always `0`: the flow keeps
    /// them (Put Back restores the file with its marks).
    pub bookmark_removals: usize,
    /// How many list items were taken off (all occurrences).
    pub list_items_removed: usize,
    /// How many permanent deletions were executed — always `0`.
    pub permanent_deletions: usize,
}

/// Everything the delete flow needs from the app, as ports.
///
/// The app's bridge implements it over the real engine and list store; the
/// oracle replay implements it over a recording fake. No method here may
/// delete a file: only [`Self::trash`] moves one, and it is the OS Trash.
pub trait TrashFlowPorts {
    /// Whether a delete is already in flight.
    fn is_deleting(&self) -> bool;
    /// The active cell.
    fn active_block(&self) -> Option<DeleteBlock>;
    /// Every cell, in grid order.
    fn blocks(&self) -> Vec<DeleteBlock>;
    /// Whether the URI is a list file or a folder read as a list (upstream
    /// `is_list_path`).
    fn is_list_path(&self, uri: &str) -> bool;
    /// Whether the file is on disk right now (upstream `_is_there`).
    fn file_exists(&self, path: &str) -> bool;
    /// Ask the viewer, answering whether they confirmed.
    fn confirm(&mut self, file_name: &str) -> bool;
    /// Let go of a cell's player.
    fn release(&mut self, block_id: &str);
    /// Reload a released cell whose file is still there.
    fn reload(&mut self, block_id: &str);
    /// Move a cell on as Next would from the deleted file (or close it).
    fn go_on_from_deleted(&mut self, block_id: &str);
    /// Move the file to the Trash. `Err` carries the reason to show.
    fn trash(&mut self, path: &str) -> Result<(), String>;
    /// Show a non-blocking notice.
    fn notice(&mut self, message: &str);
    /// Take every occurrence of the file off every list, answering how many.
    fn remove_from_lists(&mut self, file_key: &str) -> usize;
    /// Forget a file's bookmarks. The flow never calls this; it exists so the
    /// replay can assert the count stays zero.
    fn forget_bookmarks(&mut self, file_key: &str) -> usize;
}

/// Whether the active cell has a local file of its own to move to the Trash
/// (upstream `is_active_deletable`).
///
/// False while a delete is in flight, without an active cell or its file,
/// for a link, for a list read as a list, and for a list file or a folder.
/// Menus, the context menu and the shortcut dispatcher all ask this one
/// function, which is what keeps them consistent.
pub fn is_active_deletable(ports: &dyn TrashFlowPorts) -> bool {
    if ports.is_deleting() {
        return false;
    }

    let Some(block) = ports.active_block() else {
        return false;
    };

    if !block.is_local_file {
        return false;
    }

    let Some(params) = block.video_params else {
        return false;
    };

    !params.read_as_list && !(params.uri_is_path && ports.is_list_path(&params.uri))
}

/// The cells with the file open: as their own file or as the file a `.strm`
/// link of theirs points at (upstream `_cells_of`).
pub fn cells_of(blocks: &[DeleteBlock], path: &str) -> Vec<String> {
    let key = file_key(path);

    blocks
        .iter()
        .filter(|block| {
            block.video_params.as_ref().is_some_and(|params| {
                let mut keys: Vec<String> = Vec::new();

                if params.uri_is_path {
                    keys.push(file_key(&params.uri));
                }

                if let Some(played) = block.played_uri.as_deref() {
                    keys.push(file_key(played));
                }

                keys.contains(&key)
            })
        })
        .map(|block| block.id.clone())
        .collect()
}

/// Take every occurrence of a file off every list (upstream `_go_on_from`'s
/// list rule), answering how many items went.
///
/// Only path items are considered, exactly as upstream's `isinstance(item.uri,
/// Path)` guard does: a channel list's links are passed over without a look.
pub fn remove_items_matching(lists: &mut [DeleteList], path: &str) -> usize {
    let key = file_key(path);
    let mut removed = 0;

    for list in lists {
        let before = list.items.len();

        list.items
            .retain(|item| !(item.uri_is_path && file_key(&item.uri) == key));

        removed += before - list.items.len();
    }

    removed
}

/// The file name a path ends with, for the dialog and the notices.
pub fn file_name_of(path: &str) -> String {
    match path.rsplit('/').next() {
        Some(name) if !name.is_empty() => name.to_owned(),
        _ => path.to_owned(),
    }
}

/// Move the active cell's file to the Trash, as Issue #29 allows it.
///
/// In order:
///
/// 1. the predicate ([`is_active_deletable`]) — nothing else happens when it
///    is false;
/// 2. a stored `permanent` mode is **refused** with the
///    [`PERMANENT_BLOCKED_NOTICE`], before anything is released;
/// 3. the confirmation, when `player/ask_before_delete` asks for one;
/// 4. the cells with the file let go of it (a file already gone is left to
///    the OS to answer for, and nothing is released for it — upstream returns
///    at its own existence check);
/// 5. the move; on success every released cell goes on and the file leaves
///    every list; on failure every released cell reloads and a notice names
///    the file and the reason (never a permanent fallback);
/// 6. the bookmarks stay untouched, whichever way it went.
pub fn execute_trash_flow(
    ports: &mut dyn TrashFlowPorts,
    settings: DeleteSettings,
) -> TrashFlowOutcome {
    let mut outcome = TrashFlowOutcome::default();

    if !is_active_deletable(ports) {
        return outcome;
    }

    let Some(block) = ports.active_block() else {
        return outcome;
    };
    let Some(params) = block.video_params else {
        return outcome;
    };
    let path = params.uri.clone();
    let name = file_name_of(&path);

    if settings.mode == DeleteMode::Permanent {
        ports.notice(PERMANENT_BLOCKED_NOTICE);
        outcome.notice = Some(PERMANENT_BLOCKED_NOTICE.to_owned());
        return outcome;
    }

    if settings.ask_before_delete && !ports.confirm(&name) {
        return outcome;
    }

    // From here the policy allowed the move: that is what "attempted" means,
    // whether or not the file turns out to still be there.
    outcome.deletion_attempted = true;

    let exists = ports.file_exists(&path);
    let blocks = ports.blocks();
    let cells = cells_of(&blocks, &path);

    if exists {
        for cell in &cells {
            ports.release(cell);
            outcome.events.push(FlowEvent {
                event: "release",
                block_id: cell.clone(),
            });
        }
    }

    match ports.trash(&path) {
        Ok(()) => {
            outcome.file_trashed = true;

            if exists {
                for cell in &cells {
                    ports.go_on_from_deleted(cell);
                    outcome.events.push(FlowEvent {
                        event: "go_on",
                        block_id: cell.clone(),
                    });
                }

                outcome.list_items_removed = ports.remove_from_lists(&file_key(&path));
            }
        }
        Err(reason) => {
            let message = if reason.trim().is_empty() {
                format!("Couldn't move {name} to the Trash")
            } else {
                format!("Couldn't move {name} to the Trash: {}", reason.trim())
            };

            if exists {
                for cell in &cells {
                    ports.reload(cell);
                    outcome.events.push(FlowEvent {
                        event: "reload",
                        block_id: cell.clone(),
                    });
                }
            }

            ports.notice(&message);
            outcome.notice = Some(message);
        }
    }

    // The bookmarks are kept: the file can be put back, and its marks with
    // it. `forget_bookmarks` is deliberately never called here (the replay
    // asserts the count stays zero).
    outcome
}

/// The cells' next item after a deleted one (upstream
/// `video_block_navigation.go_on_from_deleted`).
///
/// The deleted item's place in what is left of the list is where Next steps
/// from; with nothing after it the cell closes rather than reopening the file
/// that is gone. A stale token — the cell having loaded another file between
/// the release and the trash finishing — makes the step a no-op, so the file
/// the viewer chose meanwhile is never replaced by the deleted one's
/// neighbour.
pub fn go_on_from_deleted(
    items: &[String],
    current_index: Option<usize>,
    deleted_uri: &str,
    stale: bool,
) -> GoOnOutcome {
    if stale {
        return GoOnOutcome::Stale;
    }

    let Some(current_index) = current_index else {
        return GoOnOutcome::Closed;
    };

    let current = items.get(current_index).map(String::as_str).unwrap_or_default();

    // The place the deleted item would leave behind, counted from where it
    // was: the item there now is the one after it.
    let place = if current == deleted_uri {
        current_index
    } else {
        match items.iter().position(|uri| uri == deleted_uri) {
            Some(index) => index,
            None => current_index,
        }
    };

    let remaining: Vec<&String> = items
        .iter()
        .filter(|uri| uri.as_str() != deleted_uri)
        .collect();

    if remaining.is_empty() {
        return GoOnOutcome::Closed;
    }

    // The item that took the deleted one's place is what Next would land on;
    // with the deleted item last, there is nothing after it and the cell
    // closes rather than opening the file that is gone again.
    match remaining.get(place) {
        Some(next) => GoOnOutcome::Next((*next).clone()),
        None => GoOnOutcome::Closed,
    }
}

/// What a cell does after its file is deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoOnOutcome {
    /// Load the next item along.
    Next(String),
    /// Nothing is left: close the cell (it must not reopen the deleted file).
    Closed,
    /// The cell loaded another file meanwhile: leave it alone.
    Stale,
}
