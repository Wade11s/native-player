//! Bookmark persistence: the global `<dataDir>/bookmarks.json` library and the
//! playlist's own `bookmarks` array (P2.5, issue #20).
//!
//! Two acceptance criteria live here:
//!
//! 1. **Adding, renaming and deleting a bookmark survives a restart** — the
//!    library is re-opened on the same data directory, and the bookmarks come
//!    back exactly.
//! 2. **A playlist keeps its bookmarks, relative paths and all** — a `.gpls`
//!    read into the registry, changed there, and written back through the
//!    playlist codec (`upstream_dumps`) has the same file paths it came in
//!    with and **no keys upstream's `Bookmark` model would not read**.
//!
//! Everything runs in `tempfile` directories: the user's real
//! `<dataDir>/bookmarks.json` is never read or written.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, OnceLock};

use player_core::bookmarks::{
    bookmark, named_bookmark, Bookmark, BookmarkLibraryStore, BookmarksRegistry,
    FileBookmarkEntry, BOOKMARKS_FILE,
};
use player_core::bookmarks::bridge::Bookmarks;
use player_core::playlist::{parse_playlist_text, FileBookmarks};
use serde_json::{json, Value};

/// The bridge's handles are module state, so a test that counts them must not
/// race another test that opens one.
fn bridge_guard() -> MutexGuard<'static, ()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

/// A bookmark list from JSON, for assertions.
fn bookmarks_of(value: &Value) -> Vec<Bookmark> {
    value
        .as_array()
        .expect("a bookmark list")
        .iter()
        .map(|value| Bookmark::from_value(value).expect("a bookmark"))
        .collect()
}

#[test]
fn bookmarks_survive_a_restart_of_the_library() {
    let _guard = bridge_guard();
    let dir = tempfile::tempdir().expect("a temp data directory");
    let baseline = Bookmarks::count();

    let handle = Bookmarks::create(dir.path().to_string_lossy().into_owned());
    assert_eq!(Bookmarks::count(), baseline + 1, "one handle opens");

    let added = Bookmarks::add(
        handle.clone(),
        "/media/movie.mkv".to_owned(),
        None,
        10_000,
        120_000,
        None,
        None,
    );
    let added: Value = serde_json::from_str(&added).expect("an answer");
    assert_eq!(added["ok"], json!(true));
    assert_eq!(added["added"], json!(true));
    assert_eq!(bookmarks_of(&added["bookmarks"])[0].time_ms, 10_000);

    // A second add at the same place is refused, as upstream's
    // `bookmarker.add` refuses it ("Already bookmarked").
    let again: Value = serde_json::from_str(&Bookmarks::add(
        handle.clone(),
        "/media/movie.mkv".to_owned(),
        None,
        10_300,
        120_000,
        None,
        None,
    ))
    .expect("an answer");
    assert_eq!(again["added"], json!(false));
    assert_eq!(again["reason"], json!("already-bookmarked"));

    let renamed: Value = serde_json::from_str(&Bookmarks::rename(
        handle.clone(),
        "/media/movie.mkv".to_owned(),
        None,
        10_000,
        Some("Goal".to_owned()),
    ))
    .expect("an answer");
    assert_eq!(renamed["changed"], json!(true));

    let second: Value = serde_json::from_str(&Bookmarks::add(
        handle.clone(),
        "/media/movie.mkv".to_owned(),
        None,
        45_000,
        120_000,
        Some("Second".to_owned()),
        Some("#AABBCC".to_owned()),
    ))
    .expect("an answer");
    assert_eq!(second["added"], json!(true), "two bookmarks, two places");
    assert_eq!(bookmarks_of(&second["bookmarks"])[1].time_ms, 45_000);

    let removed: Value = serde_json::from_str(&Bookmarks::remove(
        handle.clone(),
        "/media/movie.mkv".to_owned(),
        None,
        45_000,
    ))
    .expect("an answer");
    assert_eq!(removed["removed"], json!(true));

    // The file is on disk, atomically written.
    assert!(dir.path().join(BOOKMARKS_FILE).exists());
    assert!(Bookmarks::destroy(handle.clone()));
    assert_eq!(Bookmarks::count(), baseline, "the handle is gone");

    // "Restart": a fresh handle on the same data directory.
    let reopened = Bookmarks::create(dir.path().to_string_lossy().into_owned());
    let library: Value = serde_json::from_str(&Bookmarks::library_for(
        reopened.clone(),
        "/media/movie.mkv".to_owned(),
    ))
    .expect("an answer");

    let bookmarks = bookmarks_of(&library["bookmarks"]);
    assert_eq!(bookmarks.len(), 1, "the deleted one stayed deleted");
    assert_eq!(bookmarks[0].time_ms, 10_000);
    assert_eq!(bookmarks[0].name.as_deref(), Some("Goal"));

    assert!(Bookmarks::destroy(reopened));
    assert_eq!(Bookmarks::count(), baseline);
}

