//! The global per-file bookmark library: `<dataDir>/bookmarks.json` (P2.5,
//! issue #20).
//!
//! Issue #20 asks for bookmarks that **follow a file outside its playlist**, so
//! this file is the per-file source of truth the playlist's
//! [`BookmarksRegistry`](super::registry::BookmarksRegistry) falls back to: the
//! registry holds what a `.gpls` says, this holds what the viewer marked for a
//! file wherever it was opened. ADR `0020` has the truth table.
//!
//! The rules that are not negotiable:
//!
//! - **One atomic write per change**, through the settings store's own
//!   `write_text_atomically`: a crash leaves the old file, never half of one.
//! - **A corrupt file is never destroyed by a read.** Loading answers an empty
//!   library and a warning, and the file is left exactly as it was until the
//!   viewer really changes a bookmark; only then is it replaced.
//! - **Everything written is validated by the playlist codec's own rules**
//!   (`time_ms >= 0`, `color` a lowercase `#rrggbb`, one bookmark per place):
//!   this file and a `.gpls` can never disagree about what a bookmark is.
//!
//! The schema is deliberately flat and sorted by the file's key, so the same
//! bookmarks always write the same bytes:
//!
//! ```json
//! {"version": 1,
//!  "files": [{"uri": "/media/Movie.mkv",
//!             "bookmarks": [{"time_ms": 10000, "name": "Goal", "color": "#ff0000"}]}]}
//! ```

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::playlist::{Bookmark, FileBookmarks};

use super::rules::{bookmark_color, file_key, in_order};

/// The library's file name under the app's data directory.
pub const BOOKMARKS_FILE: &str = "bookmarks.json";

/// The schema version this build writes.
pub const LIBRARY_VERSION: u32 = 1;

/// What writing the library went wrong with.
#[derive(Debug, Error)]
pub enum BookmarkStoreError {
    /// The directory or the file could not be written.
    #[error("bookmarks.json could not be written: {0}")]
    Write(String),
}

/// One file's bookmarks in the library.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LibraryFile {
    /// The file, spelled as it was first marked.
    pub uri: String,
    /// Its bookmarks, first to last, one to a place.
    pub bookmarks: Vec<Bookmark>,
}

/// The JSON document the file holds.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct LibraryDocument {
    version: u32,
    files: Vec<LibraryFile>,
}

/// The per-file bookmark library, held in memory and written through.
#[derive(Debug, Clone)]
pub struct BookmarkLibraryStore {
    path: PathBuf,
    files: Vec<LibraryFile>,
    /// What a corrupt file said, if it was one; `Some` until a real change
    /// replaces it.
    warning: Option<String>,
}

impl BookmarkLibraryStore {
    /// Open the library in `directory`, creating the directory if it is not
    /// there and reading `bookmarks.json` if it is.
    ///
    /// A file that is not JSON, or not this schema, is **not** an error: it is
    /// a warning and an empty library, so a bookmarks file from a newer build
    /// or a half-copied one never costs the app its startup and never gets
    /// destroyed by being read.
    pub fn open(directory: impl AsRef<Path>) -> Self {
        let directory = directory.as_ref();
        let _ = std::fs::create_dir_all(directory);
        Self::open_at(directory.join(BOOKMARKS_FILE))
    }

