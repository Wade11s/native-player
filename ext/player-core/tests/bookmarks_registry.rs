//! The playlist's bookmark scoping, ported from upstream's own tests
//! (P2.5, issue #20).
//!
//! Each test names the case it ports from
//! `gridplayer/tests/test_playlist_bookmarks.py` at commit
//! `0d395209d6a59a98c64019ab0fbe92d147602f83`, so the two can be read side by
//! side. The registry is the same state machine, with Qt signals replaced by
//! `bool` answers.

use player_core::bookmarks::{
    bookmark, named_bookmark, Bookmark, BookmarksRegistry, CellFile, FileBookmarkEntry,
    ShareKind,
};

fn cell(uri: &str, cell: &str) -> CellFile {
    CellFile {
        uri: uri.to_owned(),
        cell: cell.to_owned(),
    }
}

fn times(times: &[i64]) -> Vec<Bookmark> {
    times.iter().copied().map(bookmark).collect()
}

/// `movie` in upstream's fixture: two named bookmarks, `A`.
fn list_a() -> Vec<Bookmark> {
    vec![bookmark(10_000), named_bookmark(30_000, "Goal")]
}

/// `B`: one bookmark at 20 s, named `Kick-off`.
fn list_b() -> Vec<Bookmark> {
    vec![named_bookmark(20_000, "Kick-off")]
}

#[test]
fn it_asks_first_saying_what_comes_of_it() {
    // `TestStoppingSharing.test_it_asks_first_saying_what_comes_of_it`
    let mut registry = BookmarksRegistry::new();
    registry.set("/media/movie.mkv", None, list_a());

    let prompt = registry
        .share_prompt(false, &[])
        .expect("stopping sharing is worth asking about");

    assert_eq!(prompt.kind, ShareKind::StopSharing);
    assert_eq!(prompt.title, "Bookmarks");
    assert_eq!(prompt.text, "Stop sharing bookmarks between cells?");
    assert!(prompt.info.contains("removed with it when it is closed"));
    assert_eq!(prompt.confirm, "Stop Sharing");
    assert_eq!(prompt.cancel, "Cancel");

    assert!(registry.set_shared(false, &[]));
    assert!(!registry.is_shared());
}

#[test]
fn thought_better_of_nothing_changes() {
    // `TestStoppingSharing.test_thought_better_of_nothing_changes`: the viewer
    // answers Cancel, so the playlist setting is never overridden and the
    // registry stays shared.
    let mut registry = BookmarksRegistry::new();
    registry.set("/media/movie.mkv", None, list_a());

    // Cancel is the caller's answer: nothing asks the registry for a change.
    assert!(registry.share_prompt(false, &[]).is_some());
    assert!(registry.is_shared());
    assert_eq!(registry.get("/media/movie.mkv", None), list_a());
}

#[test]
fn with_no_bookmarks_there_is_nothing_to_ask() {
    // `TestStoppingSharing.test_with_no_bookmarks_there_is_nothing_to_ask`
    let mut registry = BookmarksRegistry::new();
    assert!(registry.share_prompt(false, &[]).is_none());

    // The change still happens without a question.
    assert!(registry.set_shared(false, &[]));
    assert!(!registry.is_shared());
}

#[test]
fn every_cell_playing_a_file_gets_its_list() {
    // `TestStoppingSharing.test_every_cell_playing_a_file_gets_its_list`
    let mut registry = BookmarksRegistry::new();
    registry.set("/media/movie.mkv", None, list_a());

    let cells = [cell("/media/movie.mkv", "cell-1"), cell("/media/movie.mkv", "cell-2")];
    assert!(registry.set_shared(false, &cells));

    for playing in &cells {
        assert_eq!(registry.get("/media/movie.mkv", Some(&playing.cell)), list_a());
    }
}

#[test]
fn lists_that_differ_are_merged_if_the_viewer_says_so() {
    // `TestSharing.test_lists_that_differ_are_merged_if_the_viewer_says_so`
    let mut registry = BookmarksRegistry::with_shared(false);
    let cells = [cell("/media/movie.mkv", "cell-1"), cell("/media/movie.mkv", "cell-2")];
    registry.set("/media/movie.mkv", Some("cell-1"), list_a());
    registry.set("/media/movie.mkv", Some("cell-2"), list_b());

    let prompt = registry.share_prompt(true, &cells).expect("a merge question");
    assert_eq!(prompt.kind, ShareKind::Merge);
    // `"movie.mkv\n2 cells"` in upstream's box.
    assert_eq!(prompt.files.len(), 1);
    assert_eq!(prompt.files[0].name, "movie.mkv");
    assert_eq!(prompt.files[0].cells, "2 cells");

    assert!(registry.set_shared(true, &cells));
    assert!(registry.is_shared());
    assert_eq!(registry.get("/media/movie.mkv", None).len(), 3);
}

