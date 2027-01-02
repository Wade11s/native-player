//! Opening and saving `.gpls` documents for the shell (issue #15).
//!
//! The playlist codec ([`crate::playlist`]) already reads, writes and
//! relativizes files; this module is the thin layer that connects it to the
//! settings store. It exists in Rust — not TSX — for two reasons:
//!
//! 1. **Relative paths are computed against the file being written**, so Save As
//!    into another folder keeps pointing at the same media on disk. Only the
//!    codec's `relativize_uri` knows that rule, and the app must not grow a
//!    second implementation of it.
//! 2. **Global settings fill an omitted video field**, and the resolved
//!    defaults table lives here ([`Defaults::with_overrides`]).
//!
//! # The open result
//!
//! [`open_playlist`] answers everything the shell needs in one JSON object:
//! the file's playlist overrides, the videos **as the file would write them**
//! (absolute paths, explicit fields only), the entries preserved for a missing
//! local file, the document's bookmarks/lists/window state/snapshots, the
//! effective save flags, and the load report (with the non-local entries the
//! local-only player will not open: `skippedRemoteCount`).
//!
//! # The save session
//!
//! [`save_playlist`] takes that same shape back:
//!
//! ```json
//! {
//!   "videos": [{"uri": "/abs/a.mp4"}, {"uri": "/abs/b.mp4", "rate": 1.0}],
//!   "overrides": {"video_defaults/rate": 1.5, "playlist/save_paths_relative": true},
//!   "gridState": {"mode": "fixed", "rows": 2},
//!   "preserved": [{"uri": "/abs/unplugged.mp4"}],
//!   "bookmarks": [], "lists": [], "windowState": null, "snapshots": null
//! }
//! ```
//!
//! and writes it through the codec's atomic writer with the target file's own
//! directory as the base. A video with only a `uri` gets its fields from tier 2
//! (the playlist's `video_defaults` overrides, then the global settings), so a
//! file added to a playlist that stores `video_defaults.rate = 1.5` is written
//! at 1.5 — while a video whose entry already holds `rate: 1.0` keeps it
//! (tier 1).

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Map, Value, json};

use super::playlist_settings::{
    PlaylistSettingsSession, grid_state_for_dump, playlist_kwargs_from_overrides,
};
use super::schema::{is_known, validate};
use crate::playlist::defaults::Defaults;
use crate::playlist::model::GridState;
use crate::playlist::uri::playlist_base_dir;
use crate::playlist::{PlaylistDocument, write_playlist};

/// The global settings as the codec resolves defaults from.
fn defaults_for(globals: &BTreeMap<String, Value>) -> Defaults {
    Defaults::global().with_overrides(globals)
}

/// Open `path` and answer the shell's open result.
///
/// `Err` only for a file that cannot be read or is not a `.gpls` playlist; a
/// playlist with skipped entries opens and reports them.
pub fn open_playlist(
    path: &Path,
    globals: &BTreeMap<String, Value>,
) -> Result<Value, String> {
    // Read with the app's current global settings, so an omitted field in the
    // file resolves the way this install plays (SPEC §6.4). The file's own
    // `video_defaults` still apply only to videos added afterwards.
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    let document = PlaylistDocument::parse_text_with(
        &text,
        Some(&playlist_base_dir(path)),
        defaults_for(globals),
    )
    .map_err(|error| error.to_string())?;

    Ok(open_result(path, document))
}

