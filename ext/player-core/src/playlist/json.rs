//! Reading and writing the JSON v1 `.gpls` envelope.
//!
//! The rules are upstream `models/playlist.py`: `Playlist.parse`,
//! `_parse_json`, `_parse_json_videos`, `_parse_json_lists`,
//! `_parse_json_bookmarks`, `dumps`, `_params_data`, `_grid_state_data`,
//! `_video_data` and the `_dump_*`/`_resolve_*` path helpers. Where this
//! module deliberately does more than upstream it says so, and the extra
//! behaviour is a superset that GridPlayer can still read (SPEC §6.7).
//!
//! What a file's videos carry over, in order (both parse paths):
//!
//! 1. paths resolved against the playlist's `base_dir` (`parse_uri`);
//! 2. legacy keys migrated ([`super::migrate`]);
//! 3. omitted fields filled from the **global** defaults table
//!    ([`super::defaults`]) — not from the playlist's own `video_defaults`,
//!    which is what upstream's timing says (SPEC §6.4);
//! 4. deserialized, then normalized and range-checked like upstream's field
//!    validators.
//!
//! A video that fails at any of those steps is skipped — upstream logs and
//! continues — and lands in the load report.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Map, Value};

use super::defaults::Defaults;
use super::error::{PlaylistError, PlaylistResult};
use super::migrate;
use super::model::{
    AudioEffects, AudioSelection, Bookmark, FileBookmarks, GridState, ListItem, MediaList,
    Playlist, PlaylistSettings, SaveFlag, SubtitleSelection, VIDEO_FIELD_SESSION_KEYS, Video,
};
use super::uri::{dump_uri, is_existing_file, is_url, parse_uri};

/// `FORMAT_ID` upstream writes and demands.
pub const FORMAT_ID: &str = "gridplayer-playlist";

/// `FORMAT_VERSION` upstream writes and this build reads.
pub const FORMAT_VERSION: i64 = 1;

/// Why one video entry did not load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoSkip {
    /// The entry is malformed or holds a value upstream rejects.
    Invalid(String),
    /// The entry names a local file that is not there and is not on a list.
    MissingLocal(String),
}

/// What parsing the videos, lists and bookmarks produced, alongside the
/// playlist.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParsedEntries {
    /// Entries that failed, in file order: `(index, reason)`. A `None` index is
    /// a whole section that could not be read (a `lists` array that is no
    /// array), which is not a reason to fail the playlist.
    pub skipped_invalid: Vec<(Option<usize>, String)>,
    /// Lists that could not be read, with why.
    pub skipped_lists: Vec<String>,
    /// Missing local files that were dropped, with their resolved uri.
    pub skipped_missing_local: Vec<String>,
    /// The raw JSON of those dropped entries, for a save that keeps them.
    pub skipped_missing_local_raw: Vec<Value>,
    /// Non-local entries that loaded into the file model but that this
    /// local-only player will not play.
    pub skipped_non_local: Vec<String>,
}

/// Parse a JSON v1 `.gpls`.
///
/// `text` must already have had its BOM and leading whitespace handled by the
/// caller ([`super::parse_playlist_text`] does, as upstream's `parse` does).
pub fn parse_json(
    text: &str,
    base_dir: Option<&Path>,
    defaults: &Defaults,
) -> PlaylistResult<(Playlist, ParsedEntries)> {
    let doc: Value = serde_json::from_str(text)
        .map_err(|error| PlaylistError::invalid(format!("JSON: {error}")))?;

    let Value::Object(doc) = doc else {
        return Err(PlaylistError::invalid("the playlist is no JSON object"));
    };

    if doc.get("format").and_then(Value::as_str) != Some(FORMAT_ID) {
        return Err(PlaylistError::invalid("missing or unknown \"format\""));
    }

    check_version(doc.get("version"))?;

    // `settings` may be absent, or explicitly null (upstream `doc.get` returns
    // None for both), and then it is an empty object.
    let mut payload = match doc.get("settings") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(map)) => map.clone(),
        Some(_) => return Err(PlaylistError::invalid("\"settings\" is no object")),
    };

    // Upstream pops these out of `settings` and takes them from the top level
    // only, so a copy inside `settings` is never read (`_parse_json`).
    payload.remove("videos");
    payload.remove("snapshots");
    payload.remove("bookmarks");
    payload.remove("lists");

    for key in ["videos", "snapshots", "bookmarks", "lists"] {
        if let Some(value) = doc.get(key) {
            payload.insert(key.to_owned(), value.clone());
        }
    }

    parse_payload(payload, base_dir, defaults)
}