    /// Open the library at an exact path (for tests and for a data directory
    /// the shell computed itself).
    pub fn open_at(path: impl Into<PathBuf>) -> Self {
        let path = path.into();

        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Self {
                    path,
                    files: Vec::new(),
                    warning: None,
                };
            }
            Err(error) => {
                return Self {
                    path,
                    files: Vec::new(),
                    warning: Some(format!("{BOOKMARKS_FILE} could not be read: {error}")),
                };
            }
        };

        match Self::parse(&text) {
            Ok(files) => Self {
                path,
                files,
                warning: None,
            },
            Err(warning) => {
                // Preserve the corrupt/newer-version file before a future write can replace it.
                let warning = match backup_corrupt_bookmarks(&path) {
                    Ok(backup) => format!("{warning}; moved aside to {}", backup.display()),
                    Err(error) => format!("{warning}; backup failed: {error}"),
                };
                Self {
                    path,
                    files: Vec::new(),
                    warning: Some(warning),
                }
            }
        }
    }

    /// The file the library lives in.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// What a corrupt file said, if this library came from one.
    pub fn warning(&self) -> Option<&str> {
        self.warning.as_deref()
    }

    /// Every file's bookmarks, sorted by the file's key.
    pub fn files(&self) -> &[LibraryFile] {
        &self.files
    }

    /// One file's bookmarks, first to last.
    pub fn bookmarks_for(&self, uri: &str) -> Vec<Bookmark> {
        let key = file_key(uri);

        self.files
            .iter()
            .find(|file| file_key(&file.uri) == key)
            .map(|file| file.bookmarks.clone())
            .unwrap_or_default()
    }

    /// Put `bookmarks` in place of the file's, writing the library; answering
    /// whether anything changed. Write happens before committing `self.files`
    /// so a failed write leaves in-memory state matching disk.
    pub fn set(&mut self, uri: &str, bookmarks: Vec<Bookmark>) -> Result<bool, BookmarkStoreError> {
        let bookmarks = normalize(bookmarks);
        let key = file_key(uri);

        let mut next = self.files.clone();
        let existing = next.iter().position(|file| file_key(&file.uri) == key);

        match existing {
            Some(index) => {
                if next[index].bookmarks == bookmarks {
                    return Ok(false);
                }

                if bookmarks.is_empty() {
                    next.remove(index);
                } else {
                    next[index].bookmarks = bookmarks;
                }
            }
            None => {
                if bookmarks.is_empty() {
                    return Ok(false);
                }

                next.push(LibraryFile {
                    uri: uri.to_owned(),
                    bookmarks,
                });
            }
        }

        next.sort_by(|left, right| file_key(&left.uri).cmp(&file_key(&right.uri)));
        let mut candidate = Self {
            path: self.path.clone(),
            files: next.clone(),
            warning: self.warning.clone(),
        };
        candidate.write()?;
        self.files = next;
        self.warning = candidate.warning;
        Ok(true)
    }

    /// Add `bookmarks` to the file's (by the same merge rule the playlist
    /// uses), writing the library; answering whether anything changed.
    pub fn add(
        &mut self,
        uri: &str,
        bookmarks: Vec<Bookmark>,
    ) -> Result<bool, BookmarkStoreError> {
        let has = self.bookmarks_for(uri);
        let merged = super::rules::merged(&[has, bookmarks]);
        self.set(uri, merged)
    }

    /// Rename the bookmark at `time_ms` (an empty name takes its name away),
    /// writing the library; answering whether anything changed.
    ///
    /// The bookmark is found by its time, which is its identity within the
    /// file, never by its label: two bookmarks may be called the same thing.
    pub fn rename(
        &mut self,
        uri: &str,
        time_ms: i64,
        name: Option<&str>,
    ) -> Result<bool, BookmarkStoreError> {
        let mut bookmarks = self.bookmarks_for(uri);
        let Some(bookmark) = bookmarks
            .iter_mut()
            .find(|bookmark| bookmark.time_ms == time_ms)
        else {
            return Ok(false);
        };

        let name = name.map(str::trim).filter(|name| !name.is_empty());
        if bookmark.name.as_deref() == name {
            return Ok(false);
        }

        bookmark.name = name.map(str::to_owned);
        self.set(uri, bookmarks)
    }

    /// Colour the bookmark at `time_ms`, normalizing the colour as upstream
    /// does; answering whether anything changed.
    pub fn set_color(
        &mut self,
        uri: &str,
        time_ms: i64,
        color: Option<&Value>,
    ) -> Result<bool, BookmarkStoreError> {
        let mut bookmarks = self.bookmarks_for(uri);
        let Some(bookmark) = bookmarks
            .iter_mut()
            .find(|bookmark| bookmark.time_ms == time_ms)
        else {
            return Ok(false);
        };

        let color = bookmark_color(color);
        if bookmark.color == color {
            return Ok(false);
        }

        bookmark.color = color;
        self.set(uri, bookmarks)
    }

    /// Remove the bookmark at `time_ms`; answering whether anything changed.
    pub fn remove(&mut self, uri: &str, time_ms: i64) -> Result<bool, BookmarkStoreError> {
        let mut bookmarks = self.bookmarks_for(uri);
        let before = bookmarks.len();
        bookmarks.retain(|bookmark| bookmark.time_ms != time_ms);

        if bookmarks.len() == before {
            return Ok(false);
        }

        self.set(uri, bookmarks)
    }

    /// Remove every bookmark of a file; answering whether anything changed.
    pub fn clear_file(&mut self, uri: &str) -> Result<bool, BookmarkStoreError> {
        self.set(uri, Vec::new())
    }

    /// The document this library writes.
    pub fn to_json(&self) -> Value {
        serde_json::to_value(LibraryDocument {
            version: LIBRARY_VERSION,
            files: self.files.clone(),
        })
        .unwrap_or_else(|_| serde_json::json!({"version": LIBRARY_VERSION, "files": []}))
    }

    /// The playlist entries for the files named, for a `.gpls` save that keeps
    /// what the viewer marked outside a playlist with the playlist they made.
    pub fn playlist_entries(&self, uris: &[String]) -> Vec<FileBookmarks> {
        uris.iter()
            .filter_map(|uri| {
                let bookmarks = self.bookmarks_for(uri);
                (!bookmarks.is_empty()).then(|| FileBookmarks {
                    uri: uri.clone(),
                    cell: None,
                    bookmarks,
                    extra: Default::default(),
                })
            })
            .collect()
    }

    /// Read a library document; `Err` when it is not one.
    fn parse(text: &str) -> Result<Vec<LibraryFile>, String> {
        let value: Value = serde_json::from_str(text)
            .map_err(|error| format!("{BOOKMARKS_FILE} is not JSON ({error})"))?;

        let Some(object) = value.as_object() else {
            return Err(format!("{BOOKMARKS_FILE} is not an object"));
        };

        if let Some(version) = object.get("version").and_then(Value::as_u64)
            && version > u64::from(LIBRARY_VERSION)
        {
            return Err(format!(
                "{BOOKMARKS_FILE} is version {version}, newer than this build's {LIBRARY_VERSION}"
            ));
        }

        let Some(files) = object.get("files").and_then(Value::as_array) else {
            return Err(format!("{BOOKMARKS_FILE} has no files array"));
        };

        let mut out: Vec<LibraryFile> = Vec::new();

        for file in files {
            let Some(object) = file.as_object() else {
                continue;
            };
            let Some(uri) = object.get("uri").and_then(Value::as_str) else {
                continue;
            };

            let bookmarks = object
                .get("bookmarks")
                .and_then(Value::as_array)
                .map(|items| {
                    // Broken bookmarks are dropped one by one, as upstream's
                    // `_drop_broken_bookmarks` does, never the whole file.
                    let parsed = items
                        .iter()
                        .filter_map(Bookmark::from_value)
                        .collect::<Vec<_>>();
                    normalize(parsed)
                })
                .unwrap_or_default();

            if bookmarks.is_empty() {
                continue;
            }

            let key = file_key(uri);
            match out
                .iter_mut()
                .find(|known| file_key(&known.uri) == key)
            {
                Some(known) => {
                    known.bookmarks =
                        super::rules::merged(&[known.bookmarks.clone(), bookmarks]);
                }
                None => out.push(LibraryFile {
                    uri: uri.to_owned(),
                    bookmarks,
                }),
            }
        }

        let mut store = BookmarkLibraryStore {
            path: PathBuf::new(),
            files: out,
            warning: None,
        };
        store.sort();
        Ok(store.files)
    }

    /// Sort the files by their key, so the same library writes the same bytes.
    fn sort(&mut self) {
        self.files
            .sort_by(|left, right| file_key(&left.uri).cmp(&file_key(&right.uri)));
    }

    /// Write the library atomically.
    fn write(&mut self) -> Result<(), BookmarkStoreError> {
        let text = serde_json::to_string_pretty(&self.to_json()).map_err(|error| {
            BookmarkStoreError::Write(error.to_string())
        })?;

        if let Some(directory) = self.path.parent()
            && !directory.as_os_str().is_empty()
        {
            std::fs::create_dir_all(directory)
                .map_err(|error| BookmarkStoreError::Write(error.to_string()))?;
        }

        crate::settings::store::write_text_atomically(&self.path, &format!("{text}\n"))
            .map_err(|error| BookmarkStoreError::Write(error.to_string()))?;

        // Written over: whatever a corrupt file said has been replaced by this
        // real change.
        self.warning = None;
        Ok(())
    }
}

