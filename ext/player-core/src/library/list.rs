//! One cell's list — the items it steps through — and the rules for finding
//! the next one, ported from upstream `gridplayer/utils/list_navigator.py`
//! and the shuffle of `gridplayer/utils/next_file.py` (`ShuffleBag`).
//!
//! A cell steps through one of two things: the **list** a playlist gives it
//! (`MediaList` items, resolved through `list_id` + `list_index`, upstream
//! `_video_on_its_list`), or the **files of its folder** (a [`FolderScan`]
//! snapshot, taken on a worker and refreshed when the folder may have
//! changed). Both end up as a `Vec<PlayItem>` here, so the transition rules
//! are one implementation and the pure tests never touch the disk.
//!
//! Upstream's place-finding rules are kept exactly:
//!
//! 1. the item key it was put in by, where that is still the same file;
//! 2. else the `list_index` it was left at, where the file there is the same;
//! 3. else the first place the file is at;
//! 4. else where it was, marked not found — so a file taken off the list is
//!    counted from where it would be (`neighbour_place`'s off-by-one).
//!
//! Stepping skips items that are gone, at most [`MAX_MISSING_FILES`] in a
//! row (`list_neighbour`), and reports whether the way to the item found went
//! round an end of the list — which is what `list_end_action` reacts to.

use std::collections::BTreeSet;

use crate::playlist::MediaList;

use super::extensions::MediaKind;
use super::natural::{MAX_MISSING_FILES, neighbour_place, wrapped_place};
use super::scan::FolderScan;

/// How far back Previous can go in a shuffle (upstream
/// `SHUFFLE_HISTORY_LENGTH`).
pub const SHUFFLE_HISTORY_LENGTH: usize = 1000;

/// Which way a cell was asked to step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The next item along.
    Next,
    /// The item before.
    Previous,
    /// One not played yet, at random.
    Random,
    /// Back to the one played before, at random (`shuffle_file`'s Previous).
    Back,
}

/// One item a cell plays: a local file (absolute path) or, in a future
/// phase, a list item's link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayItem {
    /// The absolute path (or a list item's URI), ready for `loadfile`.
    pub uri: String,
    /// What the list calls it, when it does.
    pub title: Option<String>,
    /// What the file is, by extension.
    pub kind: MediaKind,
    /// The playlist list item's key, when the item came from one.
    pub list_item_key: Option<i64>,
}

impl PlayItem {
    /// An item for a local path, titled by its file name (upstream's default
    /// `Video.title` is empty and the overlay shows the file's name).
    pub fn local(path: impl Into<String>) -> Self {
        let path = path.into();
        let kind = std::path::Path::new(&path)
            .file_name()
            .map(|name| super::extensions::media_kind(&name.to_string_lossy()))
            .unwrap_or(MediaKind::Video);

        Self {
            uri: path,
            title: None,
            kind,
            list_item_key: None,
        }
    }

    /// The item for a list item, its key and title kept.
    pub fn from_list_item(item: &crate::playlist::model::ListItem) -> Self {
        let kind = std::path::Path::new(&item.uri)
            .file_name()
            .map(|name| super::extensions::media_kind(&name.to_string_lossy()))
            .unwrap_or(MediaKind::Video);

        Self {
            uri: item.uri.clone(),
            title: item.title.clone(),
            kind,
            list_item_key: Some(item.key),
        }
    }

    /// The name to show: the list's title, else the file name.
    pub fn display_title(&self) -> String {
        if let Some(title) = self.title.as_ref().filter(|title| !title.is_empty()) {
            return title.clone();
        }

        std::path::Path::new(&self.uri)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.uri.clone())
    }
}

/// Where a cell is on its list: the place, and whether the video playing is
/// still on it (upstream `ListPlace`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListPlace {
    /// Where the item is, or would be.
    pub index: i64,
    /// Whether the video playing is on the list at all.
    pub is_found: bool,
}

impl ListPlace {
    /// The place clamped into a list of `count` items, for indexing.
    pub fn clamp(self, count: usize) -> Option<usize> {
        if count == 0 {
            return None;
        }
        let clamped = self.index.clamp(0, count as i64 - 1);
        Some(clamped as usize)
    }
}