/// Parse a playlist payload: the `settings` object plus whatever top-level
/// `videos`/`lists`/`bookmarks`/`snapshots` it carries.
///
/// Shared by the JSON envelope and the `#P:` line of a legacy text playlist,
/// which upstream validates as a `Playlist` too.
pub fn parse_payload(
    mut payload: Map<String, Value>,
    base_dir: Option<&Path>,
    defaults: &Defaults,
) -> PlaylistResult<(Playlist, ParsedEntries)> {
    let mut entries = ParsedEntries::default();

    let lists = parse_lists(payload.get("lists"), base_dir, &mut entries)?;
    let list_ids: BTreeMap<String, ()> =
        lists.iter().map(|list| (list.id.to_string(), ())).collect();

    let videos = parse_videos(
        payload.get("videos"),
        base_dir,
        &list_ids,
        defaults,
        &mut entries,
    )?;
    let bookmarks = parse_bookmarks(payload.get("bookmarks"), base_dir, &mut entries)?;

    // These are top-level arrays upstream pops out of `settings`, so they must
    // not survive into the settings object (where they would be unknown keys and
    // get written back inside `settings`).
    for key in ["videos", "bookmarks", "lists"] {
        payload.remove(key);
    }

    // `snapshots` are read and written but not interpreted here (the UI that
    // manages them comes later), so they stay raw JSON — see
    // `PlaylistSettings::snapshots`.
    let mut snapshots: Option<BTreeMap<i64, Value>> = match payload.remove("snapshots") {
        Some(Value::Null) | None => None,
        Some(Value::Object(map)) => {
            let mut snapshots = BTreeMap::new();

            for (key, value) in map {
                // `dict[int, Snapshot]`: a key that is no integer fails upstream's
                // whole-model validation, so it fails here too.
                let index: i64 = key.parse().map_err(|_| {
                    PlaylistError::invalid(format!("snapshot index {key} is no integer"))
                })?;
                snapshots.insert(index, value);
            }

            Some(snapshots)
        }
        Some(_) => {
            return Err(PlaylistError::invalid("\"snapshots\" is no object"));
        }
    };

    if let Some(snapshots) = snapshots.as_mut() {
        resolve_snapshot_uris(snapshots, base_dir);
    }

    // The grid is nested JSON in the file and a plain struct in memory, so it
    // is taken out before the settings are deserialized (the field is
    // `#[serde(skip)]` there) and parsed through its own model.
    let grid_state = match payload.remove("grid_state") {
        Some(value) => GridState::from_value(&value).map_err(PlaylistError::invalid)?,
        None => GridState::default(),
    };

    let mut settings = parse_settings(payload)?;
    settings.grid_state = grid_state;
    settings.snapshots = snapshots;

    let playlist = Playlist {
        settings,
        videos,
        bookmarks,
        lists,
    };

    Ok((playlist, entries))
}

/// The envelope's `version` rules: omitted is 1, booleans and non-integers are
/// invalid, and anything above this build's version is unsupported.
fn check_version(version: Option<&Value>) -> PlaylistResult<()> {
    let Some(version) = version else {
        return Ok(());
    };

    // Python's `json.loads("1.0")` is a float, and upstream's
    // `not isinstance(version, int)` rejects it — as does this, because
    // serde_json keeps `1.0` a float (no `arbitrary_precision`).
    let Some(version) = version.as_i64() else {
        return Err(PlaylistError::invalid("\"version\" is no integer"));
    };

    if version < 1 {
        return Err(PlaylistError::invalid("\"version\" is below 1"));
    }

    if version > FORMAT_VERSION {
        return Err(PlaylistError::unsupported_version(version));
    }

    Ok(())
}

