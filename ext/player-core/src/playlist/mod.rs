//! The `.gpls` playlist codec: pure Rust, no Qt, no mpv, fully testable.
//!
//! GridPlayer's playlists are JSON v1 (`{"format": "gridplayer-playlist",
//! "version": 1, …}`) or the older `#GRIDPLAYER` text format. This module reads
//! both with upstream's exact field names, defaults, migrations and path rules,
//! and writes only JSON v1 — see `docs/SPEC.md` §6 and the golden oracle
//! fixtures under `tests/fixtures/gpls/`, generated from real upstream Pydantic
//! code (commit `0d39520`).
//!
//! # Entry points
//!
//! - [`parse_playlist_text`] — parse `.gpls` text with a `base_dir` (the parent
//!   directory of the file, for relative paths).
//! - [`read_playlist`] — read a file (UTF-8 with an optional BOM).
//! - [`write_playlist`] — write a file atomically (temp file + rename).
//! - [`PlaylistDocument`] — the parsed playlist plus what did not load, so a
//!   save never loses anything.
//!
//! # Two dump flavours, on purpose
//!
//! - [`Playlist::dumps`] is **upstream-exact**: the same value
//!   `Playlist.dumps()` produces, which is what the oracle fixtures assert
//!   against. Entries upstream drops (a missing local file) are absent.
//! - [`PlaylistDocument::dumps`] is **the safe superset** the app saves: the
//!   same document with the dropped entries appended, so opening a playlist
//!   while an external drive is unplugged and saving it does not silently
//!   delete those videos (SPEC §6.7). GridPlayer re-reads such a file happily;
//!   the entries it had dropped are simply back in it.
//!
//! # Non-local entries
//!
//! `.gpls` files may hold `http(s)://`/`rtsp://` entries. They parse into the
//! file model exactly as upstream parses them (a string `uri`, no filesystem
//! check) and are reported in [`PlaylistLoadReport::skipped_non_local`]; the
//! local-only player never feeds them to mpv — see
//! [`PlaylistDocument::local_playback_plan`]. They are written back unchanged,
//! in their original order, so a save never destroys a user's streaming
//! entries.
//!
//! # Unknown fields
//!
//! Upstream silently drops keys it does not know (Pydantic `extra="ignore"`).
//! Everything model-shaped here keeps them in a flattened `extra` map, so a file
//! from a newer GridPlayer survives open → save. That is the documented
//! superset of SPEC §6.7, and the oracle tests strip those keys when comparing
//! against upstream's own output.

pub mod codec;
pub mod color;
pub mod defaults;
pub mod enums;
pub mod error;
pub mod json;
pub mod legacy;
pub mod migrate;
pub mod model;
pub mod uri;

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::Value;

pub use codec::{PlaylistCodec, PlaylistInspection};
pub use defaults::Defaults;
pub use error::{PlaylistError, PlaylistResult};
pub use json::{FORMAT_ID, FORMAT_VERSION};
pub use model::{
    AudioEffects, AudioSelection, Bookmark, FileBookmarks, GridCell, GridState, GridTile,
    ListSource, MediaList, Playlist, PlaylistSettings, PlaylistVideoDefaults, ResolvedGridState,
    SaveFlag, SubtitleSelection, Video, VideoCrop, VideoPicture, VideoShift, WindowState,
};
pub use uri::playlist_base_dir;

/// Which format a `.gpls` text is in, decided as upstream's `parse` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaylistFormat {
    /// The JSON v1 envelope, `{"format": "gridplayer-playlist", …}`.
    Json,
    /// The legacy `#GRIDPLAYER` line format.
    Legacy,
}

impl PlaylistFormat {
    /// The name the UI and the JSON summary use.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Legacy => "legacy",
        }
    }
}

/// Which format `text` is in: upstream `parse` branches on the first non-blank
/// character being `{`, after stripping a leading BOM.
pub fn detect_format(text: &str) -> PlaylistFormat {
    if text
        .trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with('{')
    {
        PlaylistFormat::Json
    } else {
        PlaylistFormat::Legacy
    }
}