/// Upstream `list_place`: where the video is on the list.
///
/// `key` is the key of the item the video was put in by (the cell remembers
/// it); `hint` is the `list_index` it was left at.
pub fn list_place(items: &[PlayItem], uri: &str, hint: Option<i64>, key: Option<i64>) -> ListPlace {
    if items.is_empty() {
        return ListPlace {
            index: 0,
            is_found: false,
        };
    }

    if let Some(key) = key
        && let Some(index) = items
            .iter()
            .position(|item| item.list_item_key == Some(key) && same_file(&item.uri, uri))
    {
        return ListPlace {
            index: index as i64,
            is_found: true,
        };
    }

    if let Some(hint) = hint
        && let Some(item) = usize::try_from(hint).ok().and_then(|hint| items.get(hint))
        && same_file(&item.uri, uri)
    {
        return ListPlace {
            index: hint,
            is_found: true,
        };
    }

    if let Some(index) = items.iter().position(|item| same_file(&item.uri, uri)) {
        return ListPlace {
            index: index as i64,
            is_found: true,
        };
    }

    let Some(hint) = hint else {
        return ListPlace {
            index: 0,
            is_found: false,
        };
    };

    ListPlace {
        index: hint.clamp(0, items.len() as i64),
        is_found: false,
    }
}

/// Whether two local URIs name the same file.
///
/// **A deliberate local adaptation, not upstream's rule:** macOS (APFS,
/// HFS+) is case-insensitive by default, so `/v/Clip.mp4` and `/v/clip.mp4`
/// are one file and are compared case-insensitively here. Upstream's
/// `file_key` (`bookmarks.py:62`) is `os.path.normcase(os.path.normpath(uri))`,
/// which on POSIX is case-**sensitive** and collapses `..`, doubled and
/// trailing separators; this port keeps the case-insensitive comparison the
/// platform's filesystem already makes and does no path normalization (the
/// app's own URIs are already absolute, canonical paths — see ADR 0008 §2).
pub fn same_file(one: &str, other: &str) -> bool {
    if is_url(one) || is_url(other) {
        return one == other;
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        one.to_lowercase() == other.to_lowercase()
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        one == other
    }
}

/// Whether a URI is a link rather than a local path.
pub fn is_url(uri: &str) -> bool {
    uri.contains("://")
        || uri.starts_with("rtsp:")
        || uri.starts_with("rtmp:")
        || uri.starts_with("smb:")
}

/// Upstream `_neighbour`: the place so many on, and whether that went round
/// an end of the list.
pub fn neighbour(count: usize, place: ListPlace, step: i64) -> Option<(usize, bool)> {
    if count == 0 {
        return None;
    }

    let target = neighbour_place(place.index, place.is_found, step);
    let (index, is_wrapped) = wrapped_place(target, count);

    Some((index, is_wrapped))
}

/// Upstream `list_neighbour`: the next item along that can be played, and
/// whether the way to it went round an end; `None` where there is none, or
/// too many in a row are gone.
pub fn list_neighbour(
    items: &[PlayItem],
    place: ListPlace,
    step: i64,
    exists: &dyn Fn(&PlayItem) -> bool,
) -> (Option<usize>, bool) {
    if items.is_empty() {
        return (None, false);
    }

    let mut is_round = false;
    let mut place = place;

    for _ in 0..MAX_MISSING_FILES {
        let Some((index, is_wrapped)) = neighbour(items.len(), place, step) else {
            return (None, is_round);
        };
        is_round |= is_wrapped;

        if exists(&items[index]) {
            return (Some(index), is_round);
        }

        place = ListPlace {
            index: index as i64,
            is_found: true,
        };
    }

    (None, is_round)
}

/// Where a video's play target comes from, upstream `_video_on_its_list`:
/// a cell playing a list plays its item **even where the file it was on is
/// gone**, so it can go on along the list; a cell playing a file of its own
/// has nothing else and goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListResolution {
    /// Plays a file of its own.
    PlaysItself,
    /// Plays `items[index]` of the playlist's list `list_id`.
    PlaysListItem {
        /// The list's id in the playlist.
        list_id: String,
        /// The item's place on it.
        index: usize,
        /// The item's URI.
        uri: String,
    },
}