/// The JSON the shell reads out of a loaded document.
fn open_result(path: &Path, document: PlaylistDocument) -> Value {
    // `None` base: absolute paths and no relativization, which is what a session
    // keeps in memory. The save recomputes them against the target file. The
    // upstream-exact dump is used so the preserved entries stay in `preserved`
    // only and a session can never write them twice.
    let value = document.to_upstream_value(None);
    let object = value.as_object().cloned().unwrap_or_default();
    let settings = object
        .get("settings")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let grid_state = settings
        .get("grid_state")
        .cloned()
        .unwrap_or_else(|| json!({}));

    let overrides = document.playlist_overrides();
    let overrides_value: Value = json!(overrides);

    let save_flags = json!({
        "position": document.effective_flag(crate::playlist::SaveFlag::Position),
        "state": document.effective_flag(crate::playlist::SaveFlag::State),
        "window": document.effective_flag(crate::playlist::SaveFlag::Window),
        "pathsRelative": document.effective_flag(crate::playlist::SaveFlag::PathsRelative),
    });

    let report = json!({
        "loadedCount": document.report.loaded_count,
        "skippedNonLocal": document.report.skipped_non_local.clone(),
        "skippedMissingLocal": document.report.skipped_missing_local.clone(),
        "skippedInvalid": document.report.skipped_invalid.len(),
        "skippedLists": document.report.skipped_lists.clone(),
        "notice": document.report.notice(),
    });

    let mut result = Map::new();
    result.insert("ok".to_owned(), Value::from(true));
    result.insert(
        "path".to_owned(),
        Value::from(path.to_string_lossy().into_owned()),
    );
    result.insert(
        "baseDir".to_owned(),
        Value::from(playlist_base_dir(path).to_string_lossy().into_owned()),
    );
    result.insert("overrides".to_owned(), overrides_value);
    if !document.playlist.settings.extra.is_empty() {
        let extra_map: Map<String, Value> = document
            .playlist
            .settings
            .extra
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        result.insert("settingsExtra".to_owned(), Value::Object(extra_map));
    }
    result.insert(
        "videos".to_owned(),
        object.get("videos").cloned().unwrap_or_else(|| json!([])),
    );
    result.insert(
        "preserved".to_owned(),
        Value::Array(document.skipped_missing_local_raw.clone()),
    );
    result.insert("gridState".to_owned(), grid_state);
    result.insert(
        "bookmarks".to_owned(),
        object.get("bookmarks").cloned().unwrap_or_else(|| json!([])),
    );
    result.insert(
        "lists".to_owned(),
        object.get("lists").cloned().unwrap_or_else(|| json!([])),
    );
    result.insert(
        "windowState".to_owned(),
        settings
            .get("window_state")
            .cloned()
            .unwrap_or(Value::Null),
    );
    result.insert(
        "snapshots".to_owned(),
        object.get("snapshots").cloned().unwrap_or(Value::Null),
    );
    result.insert("saveFlags".to_owned(), save_flags);
    result.insert("report".to_owned(), report);
    result.insert(
        "skippedRemoteCount".to_owned(),
        Value::from(document.report.skipped_non_local.len()),
    );

    Value::Object(result)
}

