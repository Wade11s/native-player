//! The `.gpls` document session through the crate's public API (issue #15):
//! opening, saving and Save As's relative-path rule, on real temporary
//! directory trees.
//!
//! The acceptance criteria this file proves:
//!
//! - a playlist saved in `folderA/list.gpls` with `../videos/a.mp4` reloads to
//!   the original absolute file, and Save As into `folderB/sub/list.gpls`
//!   rewrites the path so the reload names **the same file on disk**;
//! - a `.gpls` with `video_defaults.rate = 1.5` gives a newly added video 1.5,
//!   while a video saved explicitly at 1.0 keeps 1.0;
//! - an open reports the non-local entries it will not play, and a save keeps
//!   them and a missing local file.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use player_core::playlist::read_playlist;
use player_core::settings::document::{open_playlist, save_playlist};
use player_core::settings::playlist_settings::effective_value;
use player_core::settings::schema::AppSettings;
use serde_json::{Value, json};

fn temp_dir(tag: &str) -> PathBuf {
    let unique = format!(
        "np-i15-doc-{}-{tag}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or_default(),
    );
    let path = std::env::temp_dir().join(unique);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("a temporary root");
    path
}

fn globals() -> std::collections::BTreeMap<String, Value> {
    AppSettings::new().resolved()
}

fn resolved_uris(path: &Path) -> Vec<String> {
    read_playlist(path)
        .expect("the saved playlist reads back")
        .playlist
        .videos
        .iter()
        .map(|video| video.uri.clone())
        .collect()
}

fn session_from_open(opened: &Value) -> Value {
    json!({
        "videos": opened["videos"],
        "overrides": opened["overrides"],
        "gridState": opened["gridState"],
        "preserved": opened["preserved"],
        "bookmarks": opened["bookmarks"],
        "lists": opened["lists"],
        "windowState": opened["windowState"],
        "snapshots": opened["snapshots"],
    })
}