/// Resolve a cell's `list_id` + `list_index` against the playlist's lists.
///
/// A cell with no `list_id` plays its own file. A cell whose list is missing
/// from the playlist plays its own file too (the playlist was saved by an
/// older build or the list was dropped); one whose index is out of range
/// resolves to the first item, as upstream's clamped hint does.
pub fn resolve_list_target(
    list_id: Option<&str>,
    list_index: Option<i64>,
    lists: &[MediaList],
) -> Option<ListResolution> {
    let list_id = list_id?;
    let list = lists
        .iter()
        .find(|list| list.id.to_string() == list_id)
        .or_else(|| lists.iter().find(|list| list.name == list_id))?;

    if list.items.is_empty() {
        return None;
    }

    let index = list_index
        .and_then(|index| usize::try_from(index).ok())
        .filter(|index| *index < list.items.len())
        .unwrap_or(0);

    Some(ListResolution::PlaysListItem {
        list_id: list.id.to_string(),
        index,
        uri: list.items[index].uri.clone(),
    })
}

/// The items of a playlist list, in play order.
pub fn items_of_list(list: &MediaList) -> Vec<PlayItem> {
    list.items.iter().map(PlayItem::from_list_item).collect()
}

/// The items of a folder snapshot, filtered to the kinds a cell steps
/// through.
pub fn items_of_scan(scan: &FolderScan, kinds: &[MediaKind]) -> Vec<PlayItem> {
    scan.of_kinds(kinds)
        .files
        .iter()
        .map(|path| PlayItem::local(path.to_string_lossy().into_owned()))
        .collect()
}

/// A small deterministic generator, so a shuffle's outcome is reproducible
/// in tests (upstream uses `random.Random`; only the "every file once per
/// round" guarantee is part of the contract).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rng {
    state: u64,
}

impl Rng {
    /// A generator from a seed.
    pub fn new(seed: u64) -> Self {
        Self {
            state: seed ^ 0x9e37_79b9_7f4a_7c15,
        }
    }

    fn next_u64(&mut self) -> u64 {
        // SplitMix64.
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number in `0..bound` (`bound > 0`).
    fn below(&mut self, bound: usize) -> usize {
        if bound <= 1 {
            return 0;
        }
        (self.next_u64() % bound as u64) as usize
    }

    /// A number in `min..=max` (upstream's `randint`, both ends included).
    fn inclusive(&mut self, min: usize, max: usize) -> usize {
        if max <= min {
            return min;
        }
        min + self.below(max - min + 1)
    }

    fn shuffle<T>(&mut self, items: &mut [T]) {
        for index in (1..items.len()).rev() {
            let swap = self.below(index + 1);
            items.swap(index, swap);
        }
    }
}

/// Every file once, in an order of its own, before any comes round again
/// (upstream `ShuffleBag`).
///
/// What was played is kept, so Previous goes back through it and Next comes
/// forward again through the same ones. Kept for one cell, and only for as
/// long as the app is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShuffleBag {
    rng: Rng,
    /// The files played, the one playing last.
    played: Vec<String>,
    /// The ones still to come before the order starts over.
    pending: Vec<String>,
    /// The files there were, to tell those added and those gone from.
    known: BTreeSet<String>,
    /// The scope (root, recursion, kinds) a change in starts the order over.
    scope: Option<String>,
}

impl Default for ShuffleBag {
    fn default() -> Self {
        Self::new(Rng::new(0x5eed))
    }
}

impl ShuffleBag {
    /// An empty bag using `rng`.
    pub fn new(rng: Rng) -> Self {
        Self {
            rng,
            played: Vec::new(),
            pending: Vec::new(),
            known: BTreeSet::new(),
            scope: None,
        }
    }

    /// Whether every one has been played since the order last started.
    pub fn is_round_over(&self) -> bool {
        !self.played.is_empty() && self.pending.is_empty()
    }

