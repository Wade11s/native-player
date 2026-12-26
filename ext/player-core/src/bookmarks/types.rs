//! The bookmark, chapter and seek-mark data (P2.5, issue #20).
//!
//! The shapes are upstream's, so a `.gpls`, a playlist's `bookmarks_shared`
//! flag and the seek bar all speak the same vocabulary
//! (`vzhd1701/gridplayer` commit `0d395209d6a59a98c64019ab0fbe92d147602f83`,
//! GPL-3.0-or-later):
//!
//! - [`Bookmark`] is the **playlist codec's** own type
//!   (`gridplayer/models/bookmark.py`: `time_ms`, `name`, `color`), reused here
//!   so nothing this feature writes can carry a key upstream's Pydantic model
//!   would not read back. Its `time_ms` is the identity *within one file's
//!   list* (`in_order` keeps one per place), never a persisted id: a bookmark
//!   dict in a `.gpls` holds exactly these three fields and no more.
//! - [`Chapter`] is `gridplayer/models/chapter.py` (`start_ms`, `name`).
//! - [`SeekMark`] is `gridplayer/models/seek_mark.py`: a place or a stretch on
//!   the bar, with the kind saying which. It is **not** an `OverlayMark`
//!   (`gridplayer/params/static.py`), which is a status badge drawn over the
//!   picture — see `docs/decisions/0020-bookmarks-chapters-marks.md`.

use serde::{Deserialize, Serialize};

pub use crate::playlist::Bookmark;

/// One chapter of a file, as mpv lists it and upstream keeps it
/// (`gridplayer/models/chapter.py`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Chapter {
    /// Where it starts, in milliseconds.
    pub start_ms: i64,
    /// What it is called; `None` for a chapter with no name of its own.
    pub name: Option<String>,
}

impl Chapter {
    /// A chapter at `start_ms`, unnamed.
    pub fn at(start_ms: i64) -> Self {
        Self {
            start_ms,
            name: None,
        }
    }

    /// A chapter at `start_ms` with a name.
    pub fn named(start_ms: i64, name: impl Into<String>) -> Self {
        Self {
            start_ms,
            name: Some(name.into()),
        }
    }
}

/// What a [`SeekMark`] is (`gridplayer/models/seek_mark.py` `SeekMarkKind`).
///
/// The names are the enum's own (`SCREAMING_SNAKE_CASE`), so a JSON round trip
/// and the oracle fixtures use the same strings Python does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SeekMarkKind {
    /// The start of a chapter, which runs until the next one starts.
    Chapter,
    /// A stretch with an end of its own, drawn in a colour of its own.
    Segment,
    /// A single place picked out as the one worth seeing.
    Highlight,
    /// A place the viewer marked, to come back to.
    Bookmark,
}

/// One place or stretch worth marking on the seek bar
/// (`gridplayer/models/seek_mark.py` `SeekMark`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeekMark {
    /// Where it starts.
    pub time_ms: i64,
    /// What the bar names it by.
    pub label: String,
    /// What it is.
    pub kind: SeekMarkKind,
    /// Where a segment ends; `None` for a mark that is a place.
    #[serde(default)]
    pub end_ms: Option<i64>,
    /// What it is drawn in, `None` for the bar's own colours, or a bookmark's
    /// colour.
    #[serde(default)]
    pub color: Option<String>,
}

impl SeekMark {
    /// A chapter starting here, running to the next one.
    pub fn chapter(time_ms: i64, label: impl Into<String>) -> Self {
        Self {
            time_ms,
            label: label.into(),
            kind: SeekMarkKind::Chapter,
            end_ms: None,
            color: None,
        }
    }

    /// A place the viewer marked, in its own colour.
    pub fn bookmark(time_ms: i64, label: impl Into<String>, color: Option<String>) -> Self {
        Self {
            time_ms,
            label: label.into(),
            kind: SeekMarkKind::Bookmark,
            end_ms: None,
            color,
        }
    }

    /// A stretch `[time_ms, end_ms)` drawn in `color`.
    pub fn segment(
        time_ms: i64,
        end_ms: i64,
        label: impl Into<String>,
        color: Option<String>,
    ) -> Self {
        Self {
            time_ms,
            label: label.into(),
            kind: SeekMarkKind::Segment,
            end_ms: Some(end_ms),
            color,
        }
    }

    /// A single place picked out as worth seeing.
    pub fn highlight(time_ms: i64, label: impl Into<String>) -> Self {
        Self {
            time_ms,
            label: label.into(),
            kind: SeekMarkKind::Highlight,
            end_ms: None,
            color: None,
        }
    }
}