#[test]
fn save_as_into_another_folder_keeps_the_same_files_on_disk() {
    let root = temp_dir("save-as");
    let folder_a = root.join("folderA");
    let folder_b = root.join("folderB").join("sub");
    let videos = root.join("videos");
    for directory in [&folder_a, &folder_b, &videos] {
        std::fs::create_dir_all(directory).unwrap();
    }

    let clip = videos.join("a.mp4");
    std::fs::write(&clip, b"a real file on disk").unwrap();
    let absolute = player_core::playlist::uri::path_to_uri(&clip);

    // A playlist saved in folderA with a relative path to ../videos/a.mp4.
    let original = folder_a.join("list.gpls");
    std::fs::write(
        &original,
        r#"{"format": "gridplayer-playlist",
            "settings": {"save_paths_relative": true},
            "videos": [{"uri": "../videos/a.mp4"}]}"#,
    )
    .unwrap();
    assert_eq!(resolved_uris(&original), vec![absolute.clone()]);

    let opened = open_playlist(&original, &globals()).expect("opens");
    assert_eq!(opened["saveFlags"]["pathsRelative"], json!(true));

    // Save As through the session: the codec recomputes the path for the target
    // folder (two levels down).
    let saved_as = folder_b.join("list.gpls");
    let saved = save_playlist(&saved_as, &session_from_open(&opened), &globals())
        .expect("saves as");
    assert_eq!(saved["ok"], json!(true));

    let text = std::fs::read_to_string(&saved_as).unwrap();
    let stored: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        stored["videos"][0]["uri"],
        json!("../../videos/a.mp4"),
        "the relative path is computed against folderB/sub",
    );
    assert_eq!(
        resolved_uris(&saved_as),
        vec![absolute.clone()],
        "the reloaded playlist names the very same absolute file",
    );
    assert!(Path::new(&resolved_uris(&saved_as)[0]).is_file());

    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn a_playlist_video_default_reaches_a_new_video_but_not_an_explicit_one() {
    let root = temp_dir("defaults");
    let first = root.join("first.mp4");
    let second = root.join("second.mp4");
    std::fs::write(&first, b"fixture").unwrap();
    std::fs::write(&second, b"fixture").unwrap();

    let playlist = root.join("list.gpls");
    std::fs::write(
        &playlist,
        r#"{"format": "gridplayer-playlist",
            "settings": {"video_defaults": {"rate": 1.5}},
            "videos": [{"uri": "first.mp4"}]}"#,
    )
    .unwrap();

    let opened = open_playlist(&playlist, &globals()).expect("opens");
    assert_eq!(
        opened["overrides"]["video_defaults/rate"],
        json!(1.5),
        "the file's video_defaults become the playlist's overrides",
    );

    // A video added to the open playlist (tier 2), and one the file stores with
    // its own rate (tier 1).
    let added = json!({"uri": second.to_string_lossy()});
    let explicit = json!({"uri": first.to_string_lossy(), "rate": 1.0});

    let overrides: std::collections::BTreeMap<String, Value> =
        serde_json::from_value(opened["overrides"].clone()).unwrap();
    let globals = globals();

    assert_eq!(
        effective_value(
            "video_defaults/rate",
            added.get("rate"),
            &overrides,
            &globals,
        ),
        json!(1.5),
    );
    assert_eq!(
        effective_value(
            "video_defaults/rate",
            explicit.get("rate"),
            &overrides,
            &globals,
        ),
        json!(1.0),
    );

    // And a real save writes those two rates into the file.
    let session = json!({
        "videos": [
            {"uri": second.to_string_lossy()},
            {"uri": first.to_string_lossy(), "rate": 1.0}
        ],
        "overrides": opened["overrides"],
    });
    save_playlist(&playlist, &session, &globals).expect("saves");

    let document = read_playlist(&playlist).unwrap();
    assert_eq!(document.playlist.videos[0].rate, 1.5);
    assert_eq!(document.playlist.videos[1].rate, 1.0);
    assert_eq!(
        document.playlist.settings.video_defaults.as_ref().unwrap().rate,
        Some(1.5),
        "the playlist keeps its own default for the next video",
    );

    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn an_open_reports_what_will_not_play_and_a_save_keeps_it() {
    let root = temp_dir("report");
    let clip = root.join("a.mp4");
    std::fs::write(&clip, b"fixture").unwrap();

    let playlist = root.join("list.gpls");
    std::fs::write(
        &playlist,
        r#"{"format": "gridplayer-playlist",
            "videos": [
                {"uri": "a.mp4"},
                {"uri": "https://example.com/live.m3u8"},
                {"uri": "elsewhere.mp4"}
            ]}"#,
    )
    .unwrap();

    let opened = open_playlist(&playlist, &globals()).expect("opens");

    assert_eq!(
        opened["skippedRemoteCount"], json!(1),
        "the streaming entry is counted for the notice",
    );
    let notice = opened["report"]["notice"].as_str().unwrap();
    assert!(notice.contains("network/streaming"), "{notice}");
    assert!(notice.contains("missing local"), "{notice}");

    let saved = root.join("copy.gpls");
    save_playlist(&saved, &session_from_open(&opened), &globals()).expect("saves");

    let text = std::fs::read_to_string(&saved).unwrap();
    let stored: Value = serde_json::from_str(&text).unwrap();
    let uris: Vec<&str> = stored["videos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|video| video["uri"].as_str().unwrap())
        .collect();
    assert_eq!(uris.len(), 3, "the saved copy keeps all three entries");
    assert!(
        uris[0].ends_with("/a.mp4") && Path::new(uris[0]).is_absolute(),
        "`save_paths_relative` is off, so the local path is written absolute: {uris:?}",
    );
    assert_eq!(uris[1], "https://example.com/live.m3u8");
    assert!(
        uris[2].ends_with("/elsewhere.mp4"),
        "the missing local file is preserved with a resolved path: {uris:?}",
    );

    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn a_save_refuses_an_unknown_or_out_of_range_setting_before_writing() {
    let root = temp_dir("refuse");
    let playlist = root.join("list.gpls");

    let error = save_playlist(
        &playlist,
        &json!({"videos": [], "overrides": {"playlist/not_a_setting": true}}),
        &globals(),
    )
    .expect_err("unknown key");
    assert!(error.contains("unknown playlist setting"), "{error}");
    assert!(!playlist.exists());

    let error = save_playlist(
        &playlist,
        &json!({"videos": [], "overrides": {"video_defaults/rate": 42}}),
        &globals(),
    )
    .expect_err("out of range");
    assert!(error.contains("between 0.2 and 12"), "{error}");
    assert!(!playlist.exists());

    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn a_grid_state_save_keeps_only_the_overridden_attributes() {
    let root = temp_dir("grid");
    let playlist = root.join("list.gpls");

    save_playlist(
        &playlist,
        &json!({
            "videos": [],
            "overrides": {
                "playlist/grid_mode": "fixed",
                "playlist/grid_rows": 2
            },
            "gridState": {"mode": "fixed", "rows": 2, "cols": 7, "is_fit": true},
        }),
        &globals(),
    )
    .expect("saves");

    let stored: Value = serde_json::from_str(&std::fs::read_to_string(&playlist).unwrap()).unwrap();
    let grid = &stored["settings"]["grid_state"];
    assert_eq!(grid["mode"], json!("fixed"));
    assert_eq!(grid["rows"], json!(2));
    assert!(
        grid.get("cols").is_none(),
        "an inherited grid attribute is not pinned: {grid}",
    );

    std::fs::remove_dir_all(&root).ok();
}