#[test]
fn or_kept_separate() {
    // `TestSharing.test_or_kept_separate`
    let mut registry = BookmarksRegistry::with_shared(false);
    let cells = [cell("/media/movie.mkv", "cell-1"), cell("/media/movie.mkv", "cell-2")];
    registry.set("/media/movie.mkv", Some("cell-1"), list_a());
    registry.set("/media/movie.mkv", Some("cell-2"), list_b());

    // "Keep Separate": the caller does not ask for the change.
    assert!(registry.share_prompt(true, &cells).is_some());
    assert!(!registry.is_shared());
    assert_eq!(registry.get("/media/movie.mkv", Some("cell-2")), list_b());
}

#[test]
fn with_one_list_to_a_file_there_is_nothing_to_ask() {
    // `TestSharing.test_with_one_list_to_a_file_there_is_nothing_to_ask`
    let mut registry = BookmarksRegistry::with_shared(false);
    let cells = [cell("/media/movie.mkv", "cell-1"), cell("/media/movie.mkv", "cell-2")];
    registry.set("/media/movie.mkv", Some("cell-1"), list_a());

    assert!(registry.share_prompt(true, &cells).is_none());
    assert!(registry.set_shared(true, &cells));
    assert_eq!(registry.get("/media/movie.mkv", None), list_a());
}

#[test]
fn a_shared_entry_left_behind_is_claimed_by_the_first_cell_to_open_the_file() {
    // `BookmarksRegistry.claim` (`player/managers/bookmarks.py:86-101`): an
    // entry without a cell, kept by cell, is one left from when they were
    // shared.
    let mut registry = BookmarksRegistry::with_shared(false);
    registry.set("/media/movie.mkv", None, list_a());
    assert_eq!(registry.get("/media/movie.mkv", Some("cell-1")), Vec::new());

    assert!(registry.claim("/media/movie.mkv", "cell-1"));
    assert_eq!(registry.get("/media/movie.mkv", Some("cell-1")), list_a());
    assert!(registry.get("/media/movie.mkv", None).is_empty());

    // A second cell has nothing left to claim.
    assert!(!registry.claim("/media/movie.mkv", "cell-2"));
}

#[test]
fn a_closed_cells_bookmarks_are_dropped_by_what_the_playlist_saves() {
    // `BookmarksRegistry.kept_entries` (`player/managers/bookmarks.py:220`):
    // "The entries but those of cells no longer open: what a playlist saved now
    // keeps."
    let mut registry = BookmarksRegistry::with_shared(false);
    registry.set("/media/a.mkv", Some("cell-1"), list_a());
    registry.set("/media/b.mkv", Some("cell-2"), list_b());
    registry.set("/media/c.mkv", None, times(&[5_000]));

    let kept = registry.kept_entries(&["cell-1".to_owned()]);
    assert_eq!(kept.len(), 2, "cell-1's own, and the shared one");
    assert_eq!(kept[0].uri, "/media/a.mkv");
    assert_eq!(kept[1].uri, "/media/c.mkv");

    assert!(registry.forget_cells_gone(&["cell-1".to_owned()]));
    assert_eq!(registry.entries().len(), 2);
    assert!(!registry.forget_cells_gone(&["cell-1".to_owned()]), "nothing left to drop");
}

#[test]
fn a_cell_the_playlist_does_not_open_keeps_its_bookmarks_for_the_first_to_claim() {
    // `BookmarksRegistry.load`'s own docstring: a cell not among those the
    // playlist opens is left for the first cell to open the file, "rather than
    // lost the next time the playlist is saved".
    let mut registry = BookmarksRegistry::with_shared(false);
    registry.load(
        vec![
            FileBookmarkEntry::new("/media/movie.mkv", Some("cell-gone".to_owned()), list_a()),
            FileBookmarkEntry::new("/media/other.mkv", Some("cell-open".to_owned()), list_b()),
        ],
        &["cell-open".to_owned()],
    );

    // The closed cell's entry became the file's shared one, ready to claim.
    assert_eq!(registry.get("/media/movie.mkv", None), list_a());
    assert_eq!(registry.get("/media/other.mkv", Some("cell-open")), list_b());
    assert!(registry.claim("/media/movie.mkv", "cell-new"));
}

