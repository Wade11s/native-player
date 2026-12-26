//! The playlist's bookmarks, kept by the file they are in (P2.5, issue #20).
//!
//! A port of `BookmarksRegistry` and the confirmation rules around it from
//! `gridplayer/player/managers/bookmarks.py` at upstream commit
//! `0d395209d6a59a98c64019ab0fbe92d147602f83` (GPL-3.0-or-later,
//! vzhd1701/gridplayer), with the Qt signals replaced by `bool` answers: a
//! `true` is "the entry changed" (`changed`) and [`RegistryEffect`] carries the
//! one call that emits both `replaced` and `changed` (`load`, `clear`).
//!
//! The model, in upstream's own words:
//!
//! - **A file's entry without a cell is the one its cells share.** Kept by
//!   cell, an entry without a cell is one left from when they were shared, for
//!   the first cell to open its file to take as its own ([`claim`]).
//! - **Sharing merges in grid order** ([`set_shared`]): the cells' lists first
//!   to last, then the rest as they came, so the name kept at a shared place is
//!   the first cell's.
//! - **Unsharing copies the shared list to every open cell playing the file**,
//!   and leaves a file no cell plays for the first to open it.
//! - **A closed cell's own bookmarks are dropped when the playlist is saved**
//!   ([`kept_entries`]), which is why unsharing says so before it happens.
//!
//! The cell ids are this app's own strings, not upstream's block UUIDs; see
//! [`FileBookmarkEntry`](super::types::FileBookmarkEntry) and
//! [`playlist_entries`] for how a non-UUID id is written into a `.gpls` without
//! making an entry upstream would drop.

use crate::playlist::{Bookmark, FileBookmarks};

use super::rules::{file_key, merged};
use super::types::{file_name, FileBookmarkEntry};

/// How many of the files whose cells disagree a question names before it says
/// how many more there are (`MERGE_FILES_LISTED`).
pub const MERGE_FILES_LISTED: usize = 8;

/// One open cell, as the registry keys it: the file it plays and its id, first
/// to last in the grid (`BookmarksManager._cells`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellFile {
    /// The file the cell plays.
    pub uri: String,
    /// The cell's id.
    pub cell: String,
}

/// The key an entry is kept by: the file's [`file_key`] and, where each cell
/// keeps its own, the cell's id.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RegistryKey {
    file_key: String,
    cell: Option<String>,
}

impl RegistryKey {
    fn of(uri: &str, cell: Option<&str>, is_shared: bool) -> Self {
        Self {
            file_key: file_key(uri),
            cell: if is_shared { None } else { cell.map(str::to_owned) },
        }
    }

    fn of_entry(entry: &FileBookmarkEntry) -> Self {
        Self {
            file_key: file_key(&entry.uri),
            cell: entry.cell.clone(),
        }
    }
}

/// What one call did: `load` and `clear` replace everything and announce it,
/// the rest change an entry or nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegistryEffect {
    /// The entries were replaced wholesale (`replaced`), then `changed`.
    pub replaced: bool,
    /// An entry changed (`changed`).
    pub changed: bool,
}

impl RegistryEffect {
    /// Nothing happened.
    pub const NONE: Self = Self {
        replaced: false,
        changed: false,
    };

    /// One entry changed.
    pub const CHANGED: Self = Self {
        replaced: false,
        changed: true,
    };

    /// Everything was replaced.
    pub const REPLACED: Self = Self {
        replaced: true,
        changed: true,
    };
}

/// One row of the merge question: a file whose cells disagree, and how many
/// cells have a list of their own for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeFileRow {
    /// The file's name, as it is listed (`movie.mkv`).
    pub name: String,
    /// How many cells have a list of their own, as it is said (`2 cells`).
    pub cells: String,
}

/// Which way the viewer is about to change how bookmarks are kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareKind {
    /// Stop sharing: every cell gets its own copy, and a closed cell's go with
    /// it on save.
    StopSharing,
    /// Start sharing: the cells' differing lists for a file are merged.
    Merge,
}

