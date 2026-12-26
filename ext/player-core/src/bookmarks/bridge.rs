//! The `Bookmarks` nshm module: the bookmark library, the playlist registry,
//! the chapter read and the pure formatting helpers TSX calls (P2.5, issue
//! #20).
//!
//! One handle per data directory, like [`crate::settings::bridge`]: tests open
//! their own temporary library and never touch the user's real
//! `<dataDir>/bookmarks.json`, and `count()` is there for the leak baseline.
//! Answers are JSON envelopes (`{"ok": true, …}` / `{"ok": false, "error": …}`),
//! never thrown exceptions, so the shell can show a notice and keep going.
//!
//! **Where the confirmation is decided.** `sharePrompt` answers *what would be
//! asked* and touches nothing; `setShared` performs the change once the viewer
//! has answered. Keeping the two apart means the dialog is a pure view of
//! registry state and the mutation is one atomic step — and a headless test can
//! drive both without a native alert panel.
//!
//! **Why the chapters are read here.** The engine owns the sessions; the
//! chapters feature asks for a session's `chapter-list` and `chapter` on file
//! load and on a poll tick (`readChapters`). Nothing in the engine observes a
//! new property for it, which keeps the P1.1 event path untouched.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use nsh_core::prelude::*;
use serde_json::{Value, json};

use crate::engine::engine_handle;
use crate::playlist::Bookmark;

use super::chapters::{
    chapter_index_at, chapter_marks, chapter_span, clean_chapters, next_stop, previous_stop,
    span_at,
};
use super::registry::{BookmarksRegistry, CellFile};
use super::rules::{
    bookmark_at as rule_bookmark_at, bookmarks_txt as rule_bookmarks_txt,
    default_bookmark_name as rule_default_bookmark_name, is_bookmarked, merged,
    new_in_txt as rule_new_in_txt, next_bookmark_index, next_bookmark_round,
    parse_bookmarks_txt as rule_parse_bookmarks_txt, previous_bookmark_index, with_bookmark,
};
use super::store::BookmarkLibraryStore;
use super::time_txt::{ms_time_txt, timed_title, timestamp_txt};
use super::types::{Chapter, FileBookmarkEntry};

/// One open handle: the file library and the playlist's registry.
struct BookmarksHandle {
    store: BookmarkLibraryStore,
    registry: BookmarksRegistry,
}

impl BookmarksHandle {
    /// Write one bookmark into the global library: the per-file source that
    /// survives a restart, whatever playlist it was opened from.
    fn remember(&mut self, uri: &str, bookmark: &Bookmark) -> Result<(), String> {
        if self.registry.is_shared() {
            self.store
                .set(uri, self.registry.get(uri, None))
                .map_err(|error| error.to_string())?;
        } else {
            self.store
                .add(uri, vec![bookmark.clone()])
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

/// Every handle, by id.
struct Handles {
    next: u64,
    by_handle: BTreeMap<String, BookmarksHandle>,
}

fn handles() -> &'static Mutex<Handles> {
    static HANDLES: OnceLock<Mutex<Handles>> = OnceLock::new();
    HANDLES.get_or_init(|| {
        Mutex::new(Handles {
            next: 1,
            by_handle: BTreeMap::new(),
        })
    })
}

/// A failure envelope: never an exception across the bridge.
fn failure(error: impl Into<String>) -> String {
    json!({ "ok": false, "error": error.into() }).to_string()
}

/// Run `with` on a handle, or answer "no such handle".
fn with_handle<T>(handle: &str, with: impl FnOnce(&mut BookmarksHandle) -> T) -> Result<T, String> {
    let mut handles = handles()
        .lock()
        .map_err(|_| "the bookmarks lock is poisoned".to_owned())?;
    let entry = handles
        .by_handle
        .get_mut(handle)
        .ok_or_else(|| format!("no bookmarks handle {handle}"))?;
    Ok(with(entry))
}

/// Parse a JSON argument, refusing rather than panicking.
fn parse_json(text: &str, what: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|error| format!("{what} is not JSON: {error}"))
}

/// A JSON array argument, or an empty one for `null`/an empty string.
fn json_array(text: &str, what: &str) -> Result<Vec<Value>, String> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }

    match parse_json(text, what)? {
        Value::Null => Ok(Vec::new()),
        Value::Array(items) => Ok(items),
        _ => Err(format!("{what} must be an array")),
    }
}

/// One bookmark as JSON, with upstream's field names and no extra keys.
fn bookmark_value(bookmark: &Bookmark) -> Value {
    json!({
        "time_ms": bookmark.time_ms,
        "name": bookmark.name,
        "color": bookmark.color,
    })
}

/// A bookmark read from JSON, validated by the playlist codec's own rules.
fn bookmark_from_json(value: &Value) -> Option<Bookmark> {
    Bookmark::from_value(value)
}