/// One entry a file holds that could not be read, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedEntry {
    /// The entry's position in the file's `videos` array (legacy text: its
    /// position among the path lines). `None` for a whole section that was left
    /// out — a `lists` or `bookmarks` array that is no array.
    pub index: Option<usize>,
    /// A human-readable reason, for logs — not for users.
    pub reason: String,
}

/// What happened while loading a playlist, for a non-blocking notice.
///
/// `loaded_count` counts what went into the file model, which for a mixed
/// playlist includes non-local entries: they are part of the file (and of a
/// save) even though this local-only player will not open them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlaylistLoadReport {
    /// How many videos loaded into the playlist.
    pub loaded_count: usize,
    /// Entries skipped as malformed or out of range, and why.
    pub skipped_invalid: Vec<SkippedEntry>,
    /// Lists that could not be read, with why: they are left out rather than
    /// failing the playlist, since the cells play their files the same without
    /// them.
    pub skipped_lists: Vec<String>,
    /// Local files that are not there, so they did not load.
    pub skipped_missing_local: Vec<String>,
    /// Network/streaming entries: loaded into the file, never played here.
    pub skipped_non_local: Vec<String>,
}

impl PlaylistLoadReport {
    /// Whether anything was left out or deferred, so the UI should say so.
    pub fn has_notices(&self) -> bool {
        !self.skipped_invalid.is_empty()
            || !self.skipped_missing_local.is_empty()
            || !self.skipped_non_local.is_empty()
            || !self.skipped_lists.is_empty()
    }

    /// The sentence a Toast can show, or `None` when there is nothing to say.
    ///
    /// NativePlayer is local-only, so a streaming entry is worth naming: the
    /// user's playlist still holds it, it just will not play here.
    pub fn notice(&self) -> Option<String> {
        if !self.has_notices() {
            return None;
        }

        let mut parts = Vec::new();

        if !self.skipped_non_local.is_empty() {
            parts.push(format!(
                "{} network/streaming {} skipped — local playback only",
                self.skipped_non_local.len(),
                plural(self.skipped_non_local.len(), "entry was", "entries were"),
            ));
        }

        if !self.skipped_missing_local.is_empty() {
            parts.push(format!(
                "{} missing local {} skipped (kept in the playlist file)",
                self.skipped_missing_local.len(),
                plural(self.skipped_missing_local.len(), "file was", "files were"),
            ));
        }

        let unreadable = self.skipped_invalid.len() + self.skipped_lists.len();

        if unreadable > 0 {
            parts.push(format!(
                "{unreadable} unreadable {} skipped",
                plural(unreadable, "entry was", "entries were"),
            ));
        }

        Some(parts.join("; "))
    }
}

/// `"file was"`/`"files were"`, without an English pluralisation dependency.
fn plural<'a>(count: usize, one: &'a str, many: &'a str) -> &'a str {
    if count == 1 { one } else { many }
}

/// The videos a local-only player should open, and the ones it should not.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LocalPlaybackPlan {
    /// Local files that are there: what goes into playback cells, in file order.
    pub playable: Vec<Video>,
    /// Local files that are **not** there, kept because the cell plays a list
    /// and can go on along it (upstream's `_video_on_its_list`). A cell given one
    /// shows it as missing rather than retrying an open that will fail.
    pub missing_local: Vec<Video>,
    /// Network/streaming entries, kept in the file but never opened here.
    pub non_local: Vec<Video>,
}

/// A loaded playlist: the file model plus everything that did not load.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaylistDocument {
    /// The playlist as the file has it.
    pub playlist: Playlist,
    /// What loaded and what did not.
    pub report: PlaylistLoadReport,
    /// Raw JSON of the entries dropped for a missing local file, so
    /// [`PlaylistDocument::dumps`] can put them back.
    pub skipped_missing_local_raw: Vec<Value>,
    /// Where the playlist was read from, if it came from a file: the default
    /// `base_dir` for saving it again.
    pub base_dir: Option<PathBuf>,
    /// The global settings the file was parsed with.
    pub defaults: Defaults,
}