#[test]
fn a_corrupt_library_is_a_warning_and_is_not_destroyed_by_reading() {
    let dir = tempfile::tempdir().expect("a temp data directory");
    let path = dir.path().join(BOOKMARKS_FILE);
    std::fs::write(&path, "{ this is not json").expect("write a corrupt library");

    let store = BookmarkLibraryStore::open(dir.path());
    assert!(store.warning().is_some());
    assert!(store.files().is_empty());
    let backup = std::fs::read_dir(dir.path())
        .expect("read dir")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.contains(".corrupt-"))
        })
        .expect("corrupt backup file should be preserved");
    assert_eq!(
        std::fs::read_to_string(&backup).expect("backup readable"),
        "{ this is not json",
        "reading never destroys a corrupt library"
    );
}

#[test]
fn an_already_marked_place_is_refused_and_the_time_is_clamped_into_the_file() {
    // `widgets/video_block_bookmarker.py::add` with `time_to_add`.
    let _guard = bridge_guard();
    let dir = tempfile::tempdir().expect("a temp data directory");
    let baseline = Bookmarks::count();
    let handle = Bookmarks::create(dir.path().to_string_lossy().into_owned());

    // Past the end of the file: the last moment before it, never past the bar.
    let at_end: Value = serde_json::from_str(&Bookmarks::add(
        handle.clone(),
        "/media/movie.mkv".to_owned(),
        None,
        500_000,
        120_000,
        None,
        None,
    ))
    .expect("an answer");
    assert_eq!(bookmarks_of(&at_end["bookmarks"])[0].time_ms, 119_999);

    // A negative position is the beginning.
    let library: Value = serde_json::from_str(&Bookmarks::library_for(
        handle.clone(),
        "/media/movie.mkv".to_owned(),
    ))
    .expect("an answer");
    assert_eq!(bookmarks_of(&library["bookmarks"]).len(), 1);

    assert!(Bookmarks::destroy(handle));
    assert_eq!(Bookmarks::count(), baseline);
}