/// A bookmark list from JSON (the entries that are bookmarks; broken ones are
/// dropped one by one, as a playlist read does).
fn bookmarks_from_json(text: &str, what: &str) -> Result<Vec<Bookmark>, String> {
    Ok(json_array(text, what)?
        .iter()
        .filter_map(bookmark_from_json)
        .collect())
}

/// The registry entries from JSON: `[{uri, cell?, bookmarks: [...]}]`.
fn entries_from_json(text: &str, what: &str) -> Result<Vec<FileBookmarkEntry>, String> {
    let mut out = Vec::new();

    for value in json_array(text, what)? {
        let Some(object) = value.as_object() else {
            continue;
        };
        let Some(uri) = object.get("uri").and_then(Value::as_str) else {
            continue;
        };

        let cell = object
            .get("cell")
            .and_then(Value::as_str)
            .map(str::to_owned);

        let bookmarks = object
            .get("bookmarks")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(bookmark_from_json).collect())
            .unwrap_or_default();

        out.push(FileBookmarkEntry::new(uri, cell, bookmarks));
    }

    Ok(out)
}

/// The open cells from JSON: `[{uri, cell}]`, first to last in the grid.
fn cells_from_json(text: &str, what: &str) -> Result<Vec<CellFile>, String> {
    let mut out = Vec::new();

    for value in json_array(text, what)? {
        let Some(object) = value.as_object() else {
            continue;
        };
        let (Some(uri), Some(cell)) = (
            object.get("uri").and_then(Value::as_str),
            object.get("cell").and_then(Value::as_str),
        ) else {
            continue;
        };

        out.push(CellFile {
            uri: uri.to_owned(),
            cell: cell.to_owned(),
        });
    }

    Ok(out)
}

/// One registry entry as JSON.
fn entry_json(entry: &FileBookmarkEntry) -> Value {
    json!({
        "uri": entry.uri,
        "cell": entry.cell,
        "bookmarks": entry.bookmarks.iter().map(bookmark_value).collect::<Vec<_>>(),
        "fileKey": super::rules::file_key(&entry.uri),
        "fileName": entry.file_name(),
    })
}

/// The chapters from JSON, as a `.gpls`-independent list of `{start_ms, name}`.
fn chapters_from_json(text: &str, what: &str) -> Result<Vec<Chapter>, String> {
    let mut out = Vec::new();

    for value in json_array(text, what)? {
        let Some(object) = value.as_object() else {
            continue;
        };
        let Some(start_ms) = object.get("start_ms").and_then(Value::as_i64) else {
            continue;
        };
        let name = object
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_owned);
        out.push(Chapter { start_ms, name });
    }

    Ok(out)
}

/// The bookmarks, chapters and seek-bar marks module imported by TSX.
#[module]
pub struct Bookmarks;

#[module]
impl Bookmarks {
    /// Open the bookmark library in `data_dir` (created if missing) and answer
    /// its handle. A corrupt `bookmarks.json` is a warning, not a failure.
    pub fn create(data_dir: String) -> String {
        let store = BookmarkLibraryStore::open(data_dir);

        let mut handles = match handles().lock() {
            Ok(handles) => handles,
            Err(_) => return failure("the bookmarks lock is poisoned"),
        };

        let handle = format!("bm-store-{}", handles.next);
        handles.next += 1;
        handles.by_handle.insert(
            handle.clone(),
            BookmarksHandle {
                store,
                registry: BookmarksRegistry::new(),
            },
        );

        handle
    }

    /// How many handles are open (the leak test's baseline).
    pub fn count() -> u32 {
        handles()
            .lock()
            .map(|handles| u32::try_from(handles.by_handle.len()).unwrap_or(u32::MAX))
            .unwrap_or(0)
    }

    /// Close a handle, answering whether it was open.
    pub fn destroy(handle: String) -> bool {
        handles()
            .lock()
            .map(|mut handles| handles.by_handle.remove(&handle).is_some())
            .unwrap_or(false)
    }