#[test]
fn loading_twice_for_one_file_merges_the_lists() {
    // `load`'s duplicate-key branch: `merged((known.bookmarks, entry.bookmarks))`.
    let mut registry = BookmarksRegistry::with_shared(false);
    registry.load(
        vec![
            FileBookmarkEntry::new("/media/movie.mkv", None, list_a()),
            FileBookmarkEntry::new("/media/movie.mkv", None, list_b()),
        ],
        &[],
    );

    let shared = registry.get("/media/movie.mkv", None);
    assert_eq!(shared.len(), 3, "every place any of them marks, once");
}

#[test]
fn sharing_merges_in_grid_order_and_keeps_the_first_cells_name() {
    // `BookmarksRegistry._share` (`player/managers/bookmarks.py:268-282`): a
    // stable sort by grid position, then `merged`, so the name kept at a shared
    // place is the first cell's.
    let mut registry = BookmarksRegistry::with_shared(false);
    registry.set("/media/movie.mkv", Some("cell-1"), vec![bookmark(10_000)]);
    registry.set(
        "/media/movie.mkv",
        Some("cell-2"),
        vec![named_bookmark(10_000, "Second")],
    );

    // cell-2 is first in the grid.
    let grid = [cell("/media/movie.mkv", "cell-2"), cell("/media/movie.mkv", "cell-1")];
    assert!(registry.set_shared(true, &grid));

    assert_eq!(
        registry.get("/media/movie.mkv", None)[0].name.as_deref(),
        Some("Second")
    );
}

#[test]
fn a_file_no_cell_plays_keeps_its_shared_list_when_each_gets_its_own() {
    // `BookmarksRegistry._split` (`player/managers/bookmarks.py:283-298`): the
    // entries of files no cell plays are left for the first to open them.
    let mut registry = BookmarksRegistry::new();
    registry.set("/media/played.mkv", None, list_a());
    registry.set("/media/closed.mkv", None, list_b());

    assert!(registry.set_shared(false, &[cell("/media/played.mkv", "cell-1")]));

    assert_eq!(registry.get("/media/played.mkv", Some("cell-1")), list_a());
    assert!(registry.get("/media/played.mkv", None).is_empty());
    assert_eq!(registry.get("/media/closed.mkv", None), list_b());
}

#[test]
fn disagreeing_counts_the_cells_whose_lists_differ() {
    // `BookmarksRegistry.disagreeing` (`player/managers/bookmarks.py:194-217`).
    let mut registry = BookmarksRegistry::with_shared(false);
    registry.set("/media/a.mkv", Some("cell-1"), list_a());
    registry.set("/media/a.mkv", Some("cell-2"), list_b());
    registry.set("/media/b.mkv", Some("cell-1"), list_a());
    registry.set("/media/b.mkv", Some("cell-2"), list_a());
    registry.set("/media/c.mkv", Some("cell-1"), list_b());

    let cells = [
        cell("/media/a.mkv", "cell-1"),
        cell("/media/a.mkv", "cell-2"),
        cell("/media/b.mkv", "cell-1"),
        cell("/media/b.mkv", "cell-2"),
        cell("/media/c.mkv", "cell-1"),
    ];

    assert_eq!(
        registry.disagreeing(&cells),
        vec![("/media/a.mkv".to_owned(), 2)]
    );
}

#[test]
fn a_merge_question_names_at_most_eight_files_and_counts_the_rest() {
    // `_confirm_merge`'s `MERGE_FILES_LISTED = 8` and the "and {COUNT} more"
    // row (`player/managers/bookmarks.py:396-452`).
    let mut registry = BookmarksRegistry::with_shared(false);
    let mut cells = Vec::new();

    for index in 0..9 {
        let uri = format!("/media/movie-{index}.mkv");
        registry.set(&uri, Some("cell-1"), vec![bookmark(10_000)]);
        registry.set(&uri, Some("cell-2"), vec![bookmark(20_000)]);
        cells.push(cell(&uri, "cell-1"));
        cells.push(cell(&uri, "cell-2"));
    }

    let prompt = registry.share_prompt(true, &cells).expect("a merge question");
    assert_eq!(prompt.files.len(), 8);
    assert_eq!(prompt.more, Some(1));
}