/// Deserialize the settings object, after the playlist-level migrations.
fn parse_settings(mut payload: Map<String, Value>) -> PlaylistResult<PlaylistSettings> {
    migrate::migrate_playlist_settings(&mut payload);

    if let Some(video_defaults) = payload.get("video_defaults").cloned() {
        match video_defaults {
            Value::Object(mut defaults) => {
                migrate::migrate_video_defaults(&mut defaults);
                payload.insert("video_defaults".to_owned(), Value::Object(defaults));
            }
            // Upstream validates `video_defaults` as a model, so anything but
            // an object is a whole-file ValidationError.
            _ => {
                return Err(PlaylistError::invalid("\"video_defaults\" is no object"));
            }
        }
    }

    serde_json::from_value(Value::Object(payload))
        .map_err(|error| PlaylistError::invalid(format!("settings: {error}")))
}

/// `_parse_json_videos`: one entry at a time, each failure skipping only that
/// entry.
fn parse_videos(
    videos_in: Option<&Value>,
    base_dir: Option<&Path>,
    list_ids: &BTreeMap<String, ()>,
    defaults: &Defaults,
    entries: &mut ParsedEntries,
) -> PlaylistResult<Vec<Video>> {
    let Some(videos_in) = videos_in.filter(|value| !value.is_null()) else {
        return Ok(Vec::new());
    };

    let Value::Array(videos_in) = videos_in else {
        return Err(PlaylistError::invalid("\"videos\" is no array"));
    };

    let mut videos = Vec::new();

    for (index, raw) in videos_in.iter().enumerate() {
        let (args, _uri) = match resolve_video_entry(raw, base_dir) {
            Ok(resolved) => resolved,
            Err(VideoSkip::Invalid(reason)) => {
                entries.skipped_invalid.push((Some(index), reason));
                continue;
            }
            Err(VideoSkip::MissingLocal(uri)) => {
                entries.skipped_missing_local.push(uri);
                continue;
            }
        };

        match build_video(args.clone(), list_ids, defaults) {
            Ok(video) => {
                if !video.is_local_file() {
                    entries.skipped_non_local.push(video.uri.clone());
                }
                videos.push(video);
            }
            Err(VideoSkip::Invalid(reason)) => {
                entries.skipped_invalid.push((Some(index), reason));
            }
            Err(VideoSkip::MissingLocal(uri)) => {
                entries.skipped_missing_local.push(uri);
                // Kept so opening and saving never loses a file that is only
                // away for the day (an unplugged drive, a moved folder). The
                // paths in it are already resolved, so the entry still points at
                // the same file from wherever the playlist is saved next.
                entries.skipped_missing_local_raw.push(Value::Object(args));
            }
        }
    }

    Ok(videos)
}

/// One `videos` entry: path resolution, migrations, defaults, then validation.
pub fn parse_video_entry(
    raw: &Value,
    base_dir: Option<&Path>,
    list_ids: &BTreeMap<String, ()>,
    defaults: &Defaults,
) -> Result<Video, VideoSkip> {
    let (args, _uri) = resolve_video_entry(raw, base_dir)?;

    build_video(args, list_ids, defaults)
}

/// A video entry with every path it holds resolved against the playlist.
///
/// Split out from [`parse_video_entry`] so an entry that does not load can still
/// be preserved **with absolute paths**: a relative path kept verbatim would
/// point somewhere else the moment the playlist is saved into another directory.
pub fn resolve_video_entry(
    raw: &Value,
    base_dir: Option<&Path>,
) -> Result<(Map<String, Value>, String), VideoSkip> {
    let Value::Object(raw) = raw else {
        return Err(VideoSkip::Invalid("entry is not an object".to_owned()));
    };

    let Some(uri) = raw.get("uri").and_then(Value::as_str) else {
        return Err(VideoSkip::Invalid("entry has no string \"uri\"".to_owned()));
    };

    let mut args = raw.clone();
    let resolved_uri = resolve_video_uri(&mut args, uri, base_dir)?;

    Ok((args, resolved_uri))
}

/// The rest of an entry's loading: the missing-file rule, the legacy
/// migrations, the defaults it leaves out, the deserialization and the
/// validators.
pub fn build_video(
    mut args: Map<String, Value>,
    list_ids: &BTreeMap<String, ()>,
    defaults: &Defaults,
) -> Result<Video, VideoSkip> {
    let resolved_uri = args
        .get("uri")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();

    // A local path only loads when the file is there, unless the cell is
    // waiting for a folder to be read (`read_as_list`). A missing one goes on
    // along its list when the cell plays one, else it is dropped.
    let is_local = !is_url(&resolved_uri);
    let waits_for_a_folder = args
        .get("read_as_list")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        && is_local;

    if is_local && !waits_for_a_folder && !is_existing_file(Path::new(&resolved_uri)) {
        let on_its_list = args
            .get("list_id")
            .and_then(Value::as_str)
            .is_some_and(|list_id| list_ids.contains_key(list_id));

        if !on_its_list {
            return Err(VideoSkip::MissingLocal(resolved_uri));
        }
    }

    migrate::migrate_video(&mut args);
    fill_video_defaults(&mut args, defaults);

    let mut video: Video = serde_json::from_value(Value::Object(args))
        .map_err(|error| VideoSkip::Invalid(error.to_string()))?;

    video.normalize();
    video.validate().map_err(VideoSkip::Invalid)?;

    Ok(video)
}