/// The question to ask before changing how bookmarks are kept
/// (`_confirm_split`, `_confirm_merge`).
///
/// The texts are upstream's own (`Dialog - Bookmarks sharing`), so the UI can
/// put them in a dialog and a test can assert them; `files` carries the merge
/// question's rows, first [`MERGE_FILES_LISTED`] and the count of the rest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharePrompt {
    /// Which change this is about.
    pub kind: ShareKind,
    /// The dialog's title: `Bookmarks`.
    pub title: String,
    /// The question.
    pub text: String,
    /// What comes of answering yes.
    pub info: String,
    /// The files whose cells disagree, for the merge question.
    pub files: Vec<MergeFileRow>,
    /// How many more files there are past the ones listed.
    pub more: Option<usize>,
    /// The button that goes on with it.
    pub confirm: String,
    /// The button that keeps things as they are.
    pub cancel: String,
}

/// Every bookmark of the playlist, by file, and by cell where each cell keeps
/// its own (`BookmarksRegistry`).
#[derive(Debug, Clone, Default)]
pub struct BookmarksRegistry {
    /// The entries in the order they were first kept, like upstream's `dict`.
    entries: Vec<(RegistryKey, FileBookmarkEntry)>,
    is_shared: bool,
    /// What cells closed meanwhile were called and coloured (`_cell_looks`).
    cell_looks: Vec<(String, (String, String))>,
}