#[test]
fn a_file_keeps_the_spelling_it_was_first_kept_by() {
    // `BookmarksRegistry._put`: "the file as it was first seen, of the ways to
    // write it" (`player/managers/bookmarks.py:250-251`).
    let mut registry = BookmarksRegistry::new();
    registry.set("/media/movie.mkv", None, list_a());
    registry.set("/media/./movie.mkv", None, list_b());

    let entries = registry.entries();
    assert_eq!(entries.len(), 1, "one file, however it is written");
    assert_eq!(entries[0].uri, "/media/movie.mkv");
    // `set` replaces the list; `add` is what merges two.
    assert_eq!(entries[0].bookmarks, list_b());

    assert!(registry.add("/media/./movie.mkv", None, list_a()));
    let entries = registry.entries();
    assert_eq!(entries[0].uri, "/media/movie.mkv");
    assert_eq!(entries[0].bookmarks.len(), 3, "add merged the two lists");
}

#[test]
fn a_set_that_changes_nothing_answers_so() {
    // `_put`'s first branch: bookmarks in the same order and places are no
    // change, and a set to nothing removes the entry.
    let mut registry = BookmarksRegistry::new();
    assert!(registry.set("/media/movie.mkv", None, list_a()));
    assert!(!registry.set("/media/movie.mkv", None, list_a()));
    assert!(registry.set("/media/movie.mkv", None, Vec::new()));
    assert!(registry.entries().is_empty());
    assert!(!registry.set("/media/movie.mkv", None, Vec::new()));
}

#[test]
fn a_shared_registry_ignores_the_cell_it_is_asked_by() {
    // `BookmarksRegistry._key` (`player/managers/bookmarks.py:239`): the cell
    // is part of the key only where each keeps its own.
    let mut registry = BookmarksRegistry::new();
    registry.set("/media/movie.mkv", Some("cell-1"), list_a());

    assert_eq!(registry.get("/media/movie.mkv", Some("cell-9")), list_a());
    assert_eq!(registry.get("/media/movie.mkv", None), list_a());
    assert_eq!(registry.get("/media/other.mkv", None), Vec::new());
}

#[test]
fn entries_can_be_put_and_removed_wholesale() {
    // `BookmarksRegistry.put_entries` / `remove_entries`
    // (`player/managers/bookmarks.py:158-174`).
    let mut registry = BookmarksRegistry::new();
    let entry = FileBookmarkEntry::new("/media/movie.mkv", None, list_a());

    registry.put_entries(vec![entry.clone()]);
    assert_eq!(registry.get("/media/movie.mkv", None), list_a());

    registry.put_entries(vec![FileBookmarkEntry::new("/media/movie.mkv", None, Vec::new())]);
    assert!(registry.entries().is_empty(), "an empty entry removes the key");

    registry.put_entries(vec![entry.clone()]);
    registry.remove_entries(&[entry]);
    assert!(registry.entries().is_empty());
}

#[test]
fn a_closed_cells_look_is_remembered() {
    // `BookmarksRegistry.remember_cell` / `cell_look`
    // (`player/managers/bookmarks.py:230-237`).
    let mut registry = BookmarksRegistry::new();
    assert!(registry.cell_look("cell-1").is_none());

    registry.remember_cell("cell-1", "Movie", "#ff0000");
    assert_eq!(
        registry.cell_look("cell-1"),
        Some(("Movie".to_owned(), "#ff0000".to_owned()))
    );

    registry.remember_cell("cell-1", "Other", "#00ff00");
    assert_eq!(
        registry.cell_look("cell-1"),
        Some(("Other".to_owned(), "#00ff00".to_owned()))
    );
}

#[test]
fn merging_lists_keeps_one_bookmark_a_place_and_fills_the_firsts_gaps() {
    // `utils/bookmarks.py::merged`, the rule sharing leans on.
    let mut colored = bookmark(10_000);
    colored.color = Some("#112233".into());

    let merged = player_core::bookmarks::merged(&[
        vec![colored],
        vec![named_bookmark(10_300, "Goal")],
    ]);

    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].name.as_deref(), Some("Goal"));
    assert_eq!(merged[0].color.as_deref(), Some("#112233"));
}