/// Resolve every path a video entry holds against the playlist, and return the
/// resolved `uri`.
///
/// This is `_parsed_video_uri` plus `_resolve_dir_root`, `_resolve_external_files`
/// and `_resolve_file_selection`.
fn resolve_video_uri(
    args: &mut Map<String, Value>,
    uri: &str,
    base_dir: Option<&Path>,
) -> Result<String, VideoSkip> {
    // Upstream `_parsed_video_uri` has two branches here, but both come to the
    // same text: a folder a cell waits to be read goes through the `str` branch
    // of `VideoURI` and so is not existence-checked, while a video goes through
    // `FilePath` and is. Both branches resolve the path the same way, so the
    // difference is the existence check in `parse_video_entry` (§ `read_as_list`).
    let uri = parse_uri(uri, base_dir);

    args.insert("uri".to_owned(), Value::from(uri.clone()));

    for key in ["dir_root"] {
        if let Some(text) = args.get(key).and_then(Value::as_str) {
            let resolved = parse_uri(text, base_dir);
            args.insert(key.to_owned(), Value::from(resolved));
        }
    }

    for key in ["external_audio", "external_subtitles"] {
        if let Some(files) = args.get(key).and_then(Value::as_array).cloned() {
            // An entry that is not a string names no file. Upstream turns it into
            // one with Python's `str()` (a number becomes its digits, a null
            // becomes "None") and then fails to find it; dropping it keeps the
            // video playable, which is what a hand-edited file deserves.
            let resolved: Vec<Value> = files
                .iter()
                .filter_map(|file| {
                    file.as_str()
                        .map(|text| Value::from(parse_uri(text, base_dir)))
                })
                .collect();
            args.insert(key.to_owned(), Value::Array(resolved));
        }
    }

    for key in ["audio_selection", "subtitle_selection"] {
        let Some(Value::Object(selection)) = args.get(key).cloned() else {
            continue;
        };

        if selection.get("kind").and_then(Value::as_str) != Some("external") {
            continue;
        }

        let Some(file) = selection
            .get("file")
            .and_then(Value::as_str)
            .map(str::to_owned)
        else {
            continue;
        };

        let mut selection = selection;
        selection.insert("file".to_owned(), Value::from(parse_uri(&file, base_dir)));
        args.insert(key.to_owned(), Value::Object(selection));
    }

    Ok(uri)
}

/// Fill every field the entry leaves out from the global defaults.
///
/// This is upstream's `session_field("…")`: the field's value comes from
/// `Settings()`, which at `Playlist.parse` time holds the global defaults, never
/// the playlist's own `video_defaults` (SPEC §6.4).
fn fill_video_defaults(args: &mut Map<String, Value>, defaults: &Defaults) {
    for (field, key) in VIDEO_FIELD_SESSION_KEYS {
        if args.contains_key(*field) {
            continue;
        }

        let value = defaults.video_default(key);
        args.insert((*field).to_owned(), value);
    }

    if !args.contains_key("audio_selection") {
        let mode = defaults
            .str("video_defaults/audio_track_mode")
            .unwrap_or("default");
        let selection = AudioSelection::from_track_mode(mode);
        args.insert("audio_selection".to_owned(), to_json(&selection));
    }

    if !args.contains_key("subtitle_selection") {
        let mode = defaults
            .str("video_defaults/subtitle_track_mode")
            .unwrap_or("disabled");
        let selection = SubtitleSelection::from_track_mode(mode);
        args.insert("subtitle_selection".to_owned(), to_json(&selection));
    }

    if !args.contains_key("audio_effects") {
        // `new_video_effects()` in upstream: the defaults for new videos, with
        // the preset's own preamp and bands (an unknown preset, `custom`
        // included, comes out as `off`).
        let effects = AudioEffects::from_defaults(defaults);
        args.insert("audio_effects".to_owned(), to_json(&effects));
    }
}