impl BookmarksRegistry {
    /// A registry that shares bookmarks between cells, as `playlist/
    /// bookmarks_shared` defaults to `true` (upstream's `__init__`).
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            is_shared: true,
            cell_looks: Vec::new(),
        }
    }

    /// A registry set the way the playlist says (`BookmarksManager.__init__`
    /// calls `set_shared` with the setting and no cells).
    pub fn with_shared(is_shared: bool) -> Self {
        let mut registry = Self::new();
        registry.set_shared(is_shared, &[]);
        registry
    }

    /// Whether every cell playing a file shares its bookmarks.
    pub fn is_shared(&self) -> bool {
        self.is_shared
    }

    /// Every entry, in the order it was first kept (`entries()`).
    pub fn entries(&self) -> Vec<&FileBookmarkEntry> {
        self.entries.iter().map(|(_, entry)| entry).collect()
    }

    /// One file's and cell's bookmarks, first to last (`get`).
    pub fn get(&self, uri: &str, cell: Option<&str>) -> Vec<Bookmark> {
        let key = RegistryKey::of(uri, cell, self.is_shared);

        self.entries
            .iter()
            .find(|(kept, _)| *kept == key)
            .map(|(_, entry)| entry.bookmarks.clone())
            .unwrap_or_default()
    }

    /// Put `bookmarks` in place of the file's and cell's (`set`), answering
    /// whether an entry changed.
    pub fn set(&mut self, uri: &str, cell: Option<&str>, bookmarks: Vec<Bookmark>) -> bool {
        let key = RegistryKey::of(uri, cell, self.is_shared);
        let is_shared = self.is_shared;
        let _ = is_shared;
        self.put(key, uri, bookmarks)
    }

    /// Bookmarks from elsewhere, added to those the file has here (`add`).
    pub fn add(&mut self, uri: &str, cell: Option<&str>, bookmarks: Vec<Bookmark>) -> bool {
        let has = self.get(uri, cell);
        self.set(uri, cell, merged(&[has, bookmarks]))
    }

    /// A file's bookmarks left from when they were shared, for the cell that
    /// opens it, where each cell keeps its own (`claim`).
    ///
    /// Nothing happens when they are shared, when the cell has bookmarks of its
    /// own already, or when no shared entry is left.
    pub fn claim(&mut self, uri: &str, cell: &str) -> bool {
        if self.is_shared {
            return false;
        }

        let own = RegistryKey::of(uri, Some(cell), false);
        let left = RegistryKey::of(uri, None, false);

        if self.index_of(&own).is_some() {
            return false;
        }

        let Some(index) = self.index_of(&left) else {
            return false;
        };

        let (_, mut entry) = self.entries.remove(index);
        entry.cell = Some(cell.to_owned());
        self.entries.push((own, entry));

        true
    }

    /// Take the playlist's, in place of any there were (`load`).
    ///
    /// `open_cell_ids` are the ids of the cells the playlist opens. The own of a
    /// cell not among them — its video left out when the playlist was read, its
    /// file not found — are left for the first cell to open the file, as those
    /// left from sharing are, rather than lost the next time the playlist is
    /// saved.
    pub fn load(
        &mut self,
        entries: Vec<FileBookmarkEntry>,
        open_cell_ids: &[String],
    ) -> RegistryEffect {
        self.entries.clear();

        for mut entry in entries {
            if entry.bookmarks.is_empty() {
                continue;
            }

            if entry
                .cell
                .as_deref()
                .is_some_and(|cell| !open_cell_ids.iter().any(|open| open == cell))
            {
                entry.cell = None;
            }

            entry.bookmarks = FileBookmarks::normalize_bookmarks(entry.bookmarks);

            let key = RegistryKey::of_entry(&entry);

            match self.index_of(&key) {
                Some(index) => {
                    let known = self.entries[index].1.bookmarks.clone();
                    self.entries[index].1.bookmarks =
                        merged(&[known, entry.bookmarks.clone()]);
                }
                None => self.entries.push((key, entry)),
            }
        }

        // A playlist with each cell's own read where they are shared, or one
        // edited by hand: a cell's own are found nowhere then.
        if self.is_shared {
            self.share(&[]);
        }

        RegistryEffect::REPLACED
    }

    /// Forget everything (`clear`).
    pub fn clear(&mut self) -> RegistryEffect {
        self.entries.clear();
        self.cell_looks.clear();
        RegistryEffect::REPLACED
    }

    /// Drop the entries named, by file and cell (`remove_entries`).
    pub fn remove_entries(&mut self, entries: &[FileBookmarkEntry]) -> RegistryEffect {
        for entry in entries {
            let key = RegistryKey::of_entry(entry);
            if let Some(index) = self.index_of(&key) {
                self.entries.remove(index);
            }
        }

        RegistryEffect::CHANGED
    }

    /// Entries as they are, in place of those of their file and cell
    /// (`put_entries`).
    pub fn put_entries(&mut self, entries: Vec<FileBookmarkEntry>) -> RegistryEffect {
        for entry in entries {
            let key = RegistryKey::of_entry(&entry);

            if entry.bookmarks.is_empty() {
                if let Some(index) = self.index_of(&key) {
                    self.entries.remove(index);
                }
                continue;
            }

            match self.index_of(&key) {
                Some(index) => self.entries[index].1 = entry,
                None => self.entries.push((key, entry)),
            }
        }

        RegistryEffect::CHANGED
    }

    /// Share the bookmarks between the cells, or give each its own
    /// (`set_shared`).
    ///
    /// `cells` are the open cells' files and ids, first to last in the grid.
    pub fn set_shared(&mut self, is_shared: bool, cells: &[CellFile]) -> bool {
        if is_shared == self.is_shared {
            return false;
        }

        self.is_shared = is_shared;

        if is_shared {
            let open: Vec<String> = cells.iter().map(|cell| cell.cell.clone()).collect();
            self.entries = self
                .kept_entries(&open)
                .into_iter()
                .map(|entry| (RegistryKey::of_entry(&entry), entry))
                .collect();
            self.share(cells);
        } else {
            self.split(cells);
        }

        true
    }

    /// The files whose cells have lists of their own that differ, each with how
    /// many there are (`disagreeing`).
    ///
    /// The cells are those open, as [`set_shared`](Self::set_shared) takes
    /// them; the lists of those closed since are not counted, being dropped.
    pub fn disagreeing(&self, cells: &[CellFile]) -> Vec<(String, usize)> {
        let open: Vec<String> = cells.iter().map(|cell| cell.cell.clone()).collect();

        let mut lists: Vec<(String, String, Vec<Vec<Bookmark>>)> = Vec::new();

        for entry in self.kept_entries(&open) {
            let key = file_key(&entry.uri);

            match lists.iter_mut().find(|(known, _, _)| *known == key) {
                Some((_, _, file_lists)) => file_lists.push(entry.bookmarks.clone()),
                None => lists.push((key, entry.uri.clone(), vec![entry.bookmarks.clone()])),
            }
        }

        lists
            .into_iter()
            .filter(|(_, _, file_lists)| {
                // `len(set(file_lists)) > 1`: at least two lists that differ.
                file_lists.len() > 1
                    && file_lists.iter().any(|list| *list != file_lists[0])
            })
            .map(|(_, uri, file_lists)| (uri, file_lists.len()))
            .collect()
    }

    /// The entries but those of cells no longer open: what a playlist saved now
    /// keeps (`kept_entries`).
    pub fn kept_entries(&self, cells_open: &[String]) -> Vec<FileBookmarkEntry> {
        self.entries
            .iter()
            .map(|(_, entry)| entry)
            .filter(|entry| {
                entry.cell.as_ref().is_none_or(|cell| {
                    cells_open.iter().any(|open| open == cell)
                })
            })
            .cloned()
            .collect()
    }

    /// Forget the entries of cells gone, answering whether any were
    /// (`forget_cells_gone`).
    pub fn forget_cells_gone(&mut self, cells_open: &[String]) -> bool {
        let kept = self.kept_entries(cells_open);

        if kept.len() == self.entries.len() {
            return false;
        }

        self.entries = kept
            .into_iter()
            .map(|entry| (RegistryKey::of_entry(&entry), entry))
            .collect();

        true
    }

    /// Remember what a cell was called and coloured, to tell the bookmarks it
    /// left one from another (`remember_cell`).
    pub fn remember_cell(&mut self, cell: &str, title: impl Into<String>, color: impl Into<String>) {
        let look = (title.into(), color.into());

        match self
            .cell_looks
            .iter_mut()
            .find(|(known, _)| known == cell)
        {
            Some((_, kept)) => *kept = look,
            None => self.cell_looks.push((cell.to_owned(), look)),
        }
    }

    /// What a closed cell was called and coloured (`cell_look`).
    pub fn cell_look(&self, cell: &str) -> Option<(String, String)> {
        self.cell_looks
            .iter()
            .find(|(known, _)| known == cell)
            .map(|(_, look)| look.clone())
    }

    /// The question to ask before changing how bookmarks are kept, or `None`
    /// where there is nothing to ask (`confirm_bookmarks_shared`).
    ///
    /// Nothing is asked when nothing changes, when there are no bookmarks at
    /// all, and when starting to share where no file's lists disagree — the
    /// first two answers are upstream's immediate `True`, the third its
    /// `_confirm_merge` with no rows.
    pub fn share_prompt(&self, is_shared: bool, cells: &[CellFile]) -> Option<SharePrompt> {
        if is_shared == self.is_shared || self.entries.is_empty() {
            return None;
        }

        if !is_shared {
            return Some(SharePrompt {
                kind: ShareKind::StopSharing,
                title: "Bookmarks".to_owned(),
                text: "Stop sharing bookmarks between cells?".to_owned(),
                info: "Each cell gets its own copy of its file's bookmarks. From then on, a \
                       cell's bookmarks are removed with it when it is closed and the playlist \
                       is saved."
                    .to_owned(),
                files: Vec::new(),
                more: None,
                confirm: "Stop Sharing".to_owned(),
                cancel: "Cancel".to_owned(),
            });
        }

        let disagreeing = self.disagreeing(cells);
        if disagreeing.is_empty() {
            return None;
        }

        let files: Vec<MergeFileRow> = disagreeing
            .iter()
            .take(MERGE_FILES_LISTED)
            .map(|(uri, count)| MergeFileRow {
                name: file_name(uri),
                cells: format!("{count} cells"),
            })
            .collect();

        let more = (disagreeing.len() > MERGE_FILES_LISTED)
            .then(|| disagreeing.len() - MERGE_FILES_LISTED);

        Some(SharePrompt {
            kind: ShareKind::Merge,
            title: "Bookmarks".to_owned(),
            text: "Merge the bookmarks of each file?".to_owned(),
            info: "These files have different bookmarks in different cells. Where two are at \
                   the same place, the name from the first cell is kept."
                .to_owned(),
            files,
            more,
            confirm: "Merge".to_owned(),
            cancel: "Keep Separate".to_owned(),
        })
    }

    /// The playlist entries to save, as `FileBookmarks` (`bookmarks_to_save`):
    /// the kept entries with a cell only where the app's cell id is a UUID
    /// upstream would read back.
    ///
    /// Upstream validates `cell` as a UUID and **drops the whole entry** when it
    /// is not one (`_parse_json_bookmarks`), so writing `cell-a` there would
    /// lose the bookmarks. A non-UUID cell's list is folded into its file's
    /// shared entry instead (`merged`), which keeps every bookmark and leaves a
    /// `.gpls` upstream can open.
    pub fn playlist_entries(&self, cells_open: &[String]) -> Vec<FileBookmarks> {
        let mut out: Vec<FileBookmarks> = Vec::new();

        for entry in self.kept_entries(cells_open) {
            let cell = entry
                .cell
                .as_deref()
                .filter(|cell| uuid::Uuid::parse_str(cell).is_ok())
                .map(|cell| uuid::Uuid::parse_str(cell).expect("checked just above"));

            if cell.is_none() && entry.cell.is_some() {
                // A per-cell list whose id is not a UUID: merged into the
                // file's shared entry, keeping the file's first-seen spelling.
                match out.iter_mut().find(|known| {
                    known.cell.is_none() && file_key(&known.uri) == file_key(&entry.uri)
                }) {
                    Some(known) => known.bookmarks = merged(&[known.bookmarks.clone(), entry.bookmarks.clone()]),
                    None => out.push(FileBookmarks {
                        uri: entry.uri.clone(),
                        cell: None,
                        bookmarks: FileBookmarks::normalize_bookmarks(entry.bookmarks.clone()),
                        extra: Default::default(),
                    }),
                }
                continue;
            }

            match out
                .iter_mut()
                .find(|known| known.cell == cell && file_key(&known.uri) == file_key(&entry.uri))
            {
                Some(known) => {
                    known.bookmarks = merged(&[known.bookmarks.clone(), entry.bookmarks.clone()])
                }
                None => out.push(FileBookmarks {
                    uri: entry.uri.clone(),
                    cell,
                    bookmarks: FileBookmarks::normalize_bookmarks(entry.bookmarks.clone()),
                    extra: Default::default(),
                }),
            }
        }

        out
    }

    /// Parse a `.gpls` document's `bookmarks` array into registry entries (what
    /// the playlist session hands `load`).
    pub fn entries_from_playlist(entries: &[FileBookmarks]) -> Vec<FileBookmarkEntry> {
        entries
            .iter()
            .map(|entry| FileBookmarkEntry {
                uri: entry.uri.clone(),
                cell: entry.cell.map(|cell| cell.to_string()),
                bookmarks: entry.bookmarks.clone(),
            })
            .collect()
    }

    /// The index of a key, if it is kept.
    fn index_of(&self, key: &RegistryKey) -> Option<usize> {
        self.entries.iter().position(|(kept, _)| kept == key)
    }

    /// `_put`: whether the entry changed; one with none left goes.
    fn put(&mut self, key: RegistryKey, uri: &str, bookmarks: Vec<Bookmark>) -> bool {
        let bookmarks = super::rules::in_order(bookmarks);

        match self.index_of(&key) {
            Some(index) => {
                if self.entries[index].1.bookmarks == bookmarks {
                    return false;
                }

                if bookmarks.is_empty() {
                    self.entries.remove(index);
                    return true;
                }

                // The file as it was first seen, of the ways to write it.
                let kept_uri = self.entries[index].1.uri.clone();
                self.entries[index].1 = FileBookmarkEntry {
                    uri: kept_uri,
                    cell: key.cell,
                    bookmarks,
                };
            }
            None => {
                if bookmarks.is_empty() {
                    return false;
                }

                self.entries.push((
                    key.clone(),
                    FileBookmarkEntry {
                        uri: uri.to_owned(),
                        cell: key.cell,
                        bookmarks,
                    },
                ));
            }
        }

        true
    }

    /// `_share`: each file's lists made one, the cells' first to last in the
    /// grid and then the rest as they came.
    fn share(&mut self, cells: &[CellFile]) {
        let order: Vec<String> = cells.iter().map(|cell| cell.cell.clone()).collect();

        // by file key, in the order the entries were first kept
        let mut by_file: Vec<(String, Vec<FileBookmarkEntry>)> = Vec::new();

        for (key, entry) in std::mem::take(&mut self.entries) {
            match by_file.iter_mut().find(|(known, _)| *known == key.file_key) {
                Some((_, entries)) => entries.push(entry),
                None => by_file.push((key.file_key, vec![entry])),
            }
        }

        self.entries = by_file
            .into_iter()
            .map(|(file_key, mut entries)| {
                // A stable sort by grid position: unlisted cells keep the order
                // they came in, after the listed ones.
                entries.sort_by_key(|entry| {
                    entry
                        .cell
                        .as_deref()
                        .and_then(|cell| order.iter().position(|known| known == cell))
                        .unwrap_or(order.len())
                });

                let uri = entries[0].uri.clone();
                let lists: Vec<Vec<Bookmark>> = entries
                    .into_iter()
                    .map(|entry| entry.bookmarks)
                    .collect();

                (
                    RegistryKey {
                        file_key,
                        cell: None,
                    },
                    FileBookmarkEntry {
                        uri,
                        cell: None,
                        bookmarks: merged(&lists),
                    },
                )
            })
            .collect();
    }

    /// `_split`: a copy of each file's shared list for every cell playing it;
    /// those of files no cell plays are left for the first to open them.
    fn split(&mut self, cells: &[CellFile]) {
        let shared: Vec<(RegistryKey, FileBookmarkEntry)> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.cell.is_none())
            .map(|(key, entry)| (key.clone(), entry.clone()))
            .collect();

        for (key, entry) in shared {
            let playing: Vec<String> = cells
                .iter()
                .filter(|cell| file_key(&cell.uri) == key.file_key)
                .map(|cell| cell.cell.clone())
                .collect();

            if playing.is_empty() {
                continue;
            }

            if let Some(index) = self.index_of(&key) {
                self.entries.remove(index);
            }

            for cell in playing {
                let mut copy = entry.clone();
                copy.cell = Some(cell.clone());
                self.entries.push((
                    RegistryKey {
                        file_key: key.file_key.clone(),
                        cell: Some(cell),
                    },
                    copy,
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bookmarks::types::{bookmark, named_bookmark};

    fn cell(uri: &str, cell: &str) -> CellFile {
        CellFile {
            uri: uri.to_owned(),
            cell: cell.to_owned(),
        }
    }

    fn list(times: &[i64]) -> Vec<Bookmark> {
        times.iter().copied().map(bookmark).collect()
    }

    #[test]
    fn a_shared_entry_is_taken_by_the_first_cell_to_open_the_file() {
        let mut registry = BookmarksRegistry::with_shared(false);
        registry.set("/m/a.mkv", None, list(&[10_000]));

        assert!(registry.claim("/m/a.mkv", "cell-1"));
        assert_eq!(registry.get("/m/a.mkv", Some("cell-1")), list(&[10_000]));
        // Already taken, and a second claim changes nothing.
        assert!(!registry.claim("/m/a.mkv", "cell-2"));
    }

    #[test]
    fn unsharing_copies_the_list_to_every_cell_playing_the_file() {
        let mut registry = BookmarksRegistry::new();
        registry.set("/m/a.mkv", None, list(&[10_000]));

        assert!(registry.set_shared(false, &[cell("/m/a.mkv", "cell-1"), cell("/m/a.mkv", "cell-2")]));

        assert_eq!(registry.get("/m/a.mkv", Some("cell-1")), list(&[10_000]));
        assert_eq!(registry.get("/m/a.mkv", Some("cell-2")), list(&[10_000]));
        assert!(registry.get("/m/a.mkv", None).is_empty());
    }

    #[test]
    fn unsharing_leaves_a_file_no_cell_plays_shared() {
        let mut registry = BookmarksRegistry::new();
        registry.set("/m/gone.mkv", None, list(&[10_000]));

        registry.set_shared(false, &[cell("/m/a.mkv", "cell-1")]);

        assert_eq!(registry.get("/m/gone.mkv", None), list(&[10_000]));
    }

    #[test]
    fn sharing_merges_in_grid_order_keeping_the_first_name() {
        let mut registry = BookmarksRegistry::with_shared(false);
        let mut second = named_bookmark(10_000, "Second");
        second.color = Some("#00ff00".to_owned());
        registry.set("/m/a.mkv", Some("cell-1"), vec![bookmark(10_000)]);
        registry.set("/m/a.mkv", Some("cell-2"), vec![second]);

        let cells = [cell("/m/a.mkv", "cell-2"), cell("/m/a.mkv", "cell-1")];
        assert!(registry.set_shared(true, &cells));

        let shared = registry.get("/m/a.mkv", None);
        assert_eq!(shared.len(), 1);
        // cell-2 is first in the grid, so its name is the one kept.
        assert_eq!(shared[0].name.as_deref(), Some("Second"));
    }

    #[test]
    fn only_files_whose_cells_disagree_are_named() {
        let mut registry = BookmarksRegistry::with_shared(false);
        registry.set("/m/a.mkv", Some("cell-1"), list(&[10_000]));
        registry.set("/m/a.mkv", Some("cell-2"), list(&[20_000]));
        registry.set("/m/b.mkv", Some("cell-1"), list(&[10_000]));
        registry.set("/m/b.mkv", Some("cell-2"), list(&[10_000]));

        let cells = [
            cell("/m/a.mkv", "cell-1"),
            cell("/m/a.mkv", "cell-2"),
            cell("/m/b.mkv", "cell-1"),
            cell("/m/b.mkv", "cell-2"),
        ];
        assert_eq!(registry.disagreeing(&cells), vec![("/m/a.mkv".to_owned(), 2)]);
    }

    #[test]
    fn a_closed_cells_bookmarks_are_not_saved() {
        let mut registry = BookmarksRegistry::with_shared(false);
        registry.set("/m/a.mkv", Some("cell-1"), list(&[10_000]));
        registry.set("/m/a.mkv", Some("cell-2"), list(&[20_000]));

        let kept = registry.kept_entries(&["cell-1".to_owned()]);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].cell.as_deref(), Some("cell-1"));
        assert!(registry.forget_cells_gone(&["cell-1".to_owned()]));
        assert_eq!(registry.entries().len(), 1);
    }

    #[test]
    fn a_cell_the_playlist_does_not_open_keeps_its_bookmarks_for_the_first_to_claim() {
        let mut registry = BookmarksRegistry::with_shared(false);
        registry.load(
            vec![FileBookmarkEntry::new("/m/a.mkv", Some("cell-gone".to_owned()), list(&[10_000]))],
            &[],
        );

        assert_eq!(registry.get("/m/a.mkv", None), list(&[10_000]));
        assert!(registry.claim("/m/a.mkv", "cell-new"));
    }

    #[test]
    fn net_of_the_questions_asked_before_changing_how_they_are_kept() {
        let mut registry = BookmarksRegistry::new();
        let cells = [cell("/m/a.mkv", "cell-1"), cell("/m/a.mkv", "cell-2")];

        // Nothing to ask with no bookmarks at all.
        assert!(registry.share_prompt(false, &cells).is_none());

        registry.set("/m/a.mkv", None, list(&[10_000]));
        let prompt = registry.share_prompt(false, &cells).expect("stopping asks");
        assert_eq!(prompt.kind, ShareKind::StopSharing);
        assert_eq!(prompt.confirm, "Stop Sharing");

        // Sharing with nothing disagreeing is not worth asking either.
        assert!(registry.share_prompt(true, &cells).is_none());
        // And asking for what is already so changes nothing.
        assert!(registry.share_prompt(true, &cells).is_none());
    }

    #[test]
    fn a_merge_question_names_the_files_and_how_many_cells_differ() {
        let mut registry = BookmarksRegistry::with_shared(false);
        registry.set("/m/movie.mkv", Some("cell-1"), list(&[10_000]));
        registry.set("/m/movie.mkv", Some("cell-2"), list(&[20_000]));

        let prompt = registry
            .share_prompt(true, &[cell("/m/movie.mkv", "cell-1"), cell("/m/movie.mkv", "cell-2")])
            .expect("a merge question");

        assert_eq!(prompt.kind, ShareKind::Merge);
        assert_eq!(prompt.files.len(), 1);
        assert_eq!(prompt.files[0].name, "movie.mkv");
        assert_eq!(prompt.files[0].cells, "2 cells");
        assert_eq!(prompt.more, None);
    }

    #[test]
    fn a_saved_playlist_keeps_a_non_uuid_cells_bookmarks_shared() {
        let mut registry = BookmarksRegistry::with_shared(false);
        registry.set("/m/a.mkv", Some("cell-a"), list(&[10_000, 20_000]));

        let saved = registry.playlist_entries(&["cell-a".to_owned()]);
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].cell, None, "a non-UUID cell is written as shared");
        assert_eq!(saved[0].bookmarks.len(), 2);
    }
}