/// One file's bookmarks as this build's pure rules see them: the identity
/// upstream's `FileBookmarks` has (`uri`, `cell`) over [`Bookmark`]s, without a
/// Pydantic or Qt type in the way.
///
/// `cell` is this app's cell id (an opaque string such as `cell-a`), **not** the
/// UUID upstream's `.gpls` stores: see
/// [`crate::bookmarks::registry::BookmarksRegistry`] for how a non-UUID cell id
/// is written as a shared entry rather than an invalid one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileBookmarkEntry {
    /// The file or link, spelled as it was first seen for this entry.
    pub uri: String,
    /// The cell whose own bookmarks these are; `None` for the file's shared
    /// ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell: Option<String>,
    /// The marks, first to last, one to a place.
    pub bookmarks: Vec<Bookmark>,
}

impl FileBookmarkEntry {
    /// An entry with `bookmarks`, normalized (`in_order`).
    pub fn new(uri: impl Into<String>, cell: Option<String>, bookmarks: Vec<Bookmark>) -> Self {
        Self {
            uri: uri.into(),
            cell,
            bookmarks: crate::playlist::FileBookmarks::normalize_bookmarks(bookmarks),
        }
    }

    /// The file's display name: what a menu or the manager lists it by
    /// (upstream `file_name`, `player/managers/bookmarks.py:41`).
    pub fn file_name(&self) -> String {
        file_name(&self.uri)
    }
}

/// The name a path is listed by: its last component, or the URI itself for
/// something that is no path (upstream `file_name`,
/// `gridplayer/player/managers/bookmarks.py:41`).
pub fn file_name(uri: &str) -> String {
    if !looks_like_local_path(uri) {
        return uri.to_owned();
    }

    match uri.rsplit('/').find(|part| !part.is_empty()) {
        Some(part) => part.to_owned(),
        None => uri.to_owned(),
    }
}

/// Whether a URI is a local path rather than a link (upstream's `Path | str`
/// split).
///
/// NativePlayer opens local files and folders only (SPEC §1), so a scheme this
/// build does not open (`http:`, `rtsp:`) is the only thing treated as a link.
pub fn looks_like_local_path(uri: &str) -> bool {
    const SCHEMES: [&str; 8] = [
        "http://", "https://", "rtsp://", "rtmp://", "srt://", "udp://", "ftp://", "youtube:",
    ];

    !SCHEMES.iter().any(|scheme| {
        uri.get(..scheme.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(scheme))
    })
}

/// A bookmark at `time_ms`, unnamed, in the bookmarks' own colour.
pub fn bookmark(time_ms: i64) -> Bookmark {
    Bookmark {
        time_ms,
        name: None,
        color: None,
        extra: Default::default(),
    }
}

/// A bookmark at `time_ms` with a name.
pub fn named_bookmark(time_ms: i64, name: impl Into<String>) -> Bookmark {
    Bookmark {
        time_ms,
        name: Some(name.into()),
        color: None,
        extra: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_listed_by_its_last_path_component() {
        assert_eq!(file_name("/tmp/clips/Movie.mkv"), "Movie.mkv");
        assert_eq!(file_name("/tmp/clips/"), "clips");
        assert_eq!(file_name("clip.mp4"), "clip.mp4");
        assert_eq!(
            file_name("https://example.com/watch?v=1"),
            "https://example.com/watch?v=1"
        );
    }

    #[test]
    fn only_the_supported_schemes_are_links_not_paths() {
        assert!(looks_like_local_path("/tmp/a.mkv"));
        assert!(looks_like_local_path("clips/a.mkv"));
        assert!(!looks_like_local_path("https://example.com/a.mkv"));
        assert!(!looks_like_local_path("HTTP://example.com/a.mkv"));
    }

    #[test]
    fn a_seek_mark_keeps_upstreams_field_names_and_order() {
        let mark = SeekMark::segment(0, 12_000, "Sponsor", Some("#ff0000".to_owned()));
        let json = serde_json::to_value(&mark).expect("a mark is JSON");
        assert_eq!(
            json,
            serde_json::json!({
                "time_ms": 0,
                "label": "Sponsor",
                "kind": "SEGMENT",
                "end_ms": 12000,
                "color": "#ff0000",
            })
        );

        let chapter = SeekMark::chapter(10_000, "Intro");
        assert_eq!(
            serde_json::to_value(&chapter).expect("a mark is JSON")["kind"],
            serde_json::json!("CHAPTER")
        );
    }

    #[test]
    fn a_chapter_round_trips_with_the_playlist_codecs_names() {
        let chapter = Chapter::named(10_000, "Intro");
        assert_eq!(
            serde_json::to_value(&chapter).expect("a chapter is JSON"),
            serde_json::json!({"start_ms": 10000, "name": "Intro"})
        );
        assert_eq!(
            serde_json::to_value(Chapter::at(0)).expect("a chapter is JSON"),
            serde_json::json!({"start_ms": 0, "name": null})
        );
    }
}
