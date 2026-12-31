//! The `MediaLists` nshm TSX imports (P3.5, issue #29).
//!
//! Thin, stateless string-in/string-out functions over the pure modules: the
//! `.m3u` reader and writer, the list-order rules, the bookmark backup shape
//! and the one real file operation this feature has — moving a file to the
//! macOS Trash through [`super::trash_macos`].
//!
//! Everything the UI needs that is not here is policy it computes from the
//! data it already has (the scope filters, the selection set, the pending
//! seek), and every port a test needs is injected on the TS side, so a
//! headless test never reaches this module's filesystem methods.

use nsh_core::prelude::*;
use serde_json::{Value, json};

use crate::media_lists::bookmarks_io::{export_bookmarks_json, parse_bookmarks_import};
use crate::media_lists::delete_policy::{
    DeleteBlock, DeleteMode, DeleteVideoParams, is_active_deletable,
};
use crate::media_lists::m3u::{
    M3uItem, is_list_file_name, is_list_path, m3u_text, parse_m3u_local, read_m3u_file,
};
use crate::media_lists::order::{OrderItem, in_order, sorted_indices};
use crate::playlist::enums::ListSort;

/// One parsed entry as JSON, the one shape the TS side reads.
fn item_json(item: &M3uItem, check_exists: bool) -> Value {
    json!({
        "uri": item.uri,
        "uri_is_path": item.uri_is_path,
        "is_missing": check_exists && item.is_local_missing(),
        "title": item.title,
        "duration_ms": item.duration_ms,
        "group": item.group,
        "user_agent": item.user_agent,
        "referrer": item.referrer,
        "aspect_ratio": item.aspect_ratio,
        "crop_ratio": item.crop_ratio,
        "is_added": item.is_added,
        "display_name": item.display_name(),
    })
}

/// The failure answer every method shares.
fn failure(message: impl Into<String>) -> String {
    json!({ "ok": false, "error": message.into() }).to_string()
}

/// One item from the TS side's JSON.
fn item_from_json(value: &Value) -> Option<M3uItem> {
    let object = value.as_object()?;

    Some(M3uItem {
        uri: object.get("uri")?.as_str()?.to_owned(),
        uri_is_path: object
            .get("uri_is_path")
            .and_then(Value::as_bool)
            .unwrap_or_else(|| !object.get("uri").and_then(Value::as_str).unwrap_or("").contains("://")),
        title: object.get("title").and_then(Value::as_str).map(str::to_owned),
        duration_ms: object.get("duration_ms").and_then(Value::as_i64),
        group: object.get("group").and_then(Value::as_str).map(str::to_owned),
        user_agent: object.get("user_agent").and_then(Value::as_str).map(str::to_owned),
        referrer: object.get("referrer").and_then(Value::as_str).map(str::to_owned),
        aspect_ratio: object.get("aspect_ratio").and_then(Value::as_str).map(str::to_owned),
        crop_ratio: object.get("crop_ratio").and_then(Value::as_str).map(str::to_owned),
        is_added: object.get("is_added").and_then(Value::as_bool).unwrap_or(false),
    })
}

fn order_item_from_json(value: &Value) -> Option<OrderItem> {
    let object = value.as_object()?;
    let uri = object.get("uri")?.as_str()?.to_owned();

    Some(OrderItem {
        uri_is_path: object
            .get("uri_is_path")
            .and_then(Value::as_bool)
            .unwrap_or_else(|| !uri.contains("://")),
        uri,
        title: object.get("title").and_then(Value::as_str).map(str::to_owned),
        duration_ms: object.get("duration_ms").and_then(Value::as_i64),
        group: object.get("group").and_then(Value::as_str).map(str::to_owned),
        view_count: object.get("view_count").and_then(Value::as_i64),
        published: object.get("published").and_then(Value::as_i64),
    })
}

/// The list, ordering, bookmark-backup and Trash functions TSX calls.
#[module]
pub struct MediaLists;

#[module]
impl MediaLists {
    /// Read a list's text for the local player: `{ok, name, items,
    /// network_skipped, notice}`, or `{ok:false, error}` for an HLS stream's
    /// own playlist.
    pub fn parse_m3u_local(text: String, base_dir: Option<String>, check_exists: bool) -> String {
        let base = base_dir.as_deref().map(std::path::Path::new);

        match parse_m3u_local(&text, base) {
            Ok(list) => json!({
                "ok": true,
                "name": list.name,
                "items": list.items.iter().map(|item| item_json(item, check_exists)).collect::<Vec<_>>(),
                "network_skipped": list.network_skipped,
                "notice": list.notice,
            })
            .to_string(),
            Err(error) => failure(error.to_string()),
        }
    }

    /// Read a `.m3u` file from disk the same way.
    pub fn read_m3u_file(path: String, check_exists: bool) -> String {
        match read_m3u_file(&path) {
            Ok(list) => json!({
                "ok": true,
                "name": list.name,
                "items": list.items.iter().map(|item| item_json(item, check_exists)).collect::<Vec<_>>(),
                "network_skipped": list.network_skipped,
                "notice": list.notice,
            })
            .to_string(),
            Err(error) => failure(error.to_string()),
        }
    }

    /// Write a list as an extended M3U: `{ok, text}`.
    pub fn export_m3u(name: String, items_json: String, base_dir: Option<String>) -> String {
        let Ok(values) = serde_json::from_str::<Vec<Value>>(&items_json) else {
            return failure("the items are not a JSON array");
        };

        let items: Vec<M3uItem> = values.iter().filter_map(item_from_json).collect();
        let base = base_dir.as_deref().map(std::path::Path::new);

        json!({ "ok": true, "text": m3u_text(&name, &items, base) }).to_string()
    }