/// Write the session's document to `path`.
///
/// The file's paths are computed against **`path`'s own directory** (Save As
/// semantics), so saving into another folder rewrites every relative path to
/// keep pointing at the same file.
pub fn save_playlist(
    path: &Path,
    session: &Value,
    globals: &BTreeMap<String, Value>,
) -> Result<Value, String> {
    let Value::Object(session) = session else {
        return Err("a playlist save session must be an object".to_owned());
    };

    let overrides = read_overrides(session.get("overrides"))?;
    let is_keeping_all = overrides
        .get(super::schema::SAVE_ALL_KEY)
        .or_else(|| globals.get(super::schema::SAVE_ALL_KEY))
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let live_grid = match session.get("gridState") {
        Some(value @ Value::Object(_)) => GridState::from_value(value)?,
        _ => GridState::default(),
    };

    let grid = grid_for_save(&live_grid, &overrides, globals, is_keeping_all);
    let kwargs = if is_keeping_all {
        super::playlist_settings::PlaylistSettingsSession::with_overrides(overrides.clone())
            .playlist_kwargs(globals)
    } else {
        playlist_kwargs_from_overrides(&overrides)
    };

    // New videos resolve from tier 2 (the playlist's own defaults), then the
    // global settings — the codec's `Defaults` with the overrides over the
    // globals.
    let mut video_defaults: BTreeMap<String, Value> = globals.clone();
    for (key, value) in &overrides {
        if key.starts_with("video_defaults/") {
            video_defaults.insert(key.clone(), value.clone());
        }
    }

    let videos = session
        .get("videos")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let preserved = session
        .get("preserved")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut file = Map::new();
    file.insert(
        "format".to_owned(),
        Value::from(crate::playlist::FORMAT_ID),
    );
    file.insert(
        "version".to_owned(),
        Value::from(crate::playlist::FORMAT_VERSION),
    );

    let mut settings = kwargs.as_object().cloned().unwrap_or_default();
    if let Some(Value::Object(extra)) = session.get("settingsExtra") {
        for (key, value) in extra {
            settings.entry(key.clone()).or_insert_with(|| value.clone());
        }
    }
    if let Some(grid) = grid.to_file_value() {
        settings.insert("grid_state".to_owned(), grid);
    }
    if !settings.is_empty() {
        file.insert("settings".to_owned(), Value::Object(settings));
    }

    let mut all_videos = videos;
    all_videos.extend(preserved);
    if !all_videos.is_empty() {
        file.insert("videos".to_owned(), Value::Array(all_videos));
    }

    for (key, field) in [
        ("bookmarks", "bookmarks"),
        ("lists", "lists"),
        ("snapshots", "snapshots"),
    ] {
        if let Some(value) = session.get(key)
            && !value.is_null()
        {
            file.insert(field.to_owned(), value.clone());
        }
    }

    if let Some(window_state) = session.get("windowState")
        && !window_state.is_null()
    {
        // `window_state` lives inside `settings` in the file.
        let mut settings = file
            .remove("settings")
            .and_then(|value| value.as_object().cloned())
            .unwrap_or_default();
        settings.insert("window_state".to_owned(), window_state.clone());
        file.insert("settings".to_owned(), Value::Object(settings));
    }

    let text = serde_json::to_string_pretty(&Value::Object(file))
        .map_err(|error| format!("could not serialize the playlist: {error}"))?;

    let document = PlaylistDocument::parse_text_with(
        &text,
        Some(&playlist_base_dir(path)),
        defaults_for(&video_defaults),
    )
    .map_err(|error| format!("could not build the playlist: {error}"))?;

    write_playlist(path, &document).map_err(|error| error.to_string())?;

    Ok(json!({
        "ok": true,
        "path": path.to_string_lossy(),
        "baseDir": playlist_base_dir(path).to_string_lossy(),
        "videoCount": document.playlist.videos.len(),
        "preservedCount": document.skipped_missing_local_raw.len(),
        "settings": document.playlist.playlist_overrides(),
    }))
}

/// The grid the file writes: the live grid with the session's overridden
/// attributes, and only those explicit (all twelve while keeping all).
fn grid_for_save(
    live: &GridState,
    overrides: &BTreeMap<String, Value>,
    globals: &BTreeMap<String, Value>,
    is_keeping_all: bool,
) -> GridState {
    let mut session = PlaylistSettingsSession::new();
    session.replace(overrides.clone());

    let mut applied = live.clone();
    let values = super::playlist_settings::grid_values_from_state(live);

    for (index, key) in super::schema::AppSettings::grid_setting_keys()
        .iter()
        .enumerate()
    {
        let value = if let Some(value) = overrides.get(*key) {
            value.clone()
        } else if is_keeping_all {
            values
                .get(*key)
                .cloned()
                .filter(|value| !value.is_null())
                .or_else(|| globals.get(*key).cloned())
                .unwrap_or(Value::Null)
        } else {
            Value::Null
        };

        super::playlist_settings::set_grid_attribute(&mut applied, index, &value);
    }

    grid_state_for_dump(&applied, &session, is_keeping_all)
}

/// The session's override map, validated: an unknown key or a value out of
/// range is refused before anything is written.
fn read_overrides(value: Option<&Value>) -> Result<BTreeMap<String, Value>, String> {
    let Some(value) = value else {
        return Ok(BTreeMap::new());
    };

    let Value::Object(map) = value else {
        return Err("playlist overrides must be an object".to_owned());
    };

    let mut overrides = BTreeMap::new();

    for (key, value) in map {
        if !is_known(key) {
            return Err(format!("unknown playlist setting: {key}"));
        }

        validate(key, value)?;
        overrides.insert(key.clone(), value.clone());
    }

    Ok(overrides)
}