    /// The file playing now, if any.
    pub fn current(&self) -> Option<&str> {
        self.played.last().map(String::as_str)
    }

    /// Bring the order up to date with the files there are now, and with the
    /// one playing, which may have come some other way.
    pub fn sync(&mut self, scope: &str, files: &[String], current: &str) {
        let files_set: BTreeSet<String> = files.iter().cloned().collect();

        if self.scope.as_deref() != Some(scope) || self.played.is_empty() {
            self.scope = Some(scope.to_owned());
            self.known = files_set;
            self.played = vec![current.to_owned()];
            self.pending = self.shuffled(
                files
                    .iter()
                    .filter(|file| file.as_str() != current)
                    .cloned(),
            );
            return;
        }

        let added: Vec<String> = files
            .iter()
            .filter(|file| !self.known.contains(*file))
            .cloned()
            .collect();
        let gone: Vec<String> = self
            .known
            .iter()
            .filter(|file| !files_set.contains(*file))
            .cloned()
            .collect();
        self.known = files_set;

        if !gone.is_empty() {
            self.pending.retain(|file| !gone.contains(file));

            // The one playing stays, even gone: it is where Previous counts
            // from.
            let last = self.played.pop();
            self.played.retain(|file| !gone.contains(file));
            if let Some(last) = last {
                self.played.push(last);
            }
        }

        // Put in at random among those still to come.
        for file in added {
            if file != current {
                let place = self.rng.inclusive(0, self.pending.len());
                self.pending.insert(place, file);
            }
        }

        if self.played.last().map(String::as_str) != Some(current) {
            self.pending.retain(|file| file != current);
            self.push_played(current);
        }
    }

    /// The next one in the order, starting a new order once every file has
    /// been played.
    ///
    /// One open elsewhere is put off till later where there is another to
    /// play, and one that is gone is left out.
    pub fn next(
        &mut self,
        avoid: &BTreeSet<String>,
        exists: &dyn Fn(&str) -> bool,
    ) -> Option<String> {
        let current = self.played.last().cloned();

        loop {
            if self.pending.is_empty() {
                self.start_over(current.as_deref(), &[]);
            }

            if self.pending.is_empty() {
                return None;
            }

            let mut place = match self.first_free(avoid) {
                Some(free) => free,
                None => {
                    // Every one still to come is open elsewhere: the next
                    // order starts now, with those still owed first in it.
                    let owed = self.pending.clone();
                    self.start_over(current.as_deref(), &owed);
                    let mut pending = owed;
                    pending.append(&mut self.pending);
                    self.pending = pending;

                    let mut avoid_with_current = avoid.clone();
                    if let Some(current) = current.as_ref() {
                        avoid_with_current.insert(current.clone());
                    }

                    self.first_free(&avoid_with_current)
                        .or_else(|| self.first_free(avoid))
                        .unwrap_or(0)
                }
            };

            if place >= self.pending.len() {
                place = 0;
            }

            let file = self.pending.remove(place);

            if exists(&file) {
                self.push_played(&file);
                return Some(file);
            }

            self.known.remove(&file);
        }
    }

    /// The one played before this one that is still there, `None` where there
    /// was none. This one goes back to be the next to come.
    pub fn previous(&mut self, exists: &dyn Fn(&str) -> bool) -> Option<String> {
        if self.played.len() < 2 {
            return None;
        }

        let current = self.played.pop()?;

        while let Some(last) = self.played.last() {
            if exists(last) {
                break;
            }
            let gone = self.played.pop()?;
            self.known.remove(&gone);
        }

        if self.played.is_empty() {
            self.played.push(current);
            return None;
        }

        self.pending.insert(0, current);

        self.played.last().cloned()
    }

    fn first_free(&self, avoid: &BTreeSet<String>) -> Option<usize> {
        self.pending.iter().position(|file| !avoid.contains(file))
    }

