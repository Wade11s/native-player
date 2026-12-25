//! Recent videos and recent playlists (upstream `models/recent_list.py`).
//!
//! One list type for both: an entry is a canonical local path and when it was
//! opened, newest first, deduplicated by path, capped at [`RECENT_LIMIT`]
//! (issue #15: 20). `add` keeps upstream's **batch order** — `add([a, b])`
//! leaves `a` in front of `b`, and each item moves to the front once — which is
//! what a multi-file open needs; a single open is `add([path])`.
//!
//! Missing files are **not** pruned here: the entry stays in the file and the
//! UI dims it. `src/features/settings/recentLists.ts` checks existence with an
//! injected `fileExists` (tests never touch the real filesystem) and offers
//! `pruneMissing()`; Rust only owns the ordering and the persistence shape.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::schema::RECENT_LIMIT;

/// Which list an entry belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecentKind {
    /// Recently opened media files (`recent_list_videos`).
    Videos,
    /// Recently opened `.gpls` files (`recent_list_playlists`).
    Playlists,
}

impl RecentKind {
    /// The settings key the list is stored under (upstream's own name).
    pub fn setting_key(self) -> &'static str {
        match self {
            Self::Videos => "recent_list_videos",
            Self::Playlists => "recent_list_playlists",
        }
    }
}

/// One recent entry, as `settings.json` stores it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecentEntry {
    /// The canonical absolute local path.
    pub path: String,
    /// When it was last opened, in epoch milliseconds.
    #[serde(default)]
    pub opened_at: i64,
}

impl RecentEntry {
    /// An entry opened now.
    pub fn new(path: impl Into<String>, opened_at: i64) -> Self {
        Self {
            path: path.into(),
            opened_at,
        }
    }
}

/// A recent list: newest first, at most `limit` entries.
#[derive(Debug, Clone, PartialEq)]
pub struct RecentList {
    entries: Vec<RecentEntry>,
    limit: usize,
}

impl Default for RecentList {
    fn default() -> Self {
        Self::new(RECENT_LIMIT)
    }
}

impl RecentList {
    /// An empty list capped at `limit`.
    pub fn new(limit: usize) -> Self {
        Self {
            entries: Vec::new(),
            limit,
        }
    }

    /// Read a stored array. `Err` for a shape [`super::schema::validate`]
    /// refuses; the caller warns and starts empty rather than losing the app.
    pub fn from_value(value: &Value) -> Result<Self, String> {
        super::schema::validate_recent_list(value)?;

        let entries: Vec<RecentEntry> = serde_json::from_value(value.clone())
            .map_err(|error| format!("recent list: {error}"))?;

        Ok(Self {
            entries,
            limit: RECENT_LIMIT,
        })
    }

    /// The stored shape: `[{ "path": "…", "opened_at": 123 }]`.
    pub fn to_value(&self) -> Value {
        serde_json::to_value(&self.entries).unwrap_or_else(|_| json!([]))
    }

    /// The entries, newest first.
    pub fn entries(&self) -> &[RecentEntry] {
        &self.entries
    }

    /// The paths, newest first (what the submenus and the oracle compare).
    pub fn paths(&self) -> Vec<String> {
        self.entries.iter().map(|entry| entry.path.clone()).collect()
    }

    /// How many entries the list holds.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the list is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The cap this list enforces.
    pub fn limit(&self) -> usize {
        self.limit
    }

    /// Upstream `RecentList.add`: each item, taken in reverse, loses an earlier
    /// occurrence and goes to the front — so a batch keeps its own order at the
    /// front, and one item is simply newest.
    pub fn add(&mut self, items: Vec<RecentEntry>) {
        for item in items.into_iter().rev() {
            if let Some(index) = self.entries.iter().position(|entry| entry.path == item.path) {
                self.entries.remove(index);
            }
            self.entries.insert(0, item);
        }

        self.truncate(self.limit);
    }