    /// Whether a file name is a player list file (`.m3u`, `.m3u8`, `.pls`,
    /// `.xspf` — `.gpls` is not one of them).
    pub fn is_list_file_name(name: String) -> bool {
        is_list_file_name(&name)
    }

    /// Whether a path is a list file or a folder read as a list.
    pub fn is_list_path_str(path: String) -> bool {
        is_list_path(path)
    }

    /// The places of the items in the chosen order: `{ok, indices}`. A list
    /// `sort` of `""` or `"original"` keeps the order it has.
    pub fn sort_list_items(
        items_json: String,
        sort: String,
        base_dir: Option<String>,
        is_reversed: bool,
    ) -> String {
        let Ok(values) = serde_json::from_str::<Vec<Value>>(&items_json) else {
            return failure("the items are not a JSON array");
        };

        let items: Vec<OrderItem> = values.iter().filter_map(order_item_from_json).collect();
        let base = base_dir.as_deref();

        let indices = match ListSort::parse(&sort) {
            Some(list_sort) => {
                let mut indices = sorted_indices(&items, list_sort, base, Some(0));
                if is_reversed {
                    indices.reverse();
                }
                indices
            }
            None => in_order(&items, None, is_reversed, base, Some(0)),
        };

        json!({ "ok": true, "indices": indices }).to_string()
    }

    /// Write the bookmark backup: `{ok, text}`.
    pub fn export_bookmarks(entries_json: String) -> String {
        let Ok(values) = serde_json::from_str::<Vec<Value>>(&entries_json) else {
            return failure("the entries are not a JSON array");
        };

        let mut entries = Vec::new();

        for value in &values {
            let Ok(entry) = serde_json::from_value::<crate::playlist::model::FileBookmarks>(value.clone())
            else {
                continue;
            };
            entries.push(entry);
        }

        json!({ "ok": true, "text": export_bookmarks_json(&entries) }).to_string()
    }

    /// Read a bookmark backup with upstream's tolerance: `{ok, entries,
    /// rejected_files, dropped_bookmarks}`, or `{ok:false, error}`.
    pub fn import_bookmarks(text: String) -> String {
        match parse_bookmarks_import(&text) {
            Ok(import) => json!({
                "ok": true,
                "entries": import.entries,
                "rejected_files": import.rejected_files,
                "dropped_bookmarks": import.dropped_bookmarks,
            })
            .to_string(),
            Err(error) => failure(error.to_string()),
        }
    }

    /// Write a text file (a saved `.m3u`) atomically: `{ok, path}`.
    pub fn write_text_file(path: String, text: String) -> String {
        match crate::playlist::write_text_atomically(std::path::Path::new(&path), &text) {
            Ok(()) => json!({ "ok": true, "path": path }).to_string(),
            Err(error) => failure(error.to_string()),
        }
    }

    /// Move one file to the macOS Trash: `{ok, trash_path}`, or
    /// `{ok:false, error}` with the system's own reason. **Never deletes.**
    pub fn move_to_trash(path: String) -> String {
        match crate::media_lists::trash_macos::move_to_trash(&path) {
            Ok(trash_path) => json!({
                "ok": true,
                "trash_path": trash_path.to_string_lossy(),
            })
            .to_string(),
            Err(error) => failure(error),
        }
    }

    /// Whether a cell's file is one this app will move to the Trash, using the
    /// **production** predicate (real `is_list_path`): `{ok, deletable}`.
    pub fn is_active_deletable(
        uri: String,
        is_local_file: bool,
        read_as_list: bool,
        is_deleting: bool,
        delete_mode: Option<String>,
    ) -> bool {
        struct Probe {
            block: Option<DeleteBlock>,
            is_deleting: bool,
        }

        impl crate::media_lists::delete_policy::TrashFlowPorts for Probe {
            fn is_deleting(&self) -> bool {
                self.is_deleting
            }
            fn active_block(&self) -> Option<DeleteBlock> {
                self.block.clone()
            }
            fn blocks(&self) -> Vec<DeleteBlock> {
                Vec::new()
            }
            fn is_list_path(&self, uri: &str) -> bool {
                is_list_path(uri)
            }
            fn file_exists(&self, _path: &str) -> bool {
                true
            }
            fn confirm(&mut self, _file_name: &str) -> bool {
                false
            }
            fn release(&mut self, _block_id: &str) {}
            fn reload(&mut self, _block_id: &str) {}
            fn go_on_from_deleted(&mut self, _block_id: &str) {}
            fn trash(&mut self, _path: &str) -> Result<(), String> {
                Err("not a real trash port".to_owned())
            }
            fn notice(&mut self, _message: &str) {}
            fn remove_from_lists(&mut self, _file_key: &str) -> usize {
                0
            }
            fn forget_bookmarks(&mut self, _file_key: &str) -> usize {
                0
            }
        }

        let block = DeleteBlock {
            id: "active".to_owned(),
            is_active: true,
            is_local_file,
            video_params: Some(DeleteVideoParams {
                uri,
                uri_is_path: true,
                read_as_list,
            }),
            played_uri: None,
        };

        let probe = Probe {
            block: Some(block),
            is_deleting,
        };

        // A stored `permanent` mode is a disabled action, not a permanent one.
        let mode = delete_mode
            .as_deref()
            .and_then(DeleteMode::parse)
            .unwrap_or_default();

        let deletable = is_active_deletable(&probe);

        // The action is also disabled while the stored mode is `permanent`,
        // which this app refuses to act on (`DeleteMode` has no "disabled"
        // value upstream; the disabled state is this policy gate).
        deletable && mode == DeleteMode::Trash
    }
}