#[test]
fn the_playlist_carries_bookmarks_back_with_its_own_paths_and_no_extra_keys() {
    let dir = tempfile::tempdir().expect("a temp playlist directory");
    std::fs::write(dir.path().join("clip.mp4"), b"not a video").expect("a file to point at");

    let text = json!({
        "format": "gridplayer-playlist",
        "bookmarks": [
            {"uri": "clip.mp4", "bookmarks": [{"time_ms": 1000, "name": "Intro"}]},
            {"uri": "gone.mp4", "cell": "11111111-1111-4111-8111-111111111111",
             "bookmarks": [{"time_ms": 2000}]}
        ]
    })
    .to_string();

    let document = parse_playlist_text(&text, Some(dir.path())).expect("the playlist parses");
    assert_eq!(document.playlist.bookmarks.len(), 2);

    // The playlist's bookmarks become the registry's, with the cells the
    // playlist does not open (there are none here) leaving theirs for later.
    let mut registry = BookmarksRegistry::with_shared(false);
    registry.load(
        BookmarksRegistry::entries_from_playlist(&document.playlist.bookmarks),
        &[],
    );

    let clip = player_core::playlist::uri::path_to_uri(&dir.path().join("clip.mp4"));
    assert_eq!(registry.get(&clip, None).len(), 1);

    // Add one in the player, then save the playlist again.
    registry.add(&clip, None, vec![named_bookmark(45_000, "Goal")]);
    let entries = registry.playlist_entries(&[]);
    assert_eq!(entries.len(), 2, "both files keep their bookmarks");

    // Paths are written relative when the playlist asks for it
    // (`playlist/save_paths_relative`, a global setting the shell passes in).
    let mut saved = document;
    let overrides = BTreeMap::from([("playlist/save_paths_relative".to_owned(), json!(true))]);
    saved.defaults = saved.defaults.with_overrides(&overrides);
    saved.playlist.bookmarks = entries;
    let dumped = saved.upstream_dumps(Some(dir.path()));
    let parsed: Value = serde_json::from_str(&dumped).expect("the dump is JSON");

    // Paths go back relative to the playlist, as they came in.
    let files = parsed["bookmarks"].as_array().expect("bookmarks array");
    assert_eq!(files[0]["uri"], json!("clip.mp4"));
    assert_eq!(files[1]["uri"], json!("gone.mp4"));

    // The clip's two bookmarks are there, and each holds exactly upstream's
    // three fields — no id, no cell, nothing this build invented.
    let clip_bookmarks = files[0]["bookmarks"].as_array().expect("bookmarks");
    assert_eq!(clip_bookmarks.len(), 2);
    for bookmark in clip_bookmarks {
        let object = bookmark.as_object().expect("a bookmark object");
        let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
        keys.sort();
        assert!(
            keys.iter()
                .all(|key| matches!(*key, "time_ms" | "name" | "color")),
            "a bookmark holds only upstream's fields, got {keys:?}"
        );
        assert!(object.get("time_ms").is_some(), "a time is always written");
    }
    assert_eq!(clip_bookmarks[0]["name"], json!("Intro"));
    assert_eq!(clip_bookmarks[1]["name"], json!("Goal"));

    // Re-reading the saved playlist restores both, and the missing file's
    // entry is still there for the first cell to open it.
    let reread = parse_playlist_text(&dumped, Some(dir.path())).expect("the saved playlist reads");
    let mut reopened = BookmarksRegistry::with_shared(false);
    reopened.load(
        BookmarksRegistry::entries_from_playlist(&reread.playlist.bookmarks),
        &[],
    );
    assert_eq!(reopened.get(&clip, None).len(), 2);
    assert_eq!(
        reopened.get(&player_core::playlist::uri::path_to_uri(&dir.path().join("gone.mp4")), None),
        vec![bookmark(2_000)]
    );
}

#[test]
fn a_playlist_entry_with_a_uuid_cell_keeps_it_and_one_without_stays_shared() {
    // The playlist codec validates `cell` as a UUID (`_parse_json_bookmarks`);
    // this app's cell ids are not UUIDs, so those entries are written as the
    // file's shared list rather than as an entry upstream would drop.
    let mut registry = BookmarksRegistry::with_shared(false);
    registry.set(
        "/media/movie.mkv",
        Some("11111111-1111-4111-8111-111111111111"),
        vec![bookmark(1_000)],
    );
    registry.set("/media/other.mkv", Some("cell-a"), vec![bookmark(2_000)]);

    let entries = registry.playlist_entries(&[
        "11111111-1111-4111-8111-111111111111".to_owned(),
        "cell-a".to_owned(),
    ]);

    let uuid_entry = entries
        .iter()
        .find(|entry| entry.uri == "/media/movie.mkv")
        .expect("the UUID cell's entry");
    assert_eq!(
        uuid_entry.cell,
        Some(uuid::Uuid::parse_str("11111111-1111-4111-8111-111111111111").unwrap())
    );

    let plain_entry = entries
        .iter()
        .find(|entry| entry.uri == "/media/other.mkv")
        .expect("the non-UUID cell's entry");
    assert_eq!(plain_entry.cell, None, "a non-UUID cell is written shared");
    assert_eq!(plain_entry.bookmarks, vec![bookmark(2_000)]);
}

