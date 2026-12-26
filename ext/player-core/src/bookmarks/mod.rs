//! Bookmarks, chapters and seek-bar marks (P2.5, issue #20).
//!
//! Everything GridPlayer lets a viewer do with a place in a file, ported from
//! `vzhd1701/gridplayer` commit `0d395209d6a59a98c64019ab0fbe92d147602f83`
//! (GPL-3.0-or-later) and proved against two prebuilt oracles:
//!
//! - `tests/fixtures/seek_bookmark/` — 1,507 cases over the time labels, the
//!   bookmark rules, the seek marks and the loop-bound setters;
//! - `tests/fixtures/chapters/` — 11,259 cases over the ten chapter rules.
//!
//! Layering, bottom up:
//!
//! - [`time_txt`] — the clock labels menus, the manager and a `.gpls`'s
//!   timestamps are written with.
//! - [`rules`] — the bookmark rules: one bookmark to a place, merged lists,
//!   "at", "next", "previous", and the `file_key` a file is known by.
//! - [`chapters`] — the chapter rules and mpv's `chapter-list` reader.
//! - [`seek_marks`] — what the bar draws a time in, and what is near it.
//! - [`types`] — `Chapter`, `SeekMark`/`SeekMarkKind`, and the playlist codec's
//!   own `Bookmark` reused so no `.gpls` key can drift.
//! - [`registry`] — the playlist's bookmarks by file and cell, with upstream's
//!   shared-vs-per-cell rules and the questions asked before changing them.
//! - [`store`] — `<dataDir>/bookmarks.json`, the per-file source that survives
//!   a playlist being closed, written atomically and never destroyed by a read.
//! - [`bridge`] — the `Bookmarks` nshm TSX imports: handles, JSON envelopes,
//!   the confirmation query kept apart from the change, and the chapter read.
//!
//! **Two distinctions the feature turns on**, both argued in ADR `0020`:
//! a bookmark's identity within a file is its `time_ms` (never its label, which
//! two may share), and a seek-bar `SeekMark` is not an `OverlayMark` (the badge
//! drawn over the picture).

pub mod bridge;
pub mod chapters;
pub mod registry;
pub mod rules;
pub mod seek_marks;
pub mod store;
pub mod time_txt;
pub mod types;

pub use bridge::Bookmarks;
pub use chapters::{
    chapter_index_at, chapter_marks, chapter_name, chapter_span, chapter_stops, clean_chapters,
    clean_name, is_site_length_playing, is_span_reachable, next_stop,
    parse_chapter_list_json, previous_stop, span_at, ChapterError, ChapterListError, CHAPTER_RESTART_MS,
    CHAPTER_TOLERANCE_MS, SITE_LENGTH_SLACK_MS, SITE_LENGTH_SLACK_RATIO,
};
pub use registry::{
    BookmarksRegistry, CellFile, MergeFileRow, RegistryEffect, ShareKind, SharePrompt,
    MERGE_FILES_LISTED,
};
pub use rules::{
    bookmark_at, bookmark_color, bookmark_on, bookmarks_txt, default_bookmark_name, file_key,
    in_order, is_bookmarked, is_in_stretch, is_timestamp_bookmarked, merged, new_in_txt,
    next_bookmark_index, next_bookmark_round, parse_bookmarks_txt, posix_normpath,
    previous_bookmark_index, with_bookmark, BOOKMARK_AHEAD_MS, BOOKMARK_AT_MS, BOOKMARK_BACK_MS,
    BOOKMARK_SAME_MS,
};
pub use seek_marks::{chapter_at, segments_at};
pub use store::{BookmarkLibraryStore, BookmarkStoreError, LibraryFile, BOOKMARKS_FILE, LIBRARY_VERSION};
pub use time_txt::{
    get_time_txt, is_short_video, ms_time_txt, offset_txt, parse_offset_txt, parse_time_txt,
    tenths_time_txt, timed_title, timestamp_txt, DAY_SECONDS, HOUR_SECONDS, SHORT_VIDEO_MS,
};
pub use types::{
    bookmark, file_name, looks_like_local_path, named_bookmark, Bookmark, Chapter,
    FileBookmarkEntry, SeekMark, SeekMarkKind,
};