    fn start_over(&mut self, current: Option<&str>, owed: &[String]) {
        let owed: BTreeSet<String> = owed.iter().cloned().collect();
        let known: Vec<String> = self
            .known
            .iter()
            .filter(|file| !owed.contains(*file))
            .cloned()
            .collect();
        let mut order = self.shuffled(known.into_iter());

        // Not the one that just played first, where there is any other.
        if order.len() > 1 && order[0].as_str() == current.unwrap_or_default() {
            let swap = self.rng.inclusive(1, order.len() - 1);
            order.swap(0, swap);
        }

        self.pending = order;
    }

    fn shuffled(&mut self, files: impl Iterator<Item = String>) -> Vec<String> {
        // Sorted first, so the order depends on nothing but the rng.
        let mut order: Vec<String> = files.collect();
        order.sort();
        self.rng.shuffle(&mut order);
        order
    }

    fn push_played(&mut self, file: &str) {
        self.played.push(file.to_owned());

        if self.played.len() > SHUFFLE_HISTORY_LENGTH {
            let excess = self.played.len() - SHUFFLE_HISTORY_LENGTH;
            self.played.drain(..excess);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(names: &[&str]) -> Vec<PlayItem> {
        names
            .iter()
            .map(|name| PlayItem::local(format!("/videos/{name}")))
            .collect()
    }

    fn uris(items: &[PlayItem]) -> Vec<String> {
        items.iter().map(|item| item.uri.clone()).collect()
    }

    #[test]
    fn place_is_found_by_index_then_by_file() {
        let list = items(&["a.mp4", "b.mp4", "c.mp4"]);

        assert_eq!(
            list_place(&list, "/videos/b.mp4", Some(1), None),
            ListPlace {
                index: 1,
                is_found: true
            }
        );
        // A stale index falls through to the file search.
        assert_eq!(
            list_place(&list, "/videos/c.mp4", Some(0), None),
            ListPlace {
                index: 2,
                is_found: true
            }
        );
    }

    #[test]
    fn a_file_off_the_list_is_counted_from_where_it_would_be() {
        let list = items(&["a.mp4", "b.mp4", "c.mp4"]);
        let place = list_place(&list, "/videos/gone.mp4", Some(1), None);

        assert_eq!(
            place,
            ListPlace {
                index: 1,
                is_found: false
            }
        );
        // Next from a file not on the list is the one at that place, not the
        // one after it (`neighbour_place`).
        assert_eq!(neighbour(3, place, 1), Some((1, false)));
        assert_eq!(neighbour(3, place, -1), Some((0, false)));
    }

    #[test]
    fn stepping_wraps_and_reports_it() {
        let list = items(&["a.mp4", "b.mp4", "c.mp4"]);
        let exists = |_: &PlayItem| true;

        assert_eq!(
            list_neighbour(
                &list,
                ListPlace {
                    index: 2,
                    is_found: true
                },
                1,
                &exists
            ),
            (Some(0), true)
        );
        assert_eq!(
            list_neighbour(
                &list,
                ListPlace {
                    index: 0,
                    is_found: true
                },
                -1,
                &exists
            ),
            (Some(2), true)
        );
    }

    #[test]
    fn missing_items_are_skipped_and_the_walk_stays_bounded() {
        let list = items(&["a.mp4", "b.mp4", "c.mp4"]);
        let only_c = |item: &PlayItem| item.uri.ends_with("c.mp4");

        assert_eq!(
            list_neighbour(
                &list,
                ListPlace {
                    index: 0,
                    is_found: true
                },
                1,
                &only_c
            ),
            (Some(2), false)
        );
        assert_eq!(
            list_neighbour(
                &list,
                ListPlace {
                    index: 0,
                    is_found: true
                },
                1,
                &|_| false
            ),
            (None, true),
            "every item gone: the bounded walk wrapped and found none"
        );
    }

    #[test]
    fn a_shuffle_plays_every_file_once_before_repeating() {
        let files: Vec<String> = (0..7).map(|index| format!("/videos/{index}.mp4")).collect();
        let mut bag = ShuffleBag::new(Rng::new(7));
        bag.sync("scope", &files, &files[0]);

        let mut order = vec![files[0].clone()];
        for _ in 0..6 {
            order.push(bag.next(&BTreeSet::new(), &|_| true).expect("an item"));
        }

        let mut sorted = order.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), files.len(), "every file once: {order:?}");
        assert!(bag.is_round_over());

        // The next round starts over rather than stopping.
        assert!(bag.next(&BTreeSet::new(), &|_| true).is_some());
    }