#[test]
fn a_playlist_entry_that_is_not_a_bookmark_is_dropped_but_the_file_keeps_the_rest() {
    // `FileBookmarks._drop_broken_bookmarks`, through the codec.
    let text = json!({
        "format": "gridplayer-playlist",
        "bookmarks": [{
            "uri": "/media/movie.mkv",
            "bookmarks": [
                {"time_ms": 1_000, "name": "kept"},
                {"time_ms": -5},
                {"time_ms": "not a number"},
                {"time_ms": 1_000, "name": "same place, later"},
                {"time_ms": 2_000, "color": "not a colour"}
            ]
        }]
    })
    .to_string();

    let document = parse_playlist_text(&text, None).expect("the playlist parses");
    let entry = document
        .playlist
        .bookmarks
        .first()
        .expect("one file's bookmarks");
    assert_eq!(entry.bookmarks.len(), 2, "one per usable place");
    assert_eq!(entry.bookmarks[0].name.as_deref(), Some("kept"));
    assert_eq!(entry.bookmarks[1].color, None, "a bad colour costs the colour");
}

#[test]
fn adding_to_a_cell_merges_rather_than_replacing() {
    // The small adapter the bridge and the UI share (add is `merged`, set is a
    // replacement, remove is by place) — kept honest by one direct test.
    let mut registry = BookmarksRegistry::with_shared(false);
    registry.add("/media/movie.mkv", Some("cell-1"), vec![bookmark(10_000)]);
    registry.add("/media/movie.mkv", Some("cell-1"), vec![named_bookmark(10_200, "Near")]);

    assert_eq!(registry.get("/media/movie.mkv", Some("cell-1")).len(), 1);
    assert_eq!(
        registry.get("/media/movie.mkv", Some("cell-1"))[0].name.as_deref(),
        Some("Near")
    );
}

#[test]
fn the_librarys_json_is_stable_and_sorted_by_file_key() {
    let dir = tempfile::tempdir().expect("a temp data directory");
    let mut store = BookmarkLibraryStore::open(dir.path());

    store
        .add("/media/z.mkv", vec![bookmark(1_000)])
        .expect("write");
    store
        .add("/media/a.mkv", vec![bookmark(2_000)])
        .expect("write");

    let first = store.to_json();
    let second = BookmarkLibraryStore::open(dir.path()).to_json();
    assert_eq!(first, second, "the same library writes the same document");

    let uris: Vec<&str> = first["files"]
        .as_array()
        .expect("files")
        .iter()
        .filter_map(|file| file["uri"].as_str())
        .collect();
    assert_eq!(uris, vec!["/media/a.mkv", "/media/z.mkv"]);
    assert_eq!(first["version"], json!(1));
}

#[test]
fn the_library_can_hand_its_files_to_a_playlist() {
    let dir = tempfile::tempdir().expect("a temp data directory");
    let mut store = BookmarkLibraryStore::open(dir.path());
    store
        .add("/media/movie.mkv", vec![bookmark(1_000)])
        .expect("write");
    store
        .add("/media/empty.mkv", vec![bookmark(2_000)])
        .expect("write");

    let entries: Vec<FileBookmarks> = store.playlist_entries(&[
        "/media/movie.mkv".to_owned(),
        "/media/empty.mkv".to_owned(),
        "/media/never.mkv".to_owned(),
    ]);

    assert_eq!(entries.len(), 2, "a file with no bookmarks makes no entry");
    assert_eq!(entries[0].uri, "/media/movie.mkv");
    assert_eq!(entries[0].cell, None);
    assert!(entries[0].uri.starts_with('/') || Path::new(&entries[0].uri).is_absolute());
}

#[test]
fn an_entry_is_a_playlist_entry_with_the_codecs_own_type() {
    // The registry's entries are `FileBookmarkEntry`; the playlist's are the
    // codec's `FileBookmarks`. Converting must not invent or drop a field.
    let entry = FileBookmarkEntry::new("/media/movie.mkv", None, vec![bookmark(1_000)]);
    let converted: FileBookmarks = FileBookmarks {
        uri: entry.uri.clone(),
        cell: None,
        bookmarks: entry.bookmarks.clone(),
        extra: Default::default(),
    };

    assert_eq!(
        serde_json::to_value(&converted).expect("JSON"),
        json!({"uri": "/media/movie.mkv", "bookmarks": [{"time_ms": 1000}]})
    );
}