/// A playlist save that failed, as the shell's error envelope.
pub fn save_error(error: &str) -> Value {
    json!({ "ok": false, "error": error })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playlist::read_playlist;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let unique = format!(
            "np-i15-doc-{}-{tag}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default(),
        );
        let path = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&path).expect("temp dir");
        path
    }

    fn globals() -> BTreeMap<String, Value> {
        crate::settings::schema::AppSettings::new().resolved()
    }

    fn resolved_uris(path: &Path) -> Vec<String> {
        read_playlist(path)
            .expect("reads back")
            .playlist
            .videos
            .iter()
            .map(|video| video.uri.clone())
            .collect()
    }

    #[test]
    fn a_relative_playlist_reopens_the_same_files_and_save_as_keeps_them() {
        let root = temp_dir("save-as");
        let folder_a = root.join("folderA");
        let folder_b = root.join("folderB").join("sub");
        let videos = root.join("videos");
        for directory in [&folder_a, &folder_b, &videos] {
            std::fs::create_dir_all(directory).unwrap();
        }

        let clip = videos.join("a.mp4");
        std::fs::write(&clip, b"fixture").unwrap();
        let absolute = clip.to_string_lossy().into_owned();

        let original = folder_a.join("list.gpls");
        let session = json!({
            "videos": [{"uri": absolute}],
            "overrides": {"playlist/save_paths_relative": true},
        });
        save_playlist(&original, &session, &globals()).expect("saves");

        let original_text = std::fs::read_to_string(&original).unwrap();
        let stored: Value = serde_json::from_str(&original_text).unwrap();
        assert_eq!(
            stored["videos"][0]["uri"],
            json!("../videos/a.mp4"),
            "the file stores the relative path"
        );

        assert_eq!(
            resolved_uris(&original),
            vec![crate::playlist::uri::path_to_uri(Path::new(&absolute))],
            "reloading folderA/list.gpls resolves the original file",
        );

        let saved_as = folder_b.join("list.gpls");
        save_playlist(&saved_as, &session, &globals()).expect("saves as");

        let saved_text = std::fs::read_to_string(&saved_as).unwrap();
        let stored: Value = serde_json::from_str(&saved_text).unwrap();
        assert_eq!(
            stored["videos"][0]["uri"],
            json!("../../videos/a.mp4"),
            "Save As rewrites the relative path against the new folder"
        );
        assert_eq!(
            resolved_uris(&saved_as),
            vec![crate::playlist::uri::path_to_uri(Path::new(&absolute))],
            "the reloaded path is the very same file on disk",
        );

        // And the resolved path really names the file.
        assert!(Path::new(&resolved_uris(&saved_as)[0]).is_file());

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_new_video_gets_the_playlist_video_defaults() {
        let root = temp_dir("video-defaults");
        let clip = root.join("a.mp4");
        std::fs::write(&clip, b"fixture").unwrap();
        std::fs::write(root.join("b.mp4"), b"fixture").unwrap();

        let playlist = root.join("list.gpls");
        let session = json!({
            "videos": [
                {"uri": clip.to_string_lossy()},
                {"uri": root.join("b.mp4").to_string_lossy(), "rate": 1.0}
            ],
            "overrides": {"video_defaults/rate": 1.5},
        });
        save_playlist(&playlist, &session, &globals()).expect("saves");

        let document = read_playlist(&playlist).unwrap();

        assert_eq!(
            document.playlist.videos[0].rate, 1.5,
            "an entry without a rate takes the playlist's video default",
        );
        assert_eq!(
            document.playlist.videos[1].rate, 1.0,
            "an explicitly saved rate wins over the playlist default",
        );

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn opening_answers_the_shell_s_pieces_and_the_skipped_remote_count() {
        let root = temp_dir("open");
        let clip = root.join("a.mp4");
        std::fs::write(&clip, b"fixture").unwrap();

        let playlist = root.join("list.gpls");
        std::fs::write(
            &playlist,
            r#"{"format": "gridplayer-playlist",
                "settings": {
                    "save_position": true,
                    "video_defaults": {"rate": 1.5},
                    "grid_state": {"mode": "fixed", "rows": 2}
                },
                "videos": [
                    {"uri": "a.mp4"},
                    {"uri": "https://example.com/live.m3u8"},
                    {"uri": "gone.mp4"}
                ]}"#,
        )
        .unwrap();

        let opened = open_playlist(&playlist, &globals()).expect("opens");

        assert_eq!(opened["ok"], json!(true));
        assert_eq!(opened["skippedRemoteCount"], json!(1));
        assert_eq!(opened["report"]["loadedCount"], json!(2));
        assert!(
            opened["report"]["skippedMissingLocal"][0]
                .as_str()
                .unwrap()
                .ends_with("gone.mp4"),
            "the report names the missing file by its resolved path: {}",
            opened["report"]["skippedMissingLocal"],
        );
        assert_eq!(
            opened["videos"].as_array().unwrap().len(),
            2,
            "the local file and the streaming entry are in the document",
        );
        assert_eq!(
            opened["preserved"].as_array().unwrap().len(),
            1,
            "the missing local file is preserved for the next save",
        );
        assert_eq!(opened["overrides"]["video_defaults/rate"], json!(1.5));
        assert_eq!(opened["overrides"]["playlist/save_position"], json!(true));
        assert_eq!(opened["overrides"]["playlist/grid_mode"], json!("fixed"));
        assert_eq!(opened["gridState"]["rows"], json!(2));
        assert_eq!(opened["saveFlags"]["position"], json!(true));
        assert_eq!(opened["saveFlags"]["pathsRelative"], json!(false));
        assert!(
            opened["report"]["notice"]
                .as_str()
                .unwrap()
                .contains("network/streaming"),
            "the notice names the skipped stream: {}",
            opened["report"]["notice"],
        );

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_round_trip_of_an_opened_playlist_keeps_every_entry() {
        let root = temp_dir("round-trip");
        let clip = root.join("a.mp4");
        std::fs::write(&clip, b"fixture").unwrap();

        let playlist = root.join("list.gpls");
        std::fs::write(
            &playlist,
            r#"{"format": "gridplayer-playlist",
                "settings": {"save_paths_relative": true,
                             "video_defaults": {"rate": 1.25}},
                "videos": [
                    {"uri": "a.mp4"},
                    {"uri": "gone.mp4"},
                    {"uri": "https://example.com/live.m3u8"}
                ]}"#,
        )
        .unwrap();

        let opened = open_playlist(&playlist, &globals()).expect("opens");
        let session = json!({
            "videos": opened["videos"],
            "overrides": opened["overrides"],
            "gridState": opened["gridState"],
            "preserved": opened["preserved"],
            "bookmarks": opened["bookmarks"],
            "lists": opened["lists"],
            "windowState": opened["windowState"],
            "snapshots": opened["snapshots"],
        });

        let saved = root.join("saved.gpls");
        save_playlist(&saved, &session, &globals()).expect("saves");

        let text = std::fs::read_to_string(&saved).unwrap();
        let stored: Value = serde_json::from_str(&text).unwrap();
        let uris: Vec<&str> = stored["videos"]
            .as_array()
            .unwrap()
            .iter()
            .map(|video| video["uri"].as_str().unwrap())
            .collect();
        assert_eq!(
            uris,
            ["a.mp4", "https://example.com/live.m3u8", "gone.mp4"],
            "the local file, the stream and the preserved missing file all survive",
        );
        assert_eq!(
            stored["settings"]["video_defaults"]["rate"],
            json!(1.25),
            "the playlist's own defaults survive the round trip",
        );

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn an_unknown_override_key_is_refused_before_anything_is_written() {
        let root = temp_dir("refuse");
        let playlist = root.join("list.gpls");
        let error = save_playlist(
            &playlist,
            &json!({"videos": [], "overrides": {"not/a/setting": true}}),
            &globals(),
        )
        .expect_err("refused");

        assert!(error.contains("unknown playlist setting"), "{error}");
        assert!(!playlist.exists(), "nothing was written");

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_bad_override_value_is_refused_before_anything_is_written() {
        let root = temp_dir("refuse-value");
        let playlist = root.join("list.gpls");
        let error = save_playlist(
            &playlist,
            &json!({"videos": [], "overrides": {"video_defaults/rate": 99.0}}),
            &globals(),
        )
        .expect_err("refused");

        assert!(error.contains("between 0.2 and 12"), "{error}");
        assert!(!playlist.exists());

        std::fs::remove_dir_all(&root).ok();
    }
}