/// Serialize a value that is already known to be serializable.
fn to_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// `_parse_json_lists`: a list that makes no sense is left out, and so are its
/// items — no reason to turn the whole playlist down.
fn parse_lists(
    lists_in: Option<&Value>,
    base_dir: Option<&Path>,
    entries: &mut ParsedEntries,
) -> PlaylistResult<Vec<MediaList>> {
    let Some(lists_in) = lists_in.filter(|value| !value.is_null()) else {
        return Ok(Vec::new());
    };

    let Value::Array(lists_in) = lists_in else {
        entries
            .skipped_invalid
            .push((None, "Failed to read the lists: not a list".to_owned()));
        return Ok(Vec::new());
    };

    let mut lists = Vec::new();

    for (index, raw) in lists_in.iter().enumerate() {
        let Value::Object(raw) = raw else {
            entries
                .skipped_lists
                .push(format!("list {index}: entry is not an object"));
            continue;
        };

        let mut args = raw.clone();
        resolve_list_paths(&mut args, base_dir);

        match serde_json::from_value::<MediaList>(Value::Object(args)) {
            Ok(list) => lists.push(list),
            Err(error) => entries.skipped_lists.push(format!("list {index}: {error}")),
        }
    }

    Ok(lists)
}

/// Resolve a list's items, removed entries and source location against the
/// playlist (upstream `_parse_json_lists`).
fn resolve_list_paths(args: &mut Map<String, Value>, base_dir: Option<&Path>) {
    // Upstream `_parse_json_lists` resolves each item's path first
    // (`_resolved_item`), then `MediaList._drop_broken_items` drops the items
    // that make no sense and keeps the list with the rest: one bad item never
    // costs a whole list (verified by running upstream).
    if let Some(Value::Array(items)) = args.get("items").cloned() {
        let resolved: Vec<Value> = items
            .into_iter()
            .map(|item| {
                let Value::Object(mut item) = item else {
                    return item;
                };

                if let Some(uri) = item.get("uri").and_then(Value::as_str) {
                    let resolved = parse_uri(uri, base_dir);
                    item.insert("uri".to_owned(), Value::from(resolved));
                }

                Value::Object(item)
            })
            .filter(|item| serde_json::from_value::<ListItem>(item.clone()).is_ok())
            .collect();
        args.insert("items".to_owned(), Value::Array(resolved));
    }

    if let Some(Value::Array(removed)) = args.get("removed").cloned() {
        let resolved: Vec<Value> = removed
            .iter()
            .map(|uri| match uri.as_str() {
                Some(text) => Value::from(parse_uri(text, base_dir)),
                None => uri.clone(),
            })
            .collect();
        args.insert("removed".to_owned(), Value::Array(resolved));
    }

    if let Some(Value::Object(mut source)) = args.get("source").cloned()
        && let Some(location) = source
            .get("location")
            .and_then(Value::as_str)
            .map(str::to_owned)
    {
        source.insert(
            "location".to_owned(),
            Value::from(parse_uri(&location, base_dir)),
        );
        args.insert("source".to_owned(), Value::Object(source));
    }
}