impl PlaylistDocument {
    /// Parse `.gpls` text with the factory default settings.
    ///
    /// `base_dir` is the parent directory of the playlist file (see
    /// [`playlist_base_dir`]); `None` resolves relative paths against the
    /// process working directory, as upstream does when it has no file.
    pub fn parse_text(text: &str, base_dir: Option<&Path>) -> PlaylistResult<Self> {
        Self::parse_text_with(text, base_dir, Defaults::global().clone())
    }

    /// Parse `.gpls` text with app-level global setting overrides (`#15`'s
    /// settings store passes the user's current global values here).
    pub fn parse_text_with(
        text: &str,
        base_dir: Option<&Path>,
        defaults: Defaults,
    ) -> PlaylistResult<Self> {
        // Upstream `parse`: `text.lstrip("\ufeff")`, then `lstrip()` to decide
        // the format. A BOM may appear more than once in a damaged file, so this
        // strips it repeatedly (a superset: upstream strips one).
        let text = text.trim_start_matches('\u{feff}');
        let stripped = text.trim_start();

        let (playlist, entries) = match detect_format(text) {
            PlaylistFormat::Json => json::parse_json(stripped, base_dir, &defaults)?,
            PlaylistFormat::Legacy => legacy::parse_legacy(text, base_dir, &defaults)?,
        };

        let report = PlaylistLoadReport {
            loaded_count: playlist.videos.len(),
            skipped_invalid: entries
                .skipped_invalid
                .into_iter()
                .map(|(index, reason)| SkippedEntry { index, reason })
                .collect(),
            skipped_missing_local: entries.skipped_missing_local,
            skipped_non_local: entries.skipped_non_local,
            skipped_lists: entries.skipped_lists,
        };

        Ok(Self {
            playlist,
            report,
            skipped_missing_local_raw: entries.skipped_missing_local_raw,
            base_dir: base_dir.map(Path::to_path_buf),
            defaults,
        })
    }

    /// Read a `.gpls` file: UTF-8 with an optional BOM, as upstream reads it.
    pub fn read(path: &Path) -> PlaylistResult<Self> {
        let bytes = std::fs::read(path).map_err(|error| PlaylistError::Io {
            operation: "read",
            path: path.to_path_buf(),
            message: error.to_string(),
        })?;

        let text = String::from_utf8(bytes).map_err(|error| PlaylistError::Io {
            operation: "read",
            path: path.to_path_buf(),
            message: format!("not UTF-8: {error}"),
        })?;

        Self::parse_text(&text, Some(&playlist_base_dir(path)))
    }

    /// The playlist's `settings`-derived overrides for new videos and for this
    /// session (`#15` installs them into the settings store).
    pub fn playlist_overrides(&self) -> BTreeMap<String, Value> {
        self.playlist.playlist_overrides()
    }

    /// Whether a save flag is in effect: the playlist's own value, else the
    /// global default.
    pub fn effective_flag(&self, flag: SaveFlag) -> bool {
        self.playlist.effective_flag(flag, &self.defaults)
    }

    /// The playlist as the file writes it, upstream-exact (no re-appended
    /// dropped entries).
    pub fn to_upstream_value(&self, base_dir: Option<&Path>) -> Value {
        json::playlist_to_value(&self.playlist, base_dir, &self.defaults)
    }

    /// `Playlist.dumps()` equivalent: upstream-exact pretty JSON text.
    pub fn upstream_dumps(&self, base_dir: Option<&Path>) -> String {
        json::pretty(&self.to_upstream_value(base_dir))
    }