    /// Upstream `RecentList.truncate`: keep the first `limit` entries.
    pub fn truncate(&mut self, limit: usize) {
        self.entries.truncate(limit);
    }

    /// Drop one path, answering whether it was there.
    pub fn remove(&mut self, path: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.path != path);
        before != self.entries.len()
    }

    /// Drop every entry whose path is not in `existing`, answering how many went.
    ///
    /// The caller supplies the answer — the store never stats the filesystem on
    /// its own, so a test's injected `fileExists` is the only oracle and a
    /// transient unmount (an ejected drive) never silently forgets a path until
    /// the user asks.
    pub fn prune_missing(&mut self, is_existing: impl Fn(&str) -> bool) -> usize {
        let before = self.entries.len();
        self.entries.retain(|entry| is_existing(&entry.path));
        before - self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(paths: &[&str]) -> Vec<RecentEntry> {
        paths
            .iter()
            .enumerate()
            .map(|(index, path)| RecentEntry::new(*path, index as i64))
            .collect()
    }

    #[test]
    fn a_batch_keeps_its_order_at_the_front_and_deduplicates() {
        let mut list = RecentList::default();
        list.add(entries(&["a", "b", "c"]));
        assert_eq!(list.paths(), ["a", "b", "c"]);

        list.add(entries(&["c", "d"]));
        assert_eq!(list.paths(), ["c", "d", "a", "b"]);
    }

    #[test]
    fn the_list_is_capped_and_keeps_newest_first() {
        let mut list = RecentList::default();
        let many: Vec<String> = (0..25).map(|index| format!("f{index}")).collect();
        let items: Vec<RecentEntry> = many
            .iter()
            .map(|path| RecentEntry::new(path.clone(), 0))
            .collect();

        list.add(items);
        list.truncate(RECENT_LIMIT);

        assert_eq!(list.len(), RECENT_LIMIT);
        assert_eq!(list.paths()[0], "f0");
        assert_eq!(list.paths()[19], "f19");
        assert!(!list.paths().contains(&"f20".to_owned()));
    }

    #[test]
    fn adding_one_item_is_newest_first() {
        let mut list = RecentList::default();
        list.add(entries(&["a"]));
        list.add(entries(&["b"]));
        assert_eq!(list.paths(), ["b", "a"]);
    }

    #[test]
    fn the_stored_shape_round_trips() {
        let mut list = RecentList::default();
        list.add(entries(&["/media/a.mp4", "/media/b.mkv"]));

        let value = list.to_value();
        assert_eq!(value[0]["path"], "/media/a.mp4");
        assert_eq!(value[0]["opened_at"], 0);
        assert_eq!(value[1]["path"], "/media/b.mkv");

        let read = RecentList::from_value(&value).expect("the stored shape");
        assert_eq!(read.paths(), list.paths());
    }

    #[test]
    fn prune_and_remove_drop_only_what_they_name() {
        let mut list = RecentList::default();
        list.add(entries(&["a", "b", "c"]));

        assert_eq!(list.prune_missing(|path| path != "b"), 1);
        assert_eq!(list.paths(), ["a", "c"]);
        assert!(list.remove("a"));
        assert!(!list.remove("a"));
        assert_eq!(list.paths(), ["c"]);
    }

    #[test]
    fn a_corrupt_recent_list_is_refused_not_panicked_on() {
        for value in [json!("a"), json!(1), json!([{"path": 1}]), json!([{"opened_at": 1}])] {
            assert!(RecentList::from_value(&value).is_err(), "{value} must be refused");
        }
        assert!(RecentList::from_value(&json!([])).is_ok());
    }

    #[test]
    fn a_stored_list_longer_than_the_cap_is_refused() {
        let too_many: Vec<Value> = (0..21)
            .map(|index| json!({"path": format!("p{index}"), "opened_at": 0}))
            .collect();
        assert!(RecentList::from_value(&json!(too_many)).is_err());
    }
}