/// `_parse_json_bookmarks`: an entry that makes no sense is left out, and so is
/// a bookmark inside it that does.
fn parse_bookmarks(
    entries_in: Option<&Value>,
    base_dir: Option<&Path>,
    entries: &mut ParsedEntries,
) -> PlaylistResult<Vec<FileBookmarks>> {
    let Some(entries_in) = entries_in.filter(|value| !value.is_null()) else {
        return Ok(Vec::new());
    };

    let Value::Array(entries_in) = entries_in else {
        entries
            .skipped_invalid
            .push((None, "Failed to read the bookmarks: not a list".to_owned()));
        return Ok(Vec::new());
    };

    let mut bookmarks = Vec::new();

    for (index, raw) in entries_in.iter().enumerate() {
        let Value::Object(raw) = raw else {
            entries
                .skipped_invalid
                .push((Some(index), "bookmarks entry is not an object".to_owned()));
            continue;
        };

        let mut args = raw.clone();

        if let Some(uri) = args.get("uri").and_then(Value::as_str) {
            let resolved = parse_uri(uri, base_dir);
            args.insert("uri".to_owned(), Value::from(resolved));
        }

        // `FileBookmarks._drop_broken_bookmarks`: a bookmark that makes no sense
        // is left out, rather than the rest of its file's. What is put back is
        // the bookmark as upstream would hold it — `time_ms` as an integer, the
        // colour normalized — so the entry's own validation cannot trip over a
        // form the model accepts (`"1000"` is read as `1000`).
        if let Some(Value::Array(items)) = args.get("bookmarks").cloned() {
            let kept: Vec<Value> = items
                .iter()
                .filter_map(Bookmark::from_value)
                .filter_map(|bookmark| serde_json::to_value(bookmark).ok())
                .collect();
            args.insert("bookmarks".to_owned(), Value::Array(kept));
        }

        match serde_json::from_value::<FileBookmarks>(Value::Object(args)) {
            Ok(mut entry) => {
                entry.bookmarks = FileBookmarks::normalize_bookmarks(entry.bookmarks);
                bookmarks.push(entry);
            }
            Err(error) => entries
                .skipped_invalid
                .push((Some(index), format!("bookmarks: {error}"))),
        }
    }

    Ok(bookmarks)
}