    #[test]
    fn a_shuffle_avoids_files_open_elsewhere_where_it_can() {
        let files: Vec<String> = (0..4).map(|index| format!("/videos/{index}.mp4")).collect();
        let mut bag = ShuffleBag::new(Rng::new(11));
        bag.sync("scope", &files, &files[0]);

        let avoid: BTreeSet<String> = files[0..3].iter().cloned().collect();
        // Only 4 is free: every pick must be it.
        for _ in 0..3 {
            assert_eq!(
                bag.next(&avoid, &|_| true).as_deref(),
                Some("/videos/3.mp4")
            );
            bag.sync("scope", &files, "/videos/3.mp4");
        }
    }

    #[test]
    fn shuffle_previous_walks_back_through_what_was_played() {
        let files: Vec<String> = (0..4).map(|index| format!("/videos/{index}.mp4")).collect();
        let mut bag = ShuffleBag::new(Rng::new(3));
        bag.sync("scope", &files, &files[0]);

        let first = bag.next(&BTreeSet::new(), &|_| true).expect("an item");
        assert_eq!(bag.previous(&|_| true).as_deref(), Some(files[0].as_str()));
        assert_eq!(bag.previous(&|_| true), None);
        // And the one stepped back from comes next again.
        assert_eq!(bag.next(&BTreeSet::new(), &|_| true), Some(first));
    }

    #[test]
    fn gone_files_are_left_out_of_a_shuffle() {
        let files: Vec<String> = (0..3).map(|index| format!("/videos/{index}.mp4")).collect();
        let mut bag = ShuffleBag::new(Rng::new(5));
        bag.sync("scope", &files, &files[0]);

        let exists = |file: &str| !file.ends_with("1.mp4") && !file.ends_with("2.mp4");
        assert_eq!(
            bag.next(&BTreeSet::new(), &exists).as_deref(),
            Some("/videos/0.mp4")
        );
    }

    fn list_item(uri: &str, key: i64) -> crate::playlist::model::ListItem {
        use crate::playlist::model::{Extra, ListItem};

        ListItem {
            uri: uri.to_owned(),
            title: None,
            duration_ms: None,
            group: None,
            http_headers: None,
            shape: None,
            is_added: false,
            is_renamed: false,
            details: None,
            key,
            extra: Extra::new(),
        }
    }

    fn media_list(name: &str, items: Vec<crate::playlist::model::ListItem>) -> MediaList {
        let mut list: MediaList = serde_json::from_str(
            r#"{"id": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", "name": "", "items": []}"#,
        )
        .expect("a minimal list");
        list.name = name.to_owned();
        list.items = items;
        list
    }

    #[test]
    fn a_linked_list_item_resolves_from_the_playlist_list() {
        let list = media_list(
            "folder",
            vec![list_item("/media/a.mp4", 7), list_item("/media/b.mp4", 8)],
        );
        let id = list.id.to_string();
        let lists = vec![list];

        assert_eq!(
            resolve_list_target(Some(&id), Some(1), &lists),
            Some(ListResolution::PlaysListItem {
                list_id: id.clone(),
                index: 1,
                uri: "/media/b.mp4".to_owned(),
            })
        );
        // Out of range clamps to the first item, as upstream's hint does.
        assert!(matches!(
            resolve_list_target(Some(&id), Some(99), &lists),
            Some(ListResolution::PlaysListItem { index: 0, .. })
        ));
        // No list id: the cell plays its own file.
        assert_eq!(resolve_list_target(None, Some(0), &lists), None);
        // A list the playlist does not have: also nothing to resolve.
        assert_eq!(resolve_list_target(Some("missing"), Some(0), &lists), None);
        // And the items are the list's, key and title kept.
        assert_eq!(
            uris(&items_of_list(&lists[0])),
            vec!["/media/a.mp4", "/media/b.mp4"]
        );
        assert_eq!(items_of_list(&lists[0])[0].list_item_key, Some(7));
    }
}