    /// The library and the registry as the UI shows them: `{ok, isShared,
    /// warning?, files:[{uri, fileName, bookmarks}], entries:[…]}`.
    pub fn snapshot(handle: String) -> String {
        let answer = with_handle(&handle, |entry| {
            json!({
                "ok": true,
                "isShared": entry.registry.is_shared(),
                "warning": entry.store.warning(),
                "library": entry.store.files().iter().map(|file| json!({
                    "uri": file.uri,
                    "fileName": super::types::file_name(&file.uri),
                    "fileKey": super::rules::file_key(&file.uri),
                    "bookmarks": file.bookmarks.iter().map(bookmark_value).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
                "entries": entry.registry.entries().into_iter().map(entry_json).collect::<Vec<_>>(),
            })
        });

        answer.map_or_else(|error| failure(error), |answer| answer.to_string())
    }

    /// One file's bookmarks in a cell's scope (or the shared scope with a
    /// `null` cell): `{ok, bookmarks}`.
    pub fn bookmarks_for(handle: String, uri: String, cell: Option<String>) -> String {
        match with_handle(&handle, |entry| entry.registry.get(&uri, cell.as_deref())) {
            Ok(bookmarks) => json!({
                "ok": true,
                "bookmarks": bookmarks.iter().map(bookmark_value).collect::<Vec<_>>(),
            })
            .to_string(),
            Err(error) => failure(error),
        }
    }

    /// Every bookmark the library holds for a file outside any playlist:
    /// `{ok, bookmarks}`.
    pub fn library_for(handle: String, uri: String) -> String {
        match with_handle(&handle, |entry| entry.store.bookmarks_for(&uri)) {
            Ok(bookmarks) => json!({
                "ok": true,
                "bookmarks": bookmarks.iter().map(bookmark_value).collect::<Vec<_>>(),
            })
            .to_string(),
            Err(error) => failure(error),
        }
    }

    /// `bookmarker.add`: mark the place the video is at.
    ///
    /// The time is upstream's `time_to_add` — where the video is, clamped into
    /// the file, because one at the very end would be past the bar. A place
    /// already marked within `BOOKMARK_SAME_MS` is refused (upstream says
    /// "Already bookmarked" and adds nothing), which is the `added: false`
    /// answer. The bookmark is written to the file's library as well as to the
    /// playlist's registry.
    pub fn add(
        handle: String,
        uri: String,
        cell: Option<String>,
        position_ms: i64,
        length_ms: i64,
        name: Option<String>,
        color: Option<String>,
    ) -> String {
        let time_ms = position_ms.max(0).min((length_ms - 1).max(0));

        let answer = with_handle(&handle, |entry| -> Result<Value, String> {
            let existing = entry.registry.get(&uri, cell.as_deref());

            if is_bookmarked(&existing, time_ms) {
                return Ok(json!({
                    "ok": true,
                    "added": false,
                    "reason": "already-bookmarked",
                    "bookmarks": existing.iter().map(bookmark_value).collect::<Vec<_>>(),
                }));
            }

            let bookmark = Bookmark {
                time_ms,
                name: name
                    .as_deref()
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map(str::to_owned),
                color: super::rules::bookmark_color(
                    color.as_deref().map(|color| Value::String(color.to_owned())).as_ref(),
                ),
                extra: Default::default(),
            };

            entry.registry.set(
                &uri,
                cell.as_deref(),
                with_bookmark(&existing, bookmark.clone()),
            );

            entry.remember(&uri, &bookmark)?;

            let bookmarks = entry.registry.get(&uri, cell.as_deref());
            Ok(json!({
                "ok": true,
                "added": true,
                "time_ms": bookmark.time_ms,
                "bookmarks": bookmarks.iter().map(bookmark_value).collect::<Vec<_>>(),
            }))
        });

        match answer {
            Ok(Ok(answer)) => answer.to_string(),
            Ok(Err(error)) => failure(error),
            Err(error) => failure(error),
        }
    }

    /// Put a bookmark back exactly as it was, for the manager's Undo.
    pub fn restore(
        handle: String,
        uri: String,
        cell: Option<String>,
        bookmark_json: String,
    ) -> String {
        let value = match parse_json(&bookmark_json, "the bookmark") {
            Ok(value) => value,
            Err(error) => return failure(error),
        };
        let Some(restored) = bookmark_from_json(&value) else {
            return failure("the bookmark could not be read");
        };

        let answer = with_handle(&handle, |entry| -> Result<Vec<Bookmark>, String> {
            let existing = entry.registry.get(&uri, cell.as_deref());
            entry.registry.set(
                &uri,
                cell.as_deref(),
                with_bookmark(&existing, restored.clone()),
            );
            entry.remember(&uri, &restored)?;
            Ok(entry.registry.get(&uri, cell.as_deref()))
        });

        match answer {
            Ok(Ok(bookmarks)) => json!({
                "ok": true,
                "bookmarks": bookmarks.iter().map(bookmark_value).collect::<Vec<_>>(),
            })
            .to_string(),
            Ok(Err(error)) => failure(error),
            Err(error) => failure(error),
        }
    }

    /// Rename the bookmark at `time_ms` in a file's scope; an empty or
    /// whitespace-only name takes its name away (upstream `bookmarker.rename`).
    pub fn rename(
        handle: String,
        uri: String,
        cell: Option<String>,
        time_ms: i64,
        name: Option<String>,
    ) -> String {
        let answer = with_handle(&handle, |entry| -> Result<Value, String> {
            let mut bookmarks = entry.registry.get(&uri, cell.as_deref());
            let Some(bookmark) = bookmarks
                .iter_mut()
                .find(|bookmark| bookmark.time_ms == time_ms)
            else {
                return Ok(json!({
                    "ok": true,
                    "changed": false,
                    "reason": "no-such-bookmark",
                    "bookmarks": bookmarks.iter().map(bookmark_value).collect::<Vec<_>>(),
                }));
            };

            let name = name
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_owned);

            if bookmark.name == name {
                return Ok(json!({
                    "ok": true,
                    "changed": false,
                    "bookmarks": bookmarks.iter().map(bookmark_value).collect::<Vec<_>>(),
                }));
            }

            bookmark.name = name.clone();
            entry.registry.set(&uri, cell.as_deref(), bookmarks.clone());
            entry
                .store
                .rename(&uri, time_ms, name.as_deref())
                .map_err(|error| error.to_string())?;

            Ok(json!({
                "ok": true,
                "changed": true,
                "bookmarks": entry.registry.get(&uri, cell.as_deref())
                    .iter().map(bookmark_value).collect::<Vec<_>>(),
            }))
        });

        match answer {
            Ok(Ok(answer)) => answer.to_string(),
            Ok(Err(error)) => failure(error),
            Err(error) => failure(error),
        }
    }

    /// Colour the bookmark at `time_ms`; a colour that is no `#rrggbb` gives it
    /// back the bookmarks' own colour (upstream `set_color`).
    pub fn set_color(
        handle: String,
        uri: String,
        cell: Option<String>,
        time_ms: i64,
        color: Option<String>,
    ) -> String {
        let answer = with_handle(&handle, |entry| -> Result<Value, String> {
            let mut bookmarks = entry.registry.get(&uri, cell.as_deref());
            let Some(bookmark) = bookmarks
                .iter_mut()
                .find(|bookmark| bookmark.time_ms == time_ms)
            else {
                return Ok(json!({"ok": true, "changed": false}));
            };

            let color = super::rules::bookmark_color(
                color.as_deref().map(|color| Value::String(color.to_owned())).as_ref(),
            );

            if bookmark.color == color {
                return Ok(json!({"ok": true, "changed": false}));
            }

            bookmark.color = color.clone();
            entry.registry.set(&uri, cell.as_deref(), bookmarks);
            entry
                .store
                .set_color(
                    &uri,
                    time_ms,
                    color.as_deref().map(|color| Value::String(color.to_owned())).as_ref(),
                )
                .map_err(|error| error.to_string())?;

            Ok(json!({
                "ok": true,
                "changed": true,
                "bookmarks": entry.registry.get(&uri, cell.as_deref())
                    .iter().map(bookmark_value).collect::<Vec<_>>(),
            }))
        });

        match answer {
            Ok(Ok(answer)) => answer.to_string(),
            Ok(Err(error)) => failure(error),
            Err(error) => failure(error),
        }
    }

    /// Remove the bookmark at `time_ms`, from the file's scope and its library.
    pub fn remove(
        handle: String,
        uri: String,
        cell: Option<String>,
        time_ms: i64,
    ) -> String {
        let answer = with_handle(&handle, |entry| -> Result<Value, String> {
            let mut bookmarks = entry.registry.get(&uri, cell.as_deref());
            let before = bookmarks.len();
            bookmarks.retain(|bookmark| bookmark.time_ms != time_ms);

            if bookmarks.len() == before {
                return Ok(json!({"ok": true, "removed": false}));
            }

            entry.registry.set(&uri, cell.as_deref(), bookmarks);
            entry
                .store
                .remove(&uri, time_ms)
                .map_err(|error| error.to_string())?;

            Ok(json!({
                "ok": true,
                "removed": true,
                "bookmarks": entry.registry.get(&uri, cell.as_deref())
                    .iter().map(bookmark_value).collect::<Vec<_>>(),
            }))
        });

        match answer {
            Ok(Ok(answer)) => answer.to_string(),
            Ok(Err(error)) => failure(error),
            Err(error) => failure(error),
        }
    }

    /// Remove every bookmark of a file, in its scope and its library.
    pub fn clear_file(handle: String, uri: String, cell: Option<String>) -> String {
        let answer = with_handle(&handle, |entry| -> Result<Vec<Bookmark>, String> {
            entry.registry.set(&uri, cell.as_deref(), Vec::new());
            entry
                .store
                .clear_file(&uri)
                .map_err(|error| error.to_string())?;
            Ok(entry.registry.get(&uri, cell.as_deref()))
        });

        match answer {
            Ok(Ok(bookmarks)) => json!({
                "ok": true,
                "bookmarks": bookmarks.iter().map(bookmark_value).collect::<Vec<_>>(),
            })
            .to_string(),
            Ok(Err(error)) => failure(error),
            Err(error) => failure(error),
        }
    }

    /// Replace a file's bookmarks in a cell's scope, writing the library too.
    pub fn set_bookmarks(
        handle: String,
        uri: String,
        cell: Option<String>,
        bookmarks_json: String,
    ) -> String {
        let bookmarks = match bookmarks_from_json(&bookmarks_json, "the bookmarks") {
            Ok(bookmarks) => bookmarks,
            Err(error) => return failure(error),
        };

        let answer = with_handle(&handle, |entry| -> Result<Vec<Bookmark>, String> {
            entry.registry.set(&uri, cell.as_deref(), bookmarks.clone());
            if entry.registry.is_shared() {
                entry
                    .store
                    .set(&uri, bookmarks)
                    .map_err(|error| error.to_string())?;
            } else {
                for bookmark in &bookmarks {
                    entry
                        .store
                        .add(&uri, vec![bookmark.clone()])
                        .map_err(|error| error.to_string())?;
                }
            }
            Ok(entry.registry.get(&uri, cell.as_deref()))
        });

        match answer {
            Ok(Ok(bookmarks)) => json!({
                "ok": true,
                "bookmarks": bookmarks.iter().map(bookmark_value).collect::<Vec<_>>(),
            })
            .to_string(),
            Ok(Err(error)) => failure(error),
            Err(error) => failure(error),
        }
    }

    /// Take a playlist's bookmarks, in place of any there were
    /// (`BookmarksRegistry.load`); `openCells` are the ids the playlist opens.
    pub fn load_playlist(
        handle: String,
        entries_json: String,
        open_cells_json: String,
    ) -> String {
        let entries = match entries_from_json(&entries_json, "the bookmarks") {
            Ok(entries) => entries,
            Err(error) => return failure(error),
        };
        let open = match json_array(&open_cells_json, "the open cells") {
            Ok(open) => open
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<String>>(),
            Err(error) => return failure(error),
        };

        let answer = with_handle(&handle, |entry| {
            entry.registry.load(entries, &open);
            json!({
                "ok": true,
                "entries": entry.registry.entries().into_iter().map(entry_json).collect::<Vec<_>>(),
            })
        });

        answer.map_or_else(|error| failure(error), |answer| answer.to_string())
    }

    /// Attach the open cells: claim what a file left from sharing, and seed a
    /// file the registry knows nothing about from the global library, so
    /// bookmarks follow a file opened outside the playlist it was made in.
    ///
    /// `cells` are the open cells in grid order. Nothing is written back here:
    /// a seed is a registry change only until the viewer marks something.
    pub fn attach_cells(handle: String, cells_json: String) -> String {
        let cells = match cells_from_json(&cells_json, "the cells") {
            Ok(cells) => cells,
            Err(error) => return failure(error),
        };

        let answer = with_handle(&handle, |entry| {
            let mut seeded = Vec::new();

            for cell in &cells {
                if !entry.registry.is_shared() {
                    entry.registry.claim(&cell.uri, &cell.cell);
                }

                let scope = if entry.registry.is_shared() {
                    None
                } else {
                    Some(cell.cell.as_str())
                };

                if !entry.registry.get(&cell.uri, scope).is_empty() {
                    continue;
                }

                let library = entry.store.bookmarks_for(&cell.uri);
                if library.is_empty() {
                    continue;
                }

                if entry.registry.add(&cell.uri, scope, library) {
                    seeded.push(cell.cell.clone());
                }
            }

            seeded
        });

        match answer {
            Ok(seeded) => json!({
                "ok": true,
                "seeded": seeded,
                "entries": with_handle(&handle, |entry| {
                    entry.registry.entries().into_iter().map(entry_json).collect::<Vec<_>>()
                })
                .unwrap_or_default(),
            })
            .to_string(),
            Err(error) => failure(error),
        }
    }

    /// The playlist entries to save, as the `.gpls` `bookmarks` array
    /// (`bookmarks_to_save`): only the cells still open.
    pub fn playlist_entries(handle: String, open_cells_json: String) -> String {
        let open = match json_array(&open_cells_json, "the open cells") {
            Ok(open) => open
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<String>>(),
            Err(error) => return failure(error),
        };

        match with_handle(&handle, |entry| entry.registry.playlist_entries(&open)) {
            Ok(entries) => json!({
                "ok": true,
                "entries": entries.iter().map(|entry| json!({
                    "uri": entry.uri,
                    "cell": entry.cell,
                    "bookmarks": entry.bookmarks.iter().map(bookmark_value).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            })
            .to_string(),
            Err(error) => failure(error),
        }
    }

    /// The registry entries as they are, for the manager's table and for tests.
    pub fn entries(handle: String) -> String {
        match with_handle(&handle, |entry| {
            entry.registry.entries().into_iter().map(entry_json).collect::<Vec<_>>()
        }) {
            Ok(entries) => json!({"ok": true, "entries": entries}).to_string(),
            Err(error) => failure(error),
        }
    }

    /// Drop the entries of cells gone, answering whether any were
    /// (`forget_bookmarks_of_cells_gone`).
    pub fn forget_cells_gone(handle: String, open_cells_json: String) -> String {
        let open = match json_array(&open_cells_json, "the open cells") {
            Ok(open) => open
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<String>>(),
            Err(error) => return failure(error),
        };

        match with_handle(&handle, |entry| entry.registry.forget_cells_gone(&open)) {
            Ok(dirty) => json!({"ok": true, "changed": dirty}).to_string(),
            Err(error) => failure(error),
        }
    }

    /// The question to ask before changing how bookmarks are kept, or nothing:
    /// `{ok, needed, kind?, prompt?}` (`confirm_bookmarks_shared`).
    pub fn share_prompt(handle: String, is_shared: bool, cells_json: String) -> String {
        let cells = match cells_from_json(&cells_json, "the cells") {
            Ok(cells) => cells,
            Err(error) => return failure(error),
        };

        match with_handle(&handle, |entry| entry.registry.share_prompt(is_shared, &cells)) {
            Ok(None) => json!({"ok": true, "needed": false}).to_string(),
            Ok(Some(prompt)) => json!({
                "ok": true,
                "needed": true,
                "kind": match prompt.kind {
                    super::registry::ShareKind::StopSharing => "stopSharing",
                    super::registry::ShareKind::Merge => "merge",
                },
                "prompt": {
                    "title": prompt.title,
                    "text": prompt.text,
                    "info": prompt.info,
                    "files": prompt.files.iter().map(|file| json!({
                        "name": file.name,
                        "cells": file.cells,
                    })).collect::<Vec<_>>(),
                    "more": prompt.more,
                    "confirm": prompt.confirm,
                    "cancel": prompt.cancel,
                },
            })
            .to_string(),
            Err(error) => failure(error),
        }
    }

    /// Share the bookmarks between the cells, or give each its own, over the
    /// open cells in grid order (`set_bookmarks_shared`).
    ///
    /// After sharing, each file's merged list is written back to its library,
    /// so a restart shows the same bookmarks the viewer just saw.
    pub fn set_shared(handle: String, is_shared: bool, cells_json: String) -> String {
        let cells = match cells_from_json(&cells_json, "the cells") {
            Ok(cells) => cells,
            Err(error) => return failure(error),
        };

        let answer = with_handle(&handle, |entry| {
            let changed = entry.registry.set_shared(is_shared, &cells);

            let shared: Vec<(String, Vec<Bookmark>)> = entry
                .registry
                .entries()
                .into_iter()
                .filter(|current| current.cell.is_none())
                .map(|current| (current.uri.clone(), current.bookmarks.clone()))
                .collect();

            let mut failed = None;
            for (uri, bookmarks) in shared {
                if let Err(error) = entry.store.set(&uri, bookmarks) {
                    failed = Some(error.to_string());
                }
            }

            (changed, failed)
        });

        match answer {
            Ok((changed, None)) => json!({
                "ok": true,
                "changed": changed,
                "isShared": is_shared,
            })
            .to_string(),
            Ok((_, Some(error))) => failure(error),
            Err(error) => failure(error),
        }
    }

    /// Remember what a closed cell looked like, to tell its bookmarks apart.
    pub fn remember_cell(
        handle: String,
        cell: String,
        title: String,
        color: String,
    ) -> String {
        match with_handle(&handle, |entry| entry.registry.remember_cell(&cell, title, color)) {
            Ok(()) => json!({"ok": true}).to_string(),
            Err(error) => failure(error),
        }
    }

    /// What a closed cell was called and coloured, or `null`.
    pub fn cell_look(handle: String, cell: String) -> String {
        match with_handle(&handle, |entry| entry.registry.cell_look(&cell)) {
            Ok(Some((title, color))) => {
                json!({"ok": true, "title": title, "color": color}).to_string()
            }
            Ok(None) => json!({"ok": true, "look": null}).to_string(),
            Err(error) => failure(error),
        }
    }

    // -- the pure rules the UI leans on --------------------------------

    /// `ms_time_txt`: `03:27.412` (or to `digits` places), laid out for a video
    /// `lengthMs` long.
    pub fn ms_time_txt(time_ms: i64, length_ms: Option<i64>, strip: bool, digits: u32) -> String {
        ms_time_txt(time_ms, length_ms, strip, digits)
    }

    /// `timestamp_txt`: `3:27`, or `1:02:03` in an hour-long video.
    pub fn timestamp_txt(time_ms: i64, length_ms: i64, is_precise: bool) -> String {
        timestamp_txt(time_ms, length_ms, is_precise)
    }

    /// `timed_title`: a name with where it is after a tab, for a menu.
    pub fn timed_title(name: String, start_ms: i64, length_ms: i64) -> String {
        timed_title(&name, start_ms, length_ms)
    }

    /// `default_bookmark_name`: `Bookmark 3` for index 2.
    pub fn default_bookmark_name(index: u32) -> String {
        rule_default_bookmark_name(index as usize)
    }

    /// `bookmarks_txt`: a file's bookmarks as timestamps, one to a line.
    pub fn bookmarks_txt(bookmarks_json: String, length_ms: i64, is_precise: bool) -> String {
        match bookmarks_from_json(&bookmarks_json, "the bookmarks") {
            Ok(bookmarks) => rule_bookmarks_txt(&bookmarks, length_ms, is_precise),
            Err(_) => String::new(),
        }
    }

    /// `parse_bookmarks_txt`: the bookmarks in timestamps, one to a line.
    pub fn parse_bookmarks_txt(text: String) -> String {
        json!({
            "ok": true,
            "bookmarks": rule_parse_bookmarks_txt(&text)
                .iter()
                .map(bookmark_value)
                .collect::<Vec<_>>(),
        })
        .to_string()
    }

    /// `new_in_txt`: those of the timestamps a file does not have yet.
    pub fn new_in_txt(bookmarks_json: String, text: String, length_ms: i64) -> String {
        let bookmarks = match bookmarks_from_json(&bookmarks_json, "the bookmarks") {
            Ok(bookmarks) => bookmarks,
            Err(error) => return failure(error),
        };

        json!({
            "ok": true,
            "bookmarks": rule_new_in_txt(&bookmarks, &text, length_ms)
                .iter()
                .map(bookmark_value)
                .collect::<Vec<_>>(),
        })
        .to_string()
    }

    /// `bookmark_at`: which bookmark the video is at, the nearest.
    pub fn bookmark_at(bookmarks_json: String, time_ms: i64) -> String {
        let bookmarks = match bookmarks_from_json(&bookmarks_json, "the bookmarks") {
            Ok(bookmarks) => bookmarks,
            Err(error) => return failure(error),
        };

        json!({"ok": true, "index": rule_bookmark_at(&bookmarks, time_ms)}).to_string()
    }

    /// `next_bookmark_index` / `previous_bookmark_index` inside a loop stretch:
    /// `direction` is `1` for next, `-1` for previous.
    pub fn step_bookmark_index(
        bookmarks_json: String,
        time_ms: i64,
        start_ms: i64,
        end_ms: i64,
        direction: i32,
    ) -> String {
        let bookmarks = match bookmarks_from_json(&bookmarks_json, "the bookmarks") {
            Ok(bookmarks) => bookmarks,
            Err(error) => return failure(error),
        };

        let index = if direction >= 0 {
            next_bookmark_index(&bookmarks, time_ms, start_ms, end_ms)
        } else {
            previous_bookmark_index(&bookmarks, time_ms, start_ms, end_ms)
        };

        json!({"ok": true, "index": index}).to_string()
    }

    /// `next_bookmark_round`: which of a marker's bookmarks a click goes to.
    pub fn next_bookmark_round(bookmarks_json: String, time_ms: i64) -> String {
        let bookmarks = match bookmarks_from_json(&bookmarks_json, "the bookmarks") {
            Ok(bookmarks) => bookmarks,
            Err(error) => return failure(error),
        };

        json!({"ok": true, "index": next_bookmark_round(&bookmarks, time_ms)}).to_string()
    }

    /// `merged`: several lists of one file's bookmarks made one.
    pub fn merged(lists_json: String) -> String {
        let lists = match json_array(&lists_json, "the lists") {
            Ok(lists) => lists,
            Err(error) => return failure(error),
        };

        let parsed: Vec<Vec<Bookmark>> = lists
            .iter()
            .map(|list| {
                list.as_array()
                    .map(|items| items.iter().filter_map(bookmark_from_json).collect())
                    .unwrap_or_default()
            })
            .collect();

        json!({
            "ok": true,
            "bookmarks": merged(&parsed).iter().map(bookmark_value).collect::<Vec<_>>(),
        })
        .to_string()
    }

    // -- chapters -----------------------------------------------------

    /// A session's chapters and the chapter it is in (`chapter-list`, with the
    /// current one worked out from where the video is), read on file load and
    /// on a poll tick: `{ok, chapters, index, mpvIndex}`. An unknown session
    /// answers `ok:false`, never a panic.
    pub fn read_chapters(session_id: String) -> String {
        let session = match engine_handle().session(&session_id) {
            Ok(session) => session,
            Err(_) => return failure("unknown session"),
        };

        let list = match session.chapter_list_json() {
            Ok(list) => list,
            Err(error) => return failure(error.to_string()),
        };

        let chapters = match list {
            Some(json) => match super::chapters::parse_chapter_list_json(&json) {
                Ok(chapters) => chapters,
                Err(error) => return failure(error.to_string()),
            },
            None => Vec::new(),
        };

        let snapshot = session.snapshot();
        let cleaned = clean_chapters(&chapters, snapshot.duration_ms);
        let index = chapter_index_at(&cleaned, session.live_position_ms());

        // mpv's own `chapter` property, kept beside the rule's answer: the two
        // agree on a clean file, and a disagreement is worth seeing.
        let mpv_index = session
            .av_property_string("chapter")
            .ok()
            .flatten()
            .and_then(|index| index.trim().parse::<i64>().ok());

        json!({
            "ok": true,
            "chapters": cleaned.iter().map(|chapter| json!({
                "start_ms": chapter.start_ms,
                "name": chapter.name,
            })).collect::<Vec<_>>(),
            "index": index,
            "mpvIndex": mpv_index,
            "durationMs": snapshot.duration_ms,
        })
        .to_string()
    }

    /// `clean_chapters`: the chapters worth offering, in order and once each.
    pub fn clean_chapters(chapters_json: String, length_ms: i64) -> String {
        let chapters = match chapters_from_json(&chapters_json, "the chapters") {
            Ok(chapters) => chapters,
            Err(error) => return failure(error),
        };

        let cleaned = clean_chapters(&chapters, length_ms);
        json!({
            "ok": true,
            "chapters": cleaned.iter().map(|chapter| json!({
                "start_ms": chapter.start_ms,
                "name": chapter.name,
            })).collect::<Vec<_>>(),
        })
        .to_string()
    }

    /// `chapter_index_at`: which chapter a time is in, `null` before the first.
    pub fn chapter_index(chapters_json: String, time_ms: i64) -> String {
        match chapters_from_json(&chapters_json, "the chapters") {
            Ok(chapters) => json!({
                "ok": true,
                "index": chapter_index_at(&chapters, time_ms),
            })
            .to_string(),
            Err(error) => failure(error),
        }
    }

    /// `chapter_span`: where a chapter starts and where the next takes over.
    pub fn chapter_span(chapters_json: String, index: u32, length_ms: i64) -> String {
        let chapters = match chapters_from_json(&chapters_json, "the chapters") {
            Ok(chapters) => chapters,
            Err(error) => return failure(error),
        };

        match chapter_span(&chapters, index as usize, length_ms) {
            Ok((start_ms, end_ms)) => {
                json!({"ok": true, "start_ms": start_ms, "end_ms": end_ms}).to_string()
            }
            Err(error) => failure(error.to_string()),
        }
    }

    /// `span_at`: the stretch between chapter starts a time is in.
    pub fn span_at(chapters_json: String, time_ms: i64, length_ms: i64) -> String {
        match chapters_from_json(&chapters_json, "the chapters") {
            Ok(chapters) => {
                let (start_ms, end_ms) = span_at(&chapters, time_ms, length_ms);
                json!({"ok": true, "start_ms": start_ms, "end_ms": end_ms}).to_string()
            }
            Err(error) => failure(error),
        }
    }

    /// `next_stop` / `previous_stop` inside a loop stretch: `direction` is `1`
    /// for next, `-1` for previous.
    pub fn chapter_stop(
        chapters_json: String,
        time_ms: i64,
        start_ms: i64,
        end_ms: i64,
        direction: i32,
    ) -> String {
        let chapters = match chapters_from_json(&chapters_json, "the chapters") {
            Ok(chapters) => chapters,
            Err(error) => return failure(error),
        };

        if direction >= 0 {
            return json!({
                "ok": true,
                "stop_ms": next_stop(&chapters, time_ms, start_ms, end_ms),
            })
            .to_string();
        }

        json!({
            "ok": true,
            "stop_ms": previous_stop(&chapters, time_ms, start_ms, end_ms),
        })
        .to_string()
    }

    /// The chapters as the seek bar marks them.
    pub fn chapter_marks(chapters_json: String) -> String {
        match chapters_from_json(&chapters_json, "the chapters") {
            Ok(chapters) => json!({
                "ok": true,
                "marks": chapter_marks(&chapters),
            })
            .to_string(),
            Err(error) => failure(error),
        }
    }

    /// Read chapters from JSON a backend produced (the parser the real
    /// `chapter-list` read runs, exposed so a headless test can prove it).
    pub fn parse_chapter_list(json: String) -> String {
        match super::chapters::parse_chapter_list_json(&json) {
            Ok(chapters) => json!({
                "ok": true,
                "chapters": chapters.iter().map(|chapter| json!({
                    "start_ms": chapter.start_ms,
                    "name": chapter.name,
                })).collect::<Vec<_>>(),
            })
            .to_string(),
            Err(error) => failure(error.to_string()),
        }
    }
}