/// `_resolve_snapshot_uris`: snapshot videos' paths are resolved against the
/// playlist, as the videos' own are.
pub fn resolve_snapshot_uris(snapshots: &mut BTreeMap<i64, Value>, base_dir: Option<&Path>) {
    for snapshot in snapshots.values_mut() {
        let Some(videos) = snapshot.get_mut("videos").and_then(Value::as_array_mut) else {
            continue;
        };

        for video in videos {
            let Value::Object(video) = video else {
                continue;
            };

            for key in ["uri", "dir_root"] {
                if let Some(text) = video.get(key).and_then(Value::as_str) {
                    let resolved = parse_uri(text, base_dir);
                    video.insert(key.to_owned(), Value::from(resolved));
                }
            }

            for key in ["external_audio", "external_subtitles"] {
                if let Some(Value::Array(files)) = video.get(key).cloned() {
                    let resolved: Vec<Value> = files
                        .iter()
                        .map(|file| match file.as_str() {
                            Some(text) => Value::from(parse_uri(text, base_dir)),
                            None => file.clone(),
                        })
                        .collect();
                    video.insert(key.to_owned(), Value::Array(resolved));
                }
            }

            for key in ["audio_selection", "subtitle_selection"] {
                let Some(Value::Object(selection)) = video.get(key).cloned() else {
                    continue;
                };

                if selection.get("kind").and_then(Value::as_str) != Some("external") {
                    continue;
                }

                let Some(file) = selection
                    .get("file")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                else {
                    continue;
                };

                let mut selection = selection;
                selection.insert("file".to_owned(), Value::from(parse_uri(&file, base_dir)));
                video.insert(key.to_owned(), Value::Object(selection));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------

/// `Playlist.dumps` as a JSON value, exactly as upstream builds it.
pub fn playlist_to_value(
    playlist: &Playlist,
    base_dir: Option<&Path>,
    defaults: &Defaults,
) -> Value {
    let relative = base_dir.is_some() && playlist.effective_flag(SaveFlag::PathsRelative, defaults);
    let mut params = settings_to_value(playlist, relative, base_dir, defaults);
    let snapshots = params.remove("snapshots");

    let mut doc = Map::new();
    doc.insert("format".to_owned(), Value::from(FORMAT_ID));
    doc.insert("version".to_owned(), Value::from(FORMAT_VERSION));

    if !params.is_empty() {
        doc.insert("settings".to_owned(), Value::Object(params));
    }

    let videos: Vec<Value> = playlist
        .videos
        .iter()
        .map(|video| video_to_value(video, relative, base_dir, playlist, defaults))
        .collect();

    if !videos.is_empty() {
        doc.insert("videos".to_owned(), Value::Array(videos));
    }

    let bookmarks: Vec<Value> = playlist
        .bookmarks
        .iter()
        .filter(|entry| !entry.bookmarks.is_empty())
        .map(|entry| file_bookmarks_to_value(entry, relative, base_dir))
        .collect();

    if !bookmarks.is_empty() {
        doc.insert("bookmarks".to_owned(), Value::Array(bookmarks));
    }

    let playing = playing_on_lists(&playlist.videos);
    let lists: Vec<Value> = playlist
        .lists
        .iter()
        .map(|list| {
            let playing = playing
                .get(&list.id.to_string())
                .cloned()
                .unwrap_or_default();
            list.as_saved(&playing).to_file_value(relative, base_dir)
        })
        .collect();

    if !lists.is_empty() {
        doc.insert("lists".to_owned(), Value::Array(lists));
    }

    if let Some(snapshots @ Value::Object(_)) = snapshots {
        doc.insert("snapshots".to_owned(), snapshots);
    }

    Value::Object(doc)
}

/// `_params_data`: the `settings` object, or an empty map when nothing is kept.
fn settings_to_value(
    playlist: &Playlist,
    relative: bool,
    base_dir: Option<&Path>,
    defaults: &Defaults,
) -> Map<String, Value> {
    let mut params = match serde_json::to_value(&playlist.settings) {
        Ok(Value::Object(map)) => map,
        // The settings struct is always an object; an empty one on failure is
        // better than a panic while saving the user's playlist.
        _ => Map::new(),
    };

    if !playlist.effective_flag(SaveFlag::Window, defaults) {
        params.remove("window_state");
    }

    params.remove("snapshots");

    if let Some(snapshots) = &playlist.settings.snapshots
        && !snapshots.is_empty()
    {
        let mut snapshots = snapshots.clone();

        if relative {
            relativize_snapshot_uris(&mut snapshots, relative, base_dir);
        }

        match serde_json::to_value(&snapshots) {
            Ok(Value::Object(map)) if !map.is_empty() => {
                params.insert("snapshots".to_owned(), Value::Object(map));
            }
            _ => {}
        }
    }

    let video_defaults_empty = params
        .get("video_defaults")
        .and_then(Value::as_object)
        .is_some_and(Map::is_empty);

    if video_defaults_empty {
        params.remove("video_defaults");
    }

    match playlist.settings.grid_state.to_file_value() {
        Some(grid) => {
            params.insert("grid_state".to_owned(), grid);
        }
        None => {
            params.remove("grid_state");
        }
    }

    params
}

/// `_video_data` plus the `_dump_*` path rewrites: one video as the file
/// writes it.
fn video_to_value(
    video: &Video,
    relative: bool,
    base_dir: Option<&Path>,
    playlist: &Playlist,
    defaults: &Defaults,
) -> Value {
    let mut data = match video.to_model_value() {
        Value::Object(map) => map,
        _ => Map::new(),
    };

    if !playlist.effective_flag(SaveFlag::Position, defaults) {
        data.remove("current_position");
    }

    if !playlist.effective_flag(SaveFlag::State, defaults) {
        data.remove("playback_state");
    }

    data.insert(
        "uri".to_owned(),
        Value::from(dump_uri(&video.uri, relative, base_dir)),
    );

    dump_object_uri(&mut data, "dir_root", relative, base_dir);
    dump_files(&mut data, "external_audio", relative, base_dir);
    dump_selection_file(&mut data, "audio_selection", relative, base_dir);
    dump_files(&mut data, "external_subtitles", relative, base_dir);
    dump_selection_file(&mut data, "subtitle_selection", relative, base_dir);

    Value::Object(data)
}

/// Rewrite a video's own path field through `dump_uri` (upstream `_dump_dir_root`).
fn dump_object_uri(
    data: &mut Map<String, Value>,
    key: &str,
    relative: bool,
    base_dir: Option<&Path>,
) {
    let Some(uri) = data.get(key).and_then(Value::as_str) else {
        return;
    };

    let dumped = dump_uri(uri, relative, base_dir);
    data.insert(key.to_owned(), Value::from(dumped));
}

/// Rewrite a list of files, dropping the key when it is empty (upstream
/// `_dump_external_files`).
fn dump_files(data: &mut Map<String, Value>, key: &str, relative: bool, base_dir: Option<&Path>) {
    let files = data.get(key).and_then(Value::as_array).cloned();

    match files {
        Some(files) if !files.is_empty() => {
            let dumped: Vec<Value> = files
                .iter()
                .map(|file| match file.as_str() {
                    Some(text) => Value::from(dump_uri(text, relative, base_dir)),
                    None => file.clone(),
                })
                .collect();
            data.insert(key.to_owned(), Value::Array(dumped));
        }
        _ => {
            data.remove(key);
        }
    }
}

/// Rewrite an external pick's file (upstream `_dump_file_selection`).
fn dump_selection_file(
    data: &mut Map<String, Value>,
    key: &str,
    relative: bool,
    base_dir: Option<&Path>,
) {
    let Some(Value::Object(selection)) = data.get(key).cloned() else {
        return;
    };

    if selection.get("kind").and_then(Value::as_str) != Some("external") {
        return;
    }

    let Some(file) = selection
        .get("file")
        .and_then(Value::as_str)
        .map(str::to_owned)
    else {
        return;
    };

    let mut selection = selection;
    selection.insert(
        "file".to_owned(),
        Value::from(dump_uri(&file, relative, base_dir)),
    );
    data.insert(key.to_owned(), Value::Object(selection));
}

/// `_file_bookmarks_data`: one file's bookmarks, its path written like a video's.
fn file_bookmarks_to_value(
    entry: &FileBookmarks,
    relative: bool,
    base_dir: Option<&Path>,
) -> Value {
    let mut data = match serde_json::to_value(entry) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    };

    data.insert(
        "uri".to_owned(),
        Value::from(dump_uri(&entry.uri, relative, base_dir)),
    );

    Value::Object(data)
}

/// `_relativize_snapshot_uris`: snapshot videos' paths written like a video's.
fn relativize_snapshot_uris(
    snapshots: &mut BTreeMap<i64, Value>,
    relative: bool,
    base_dir: Option<&Path>,
) {
    for snapshot in snapshots.values_mut() {
        let Some(videos) = snapshot.get_mut("videos").and_then(Value::as_array_mut) else {
            continue;
        };

        for video in videos {
            let Value::Object(video) = video else {
                continue;
            };

            for key in ["uri", "dir_root"] {
                dump_object_uri(video, key, relative, base_dir);
            }

            dump_files(video, "external_audio", relative, base_dir);
            dump_selection_file(video, "audio_selection", relative, base_dir);
            dump_files(video, "external_subtitles", relative, base_dir);
            dump_selection_file(video, "subtitle_selection", relative, base_dir);
        }
    }
}

/// `_playing_on_lists`: the URIs the cells play, by list id.
fn playing_on_lists(videos: &[Video]) -> BTreeMap<String, Vec<String>> {
    let mut playing: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for video in videos {
        if let Some(list_id) = video.list_id {
            playing
                .entry(list_id.to_string())
                .or_default()
                .push(super::model::uri_key(&video.uri));
        }
    }

    playing
}

/// Pretty-print a playlist document the way upstream writes it: two-space
/// indent, UTF-8 kept as it is (no `\uXXXX` escapes), trailing newline.
pub fn pretty(value: &Value) -> String {
    let mut text = serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".to_owned());
    text.push('\n');

    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_rules_follow_upstream() {
        assert!(check_version(None).is_ok(), "omitted version is 1");
        assert!(check_version(Some(&Value::from(1))).is_ok());
        assert_eq!(
            check_version(Some(&Value::from(2))),
            Err(PlaylistError::UnsupportedVersion { version: 2 }),
        );
        for invalid in [
            Value::from(true),
            Value::from("1"),
            Value::from(1.5),
            Value::from(1.0),
        ] {
            assert_eq!(
                check_version(Some(&invalid)),
                Err(PlaylistError::InvalidPlaylist {
                    detail: "\"version\" is no integer".to_owned(),
                }),
                "{invalid} must be an invalid playlist",
            );
        }
        for below in [Value::from(0), Value::from(-1)] {
            assert_eq!(
                check_version(Some(&below)),
                Err(PlaylistError::InvalidPlaylist {
                    detail: "\"version\" is below 1".to_owned(),
                }),
            );
        }
    }

    #[test]
    fn pretty_output_is_two_space_indented_utf8_with_a_trailing_newline() {
        let value = serde_json::json!({"a": {"b": "测试视频 🎬"}, "c": [1, 2]});
        let text = pretty(&value);

        assert_eq!(
            text,
            "{\n  \"a\": {\n    \"b\": \"测试视频 🎬\"\n  },\n  \"c\": [\n    1,\n    2\n  ]\n}\n",
            "2-space indent, non-ASCII kept raw, one trailing newline",
        );
        assert!(!text.contains("\\u"), "ensure_ascii=False equivalent");
    }
}