    /// The playlist as the app saves it: upstream's document plus the entries
    /// that were dropped for a missing local file, appended after the loaded
    /// ones in their original order (SPEC §6.7's no-data-loss rule).
    pub fn to_value(&self, base_dir: Option<&Path>) -> Value {
        let mut value = self.to_upstream_value(base_dir);

        if self.skipped_missing_local_raw.is_empty() {
            return value;
        }

        let relative = base_dir.is_some()
            && self
                .playlist
                .effective_flag(SaveFlag::PathsRelative, &self.defaults);

        let mut videos = value
            .get("videos")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        for raw in &self.skipped_missing_local_raw {
            videos.push(rewrite_raw_entry(raw, relative, base_dir));
        }

        if let Some(doc) = value.as_object_mut() {
            doc.insert("videos".to_owned(), Value::Array(videos));
        }

        value
    }

    /// The document as pretty JSON text: what [`write_playlist`] writes.
    pub fn dumps(&self, base_dir: Option<&Path>) -> String {
        json::pretty(&self.to_value(base_dir))
    }

    /// Save to `path`, computing relative paths against **that file's**
    /// directory (Save As semantics: never the directory it was opened from).
    pub fn save(&self, path: &Path) -> PlaylistResult<()> {
        write_text_atomically(path, &self.dumps(Some(&playlist_base_dir(path))))
    }

    /// Split the loaded videos into what this local-only player opens and the
    /// network entries it leaves alone.
    pub fn local_playback_plan(&self) -> LocalPlaybackPlan {
        let mut plan = LocalPlaybackPlan::default();

        for video in &self.playlist.videos {
            if !video.is_local_file() {
                plan.non_local.push(video.clone());
            } else if video.is_playable_locally() {
                plan.playable.push(video.clone());
            } else {
                plan.missing_local.push(video.clone());
            }
        }

        plan
    }
}

/// Rewrite a preserved raw entry's paths the way a save writes them, so a
/// re-appended entry points at the same file from the new location.
fn rewrite_raw_entry(raw: &Value, relative: bool, base_dir: Option<&Path>) -> Value {
    let Value::Object(entry) = raw else {
        return raw.clone();
    };

    let mut entry = entry.clone();

    for key in ["uri", "dir_root"] {
        if let Some(text) = entry.get(key).and_then(Value::as_str) {
            let dumped = uri::dump_uri(text, relative, base_dir);
            entry.insert(key.to_owned(), Value::from(dumped));
        }
    }

    for key in ["external_audio", "external_subtitles"] {
        if let Some(Value::Array(files)) = entry.get(key).cloned() {
            let dumped: Vec<Value> = files
                .iter()
                .map(|file| match file.as_str() {
                    Some(text) => Value::from(uri::dump_uri(text, relative, base_dir)),
                    None => file.clone(),
                })
                .collect();
            entry.insert(key.to_owned(), Value::Array(dumped));
        }
    }

    Value::Object(entry)
}

/// Parse `.gpls` text: JSON v1, or legacy `#GRIDPLAYER` text.
pub fn parse_playlist_text(
    text: &str,
    base_dir: Option<&Path>,
) -> PlaylistResult<PlaylistDocument> {
    PlaylistDocument::parse_text(text, base_dir)
}

/// Read and parse a `.gpls` file.
pub fn read_playlist(path: &Path) -> PlaylistResult<PlaylistDocument> {
    PlaylistDocument::read(path)
}

/// Save a playlist to `path`, atomically.
pub fn write_playlist(path: &Path, document: &PlaylistDocument) -> PlaylistResult<()> {
    document.save(path)
}

/// Serialize a document to the text that would be saved as `base_dir`'s
/// playlist.
pub fn serialize_playlist(document: &PlaylistDocument, base_dir: Option<&Path>) -> String {
    document.dumps(base_dir)
}