fn backup_corrupt_bookmarks(path: &Path) -> std::io::Result<PathBuf> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let base = path.file_name().unwrap_or_default().to_string_lossy();
    let mut attempt = 0u32;
    loop {
        let name = if attempt == 0 {
            format!("{base}.corrupt-{stamp}")
        } else {
            format!("{base}.corrupt-{stamp}-{attempt}")
        };
        let target = path.with_file_name(name);
        if !target.exists() {
            std::fs::rename(path, &target)?;
            return Ok(target);
        }
        attempt += 1;
    }
}

/// One bookmark to a place, each validated, first to last.
fn normalize(bookmarks: Vec<Bookmark>) -> Vec<Bookmark> {
    in_order(
        bookmarks
            .into_iter()
            .filter(|bookmark| bookmark.time_ms >= 0)
            .map(|mut bookmark| {
                bookmark.color = match bookmark.color.as_deref() {
                    Some(color) => bookmark_color(Some(&Value::String(color.to_owned()))),
                    None => None,
                };
                bookmark.name = bookmark
                    .name
                    .map(|name| name.trim().to_owned())
                    .filter(|name| !name.is_empty());
                bookmark
            }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bookmarks::types::{bookmark, named_bookmark};

    #[test]
    fn the_library_round_trips_a_file_and_is_sorted() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let mut store = BookmarkLibraryStore::open(dir.path());

        store.add("/m/b.mkv", vec![bookmark(10_000)]).expect("write");
        store
            .add("/m/a.mkv", vec![named_bookmark(20_000, "Goal")])
            .expect("write");

        let reopened = BookmarkLibraryStore::open(dir.path());
        assert_eq!(reopened.files().len(), 2);
        assert_eq!(reopened.files()[0].uri, "/m/a.mkv", "sorted by key");
        assert_eq!(reopened.bookmarks_for("/m/a.mkv")[0].name.as_deref(), Some("Goal"));
    }

    #[test]
    fn a_corrupt_file_is_a_warning_and_is_not_destroyed_by_reading() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = dir.path().join(BOOKMARKS_FILE);
        std::fs::write(&path, "{ not json").expect("write a corrupt file");

        let store = BookmarkLibraryStore::open(dir.path());
        assert!(store.warning().is_some());
        assert!(store.files().is_empty());
        let backups: Vec<_> = std::fs::read_dir(dir.path())
            .expect("read dir")
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(&format!("{BOOKMARKS_FILE}.corrupt-")))
            })
            .collect();
        assert_eq!(backups.len(), 1, "corrupt file should be backed up once");
        assert_eq!(
            std::fs::read_to_string(&backups[0]).expect("backup readable"),
            "{ not json"
        );
    }

    #[test]
    fn a_real_change_replaces_a_corrupt_file() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = dir.path().join(BOOKMARKS_FILE);
        std::fs::write(&path, "{ not json").expect("write a corrupt file");

        let mut store = BookmarkLibraryStore::open(dir.path());
        store.add("/m/a.mkv", vec![bookmark(10_000)]).expect("write");

        assert!(store.warning().is_none());
        let reopened = BookmarkLibraryStore::open(dir.path());
        assert_eq!(reopened.bookmarks_for("/m/a.mkv").len(), 1);
    }

    #[test]
    fn a_name_of_spaces_takes_the_name_away_and_a_colour_is_normalized() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let mut store = BookmarkLibraryStore::open(dir.path());
        store
            .add("/m/a.mkv", vec![named_bookmark(10_000, "Goal")])
            .expect("write");

        assert!(store.rename("/m/a.mkv", 10_000, None).expect("rename"));
        assert_eq!(store.bookmarks_for("/m/a.mkv")[0].name, None);

        assert!(
            store
                .set_color(
                    "/m/a.mkv",
                    10_000,
                    Some(&Value::String("  #AABBCC ".to_owned()))
                )
                .expect("colour")
        );
        assert_eq!(
            store.bookmarks_for("/m/a.mkv")[0].color.as_deref(),
            Some("#aabbcc")
        );
    }
}
