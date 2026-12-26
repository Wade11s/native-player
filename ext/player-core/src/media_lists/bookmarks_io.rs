//! Bookmark backups in upstream's own JSON shape (P3.5, issue #29).
//!
//! Upstream GridPlayer keeps a file's bookmarks as a `FileBookmarks` entry
//! (`gridplayer/models/file_bookmarks.py`):
//!
//! ```json
//! {"uri": "/media/film.mkv", "cell": null,
//!  "bookmarks": [{"time_ms": 12000, "name": "Intro", "color": "#ff0000"}]}
//! ```
//!
//! and reads a backup the tolerant way `_drop_broken_bookmarks` does: one bad
//! bookmark costs that bookmark only, never its file's others. This module is
//! the pure half of that export and import; the app's bookmark store
//! (`bookmarks::BookmarkLibraryStore`, P2.5) does the merging, so nothing here
//! writes a file.
//!
//! The two rules the shape carries, both upstream's:
//!
//! - `time_ms` is a non-negative whole number of milliseconds and a bookmark's
//!   identity within its file;
//! - `color` is `#rrggbb` lowercased, and **any** other value degrades to
//!   `null` rather than dropping the bookmark (a hand-edited backup must not
//!   cost a mark its place);
//! - a file's bookmarks are first to last with at most one per millisecond,
//!   the **first** of those at one winning (upstream
//!   `utils/bookmarks.py::in_order`, which fills `{time: bookmark for bookmark
//!   in reversed(bookmarks)}` so the earlier assignment — the first in the
//!   list — survives).

use serde_json::{Value, json};

use crate::playlist::model::{Bookmark, FileBookmarks, bookmark_color};

/// One backup's worth of entries, and what tolerance dropped.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BookmarkImport {
    /// The files whose bookmarks came through, first to last.
    pub entries: Vec<FileBookmarks>,
    /// How many top-level entries were not a file object at all.
    pub rejected_files: usize,
    /// How many individual bookmarks were dropped as broken.
    pub dropped_bookmarks: usize,
}

/// A backup that is not a JSON array of file entries at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookmarkImportError {
    /// Why it could not be read.
    pub reason: String,
}

impl std::fmt::Display for BookmarkImportError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.reason)
    }
}

impl std::error::Error for BookmarkImportError {}

/// A backup as the one JSON document upstream reads: an array of
/// `FileBookmarks`, every bookmark in order.
///
/// This is also what an export writes: the entries as given, with each file's
/// bookmarks put through upstream's `in_order` so a backup never carries two
/// marks at one place.
pub fn export_bookmarks_json(entries: &[FileBookmarks]) -> String {
    let cleaned: Vec<Value> = entries
        .iter()
        .map(|entry| {
            let bookmarks: Vec<Bookmark> =
                FileBookmarks::sort_bookmarks(entry.bookmarks.iter().map(normalized).collect());

            // The backup's own shape: `cell` is written even as `null`, which
            // is the one place it differs from a `.gpls` entry (that omits it).
            json!({
                "uri": entry.uri,
                "cell": entry.cell,
                "bookmarks": bookmarks,
            })
        })
        .collect();

    serde_json::to_string_pretty(&Value::Array(cleaned)).unwrap_or_else(|_| "[]".to_owned())
}

/// A bookmark as a backup may write it: the colour normalized to `#rrggbb`
/// (a hand-made value degrades rather than being written back wrong), the rest
/// untouched. Upstream's model normalizes on the way in, so an export from a
/// real store already holds one; doing it here too makes an export from any
/// caller safe.
fn normalized(bookmark: &Bookmark) -> Bookmark {
    let color = bookmark
        .color
        .as_deref()
        .and_then(|color| bookmark_color(Some(&Value::String(color.to_owned()))));

    Bookmark {
        time_ms: bookmark.time_ms,
        name: bookmark.name.clone(),
        color,
        extra: Default::default(),
    }
}

/// Read a backup with upstream's tolerance.
///
/// A top-level value that is not an array is a clean error (nothing is
/// imported, and the caller's store is untouched). Inside the array, anything
/// that is not an object is skipped and counted; a file entry needs a string
/// `uri`, and its `bookmarks` array is read one item at a time so a broken one
/// only costs itself.
pub fn parse_bookmarks_import(text: &str) -> Result<BookmarkImport, BookmarkImportError> {
    let value: Value = serde_json::from_str(text).map_err(|error| BookmarkImportError {
        reason: format!("this is not a bookmark backup: {error}"),
    })?;

    let Value::Array(items) = value else {
        return Err(BookmarkImportError {
            reason: "a bookmark backup is a JSON array of files".to_owned(),
        });
    };

    let mut import = BookmarkImport::default();

    for item in items {
        let Value::Object(object) = item else {
            import.rejected_files += 1;
            continue;
        };

        let Some(Value::String(uri)) = object.get("uri") else {
            import.rejected_files += 1;
            continue;
        };

        let cell = match object.get("cell") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => match uuid::Uuid::parse_str(text) {
                Ok(cell) => Some(cell),
                // Upstream validates the field, so a malformed one costs the
                // entry rather than becoming a silently different cell.
                Err(_) => {
                    import.rejected_files += 1;
                    continue;
                }
            },
            Some(_) => {
                import.rejected_files += 1;
                continue;
            }
        };

        let mut bookmarks: Vec<Bookmark> = Vec::new();

        match object.get("bookmarks") {
            None | Some(Value::Null) => {}
            Some(Value::Array(list)) => {
                for bookmark in list {
                    match Bookmark::from_value(bookmark) {
                        Some(bookmark) => bookmarks.push(bookmark),
                        None => import.dropped_bookmarks += 1,
                    }
                }
            }
            Some(_) => {
                import.rejected_files += 1;
                continue;
            }
        }

        import.entries.push(FileBookmarks {
            uri: uri.clone(),
            cell,
            bookmarks: FileBookmarks::sort_bookmarks(bookmarks),
            extra: Default::default(),
        });
    }

    Ok(import)
}

/// A file entry as a backup writes it, from what the store holds.
pub fn file_bookmarks(uri: impl Into<String>, cell: Option<uuid::Uuid>, bookmarks: Vec<Bookmark>) -> FileBookmarks {
    FileBookmarks {
        uri: uri.into(),
        cell,
        bookmarks: FileBookmarks::sort_bookmarks(bookmarks),
        extra: Default::default(),
    }
}