/// Write `contents` to `path` through a temporary file in the same directory,
/// then rename it over the destination.
///
/// A rename within one directory is atomic, so a crash mid-write can never
/// leave a half-written playlist where a whole one was: either the old file is
/// still there or the new one is (SPEC §6.1).
pub fn write_text_atomically(path: &Path, contents: &str) -> PlaylistResult<()> {
    let directory = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "playlist.gpls".to_owned());
    let temporary = directory.join(format!(".{file_name}.tmp-{}", std::process::id()));

    let io_error = |operation: &'static str, message: String| PlaylistError::Io {
        operation,
        path: path.to_path_buf(),
        message,
    };

    let write = || -> std::io::Result<()> {
        let mut file = std::fs::File::create(&temporary)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&temporary, path)
    };

    match write() {
        Ok(()) => Ok(()),
        Err(error) => {
            // Best effort: never leave a stray temporary file behind.
            let _ = std::fs::remove_file(&temporary);
            Err(io_error("write", error.to_string()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str = r#"{"format": "gridplayer-playlist"}"#;

    #[test]
    fn a_minimal_playlist_round_trips_as_upstream_writes_it() {
        let document = parse_playlist_text(MINIMAL, None).expect("minimal playlist parses");

        assert_eq!(document.report.loaded_count, 0);
        assert_eq!(
            document.dumps(None),
            "{\n  \"format\": \"gridplayer-playlist\",\n  \"version\": 1\n}\n",
            "an empty playlist has no settings key at all (oracle case \
             minimal_format_only)",
        );
    }

    #[test]
    fn unreadable_playlists_report_the_upstream_error() {
        for text in [
            "",
            "this is not a playlist at all",
            "[1, 2, 3]",
            r#"{"format": "other-format", "version": 1}"#,
            r#"{"format": "gridplayer-playlist", "version": 0}"#,
            r#"{"format": "gridplayer-playlist", "version": true}"#,
            r#"{"format": "gridplayer-playlist", "settings": []}"#,
        ] {
            let error = parse_playlist_text(text, None).expect_err(text);
            assert_eq!(
                error.to_string(),
                "Playlist format is not valid",
                "{text} must be the canonical invalid-playlist error",
            );
        }
    }

    #[test]
    fn an_explicitly_null_section_is_an_absent_one() {
        // `doc.get("settings")` is None for an explicit JSON null, and so is
        // `doc.get("videos")`: upstream reads both as "nothing there".
        let text = r#"{"format": "gridplayer-playlist",
            "settings": null,
            "videos": null,
            "bookmarks": null,
            "lists": null,
            "snapshots": null}"#;

        let document = parse_playlist_text(text, None).expect("a null section is no error");

        assert_eq!(document.playlist, Playlist::default());
        assert_eq!(document.report.loaded_count, 0);
        assert!(!document.report.has_notices());
    }

    #[test]
    fn a_newer_version_says_so() {
        let error = parse_playlist_text(r#"{"format": "gridplayer-playlist", "version": 2}"#, None)
            .expect_err("version 2 is unsupported");

        assert_eq!(error, PlaylistError::UnsupportedVersion { version: 2 },);
        assert_eq!(
            error.to_string(),
            "Playlist format version 2 is not supported",
        );
    }

    #[test]
    fn a_bom_is_tolerated_on_both_paths() {
        let json = format!("\u{feff}{MINIMAL}");
        assert_eq!(
            parse_playlist_text(&json, None).unwrap().playlist,
            Playlist::default(),
        );

        let legacy = "\u{feff}#GRIDPLAYER\n";
        assert!(parse_playlist_text(legacy, None).is_ok());
    }

    #[test]
    fn saving_is_atomic_and_leaves_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("list.gpls");

        let document = parse_playlist_text(MINIMAL, Some(dir.path())).unwrap();
        write_playlist(&path, &document).expect("saves");

        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            document.dumps(Some(dir.path()))
        );

        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".tmp-"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "no temporary file is left: {leftovers:?}"
        );
    }

    #[test]
    fn reading_a_file_uses_its_own_directory_as_the_base() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("media");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("clip.mp4"), b"fixture").unwrap();
        std::fs::write(nested.join("a.mkv"), b"fixture").unwrap();

        let playlist = nested.join("list.gpls");
        std::fs::write(
            &playlist,
            r#"{"format": "gridplayer-playlist", "videos": [{"uri": "a.mkv"}]}"#,
        )
        .unwrap();

        let document = read_playlist(&playlist).expect("reads");
        assert_eq!(
            document.playlist.videos.len(),
            1,
            "a.mkv is beside the playlist"
        );
        assert_eq!(
            document.playlist.videos[0].uri,
            nested.join("a.mkv").to_string_lossy(),
        );
        assert_eq!(document.base_dir.as_deref(), Some(nested.as_path()));
    }

    #[test]
    fn a_missing_file_is_reported_said_and_kept_on_save() {
        let dir = tempfile::tempdir().unwrap();
        let here = dir.path().join("here.mp4");
        std::fs::write(&here, b"fixture").unwrap();
        let gone = dir.path().join("unplugged.mp4");
        let gone_uri = gone.to_string_lossy().into_owned();

        let text = format!(
            r#"{{"format": "gridplayer-playlist",
                "settings": {{"save_paths_relative": true}},
                "videos": [{{"uri": "{gone_uri}"}}, {{"uri": "here.mp4"}}]}}"#,
        );

        let document = parse_playlist_text(&text, Some(dir.path())).expect("parses");

        assert_eq!(
            document.playlist.videos.len(),
            1,
            "only the file that is there"
        );
        assert_eq!(
            document.report.skipped_missing_local,
            vec![gone_uri.clone()]
        );
        assert_eq!(document.report.loaded_count, 1);
        assert!(
            document
                .report
                .notice()
                .unwrap()
                .contains("1 missing local file was skipped"),
            "the notice names what happened: {:?}",
            document.report.notice(),
        );

        // The safe save keeps the entry, so the drive coming back finds it.
        let safe = document.to_value(Some(dir.path()));
        let videos = safe["videos"].as_array().unwrap();
        assert_eq!(videos.len(), 2);
        assert_eq!(videos[1]["uri"], Value::from("unplugged.mp4"));

        // The upstream-exact save does not, which is what the oracle compares.
        let exact = document.to_upstream_value(Some(dir.path()));
        assert_eq!(exact["videos"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn an_external_file_entry_that_is_no_path_is_dropped_not_the_video() {
        // A hand-edited file can hold anything in `external_audio`. Upstream
        // stringifies it and then cannot find it; the video staying loadable is
        // the more useful answer.
        let work = tempfile::tempdir().unwrap();
        std::fs::write(work.path().join("a.mp4"), b"fixture").unwrap();
        std::fs::write(work.path().join("dub.mka"), b"fixture").unwrap();

        let text = r#"{"format": "gridplayer-playlist",
            "videos": [{
                "uri": "a.mp4",
                "external_audio": ["dub.mka", 42, null],
                "external_subtitles": [true]
            }]}"#;

        let document = parse_playlist_text(text, Some(work.path())).expect("the playlist loads");

        assert_eq!(document.playlist.videos.len(), 1, "the video still loads");
        assert_eq!(
            document.playlist.videos[0].external_audio,
            vec![work.path().join("dub.mka").to_string_lossy().into_owned()],
            "the real path is kept, the nonsense is dropped",
        );
        assert!(document.playlist.videos[0].external_subtitles.is_empty());
    }

    #[test]
    fn a_list_that_makes_no_sense_is_left_out_not_fatal() {
        // Upstream `_parse_json_lists`: no reason to turn the whole playlist
        // down, since the cells play their files the same without it.
        let work = tempfile::tempdir().unwrap();
        std::fs::write(work.path().join("a.mp4"), b"fixture").unwrap();

        let text = r#"{"format": "gridplayer-playlist",
            "videos": [{"uri": "a.mp4"}],
            "lists": [
                {"id": "not-a-uuid", "name": "broken"},
                {"id": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", "name": "fine"}
            ]}"#;

        let document = parse_playlist_text(text, Some(work.path())).expect("the playlist loads");

        assert_eq!(document.playlist.videos.len(), 1, "the videos still load");
        assert_eq!(
            document.playlist.lists.len(),
            1,
            "the list that makes no sense is left out, the other is kept",
        );
        assert_eq!(document.report.skipped_lists.len(), 1);
        assert!(
            document.report.skipped_lists[0].contains("list 0"),
            "the report says which list: {:?}",
            document.report.skipped_lists,
        );
    }

    #[test]
    fn a_snapshot_index_that_is_no_integer_is_an_invalid_playlist() {
        // Upstream's `snapshots: dict[int, Snapshot]` rejects the whole file.
        let text = r#"{"format": "gridplayer-playlist", "snapshots": {"x": {}}}"#;
        let error = parse_playlist_text(text, None).expect_err("no integer index");

        assert!(error.to_string().contains("not valid"));
    }

    #[test]
    fn non_local_entries_load_but_are_not_in_the_playback_plan() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.mp4"), b"fixture").unwrap();

        let text = r#"{"format": "gridplayer-playlist",
            "settings": {"save_paths_relative": true},
            "videos": [
                {"uri": "a.mp4"},
                {"uri": "https://example.com/live.m3u8"}
            ]}"#;

        let document = parse_playlist_text(text, Some(dir.path())).expect("parses");

        assert_eq!(document.playlist.videos.len(), 2, "both are in the file");
        assert_eq!(
            document.report.skipped_non_local,
            vec!["https://example.com/live.m3u8".to_owned()],
        );

        let plan = document.local_playback_plan();
        assert_eq!(plan.playable.len(), 1);
        assert_eq!(plan.non_local.len(), 1);
        assert_eq!(plan.non_local[0].uri, "https://example.com/live.m3u8");

        // Saving puts the streaming entry back where it was.
        let saved = document.to_value(Some(dir.path()));
        let uris: Vec<&str> = saved["videos"]
            .as_array()
            .unwrap()
            .iter()
            .map(|video| video["uri"].as_str().unwrap())
            .collect();
        assert_eq!(uris, vec!["a.mp4", "https://example.com/live.m3u8"]);
    }

    #[test]
    fn unknown_keys_survive_an_open_and_save() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.mp4"), b"fixture").unwrap();

        let text = r#"{"format": "gridplayer-playlist",
            "settings": {"future_setting": {"nested": [1, 2]}},
            "videos": [{"uri": "a.mp4", "future_video_field": "kept"}]}"#;

        let document = parse_playlist_text(text, Some(dir.path())).expect("parses");
        let saved = document.to_value(Some(dir.path()));

        assert_eq!(
            saved["settings"]["future_setting"],
            serde_json::json!({"nested": [1, 2]}),
            "an unknown settings key is kept, not dropped as upstream drops it",
        );
        assert_eq!(
            saved["videos"][0]["future_video_field"],
            Value::from("kept")
        );
    }

    #[test]
    fn playlist_overrides_expose_what_the_file_stores() {
        let text = r#"{"format": "gridplayer-playlist",
            "settings": {
                "video_defaults": {"rate": 1.5, "muted": true},
                "save_position": true,
                "grid_state": {"mode": "fixed", "rows": 2}
            }}"#;

        let document = parse_playlist_text(text, None).expect("parses");
        let overrides = document.playlist_overrides();

        assert_eq!(overrides["video_defaults/rate"], serde_json::json!(1.5));
        assert_eq!(overrides["video_defaults/muted"], serde_json::json!(true));
        assert_eq!(overrides["playlist/save_position"], serde_json::json!(true));
        assert_eq!(overrides["playlist/grid_mode"], serde_json::json!("fixed"));
        assert_eq!(overrides["playlist/grid_rows"], serde_json::json!(2));
        assert!(
            !overrides.contains_key("playlist/grid_cols"),
            "grid attributes the file did not store are not overridden",
        );
        assert!(
            document.effective_flag(SaveFlag::Position),
            "the playlist's own save_position wins over the global default",
        );
        assert!(
            !document.effective_flag(SaveFlag::State),
            "save_state is not set, so the global default (false) applies",
        );
    }

    #[test]
    fn writing_a_file_that_cannot_be_written_reports_io() {
        let document = parse_playlist_text(MINIMAL, None).unwrap();
        let error = write_playlist(Path::new("/no/such/directory/list.gpls"), &document)
            .expect_err("no such directory");

        assert_eq!(error.code(), "io");
        assert!(error.to_string().contains("write"));
    }
}
