//! `SettingsStore` through the crate's public API (issue #15): the persisted
//! settings file, its durability and its recovery.
//!
//! Every test opens its own unique temporary directory
//! (`std::env::temp_dir()/np-i15-store-…`) and removes it afterwards: no test
//! reads or writes the user's real application-support directory, and no test
//! assumes another one's ordering.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use player_core::settings::recent::{RecentEntry, RecentKind};
use player_core::settings::store::{Store, snapshot_json};
use player_core::settings::{AppSettings, SETTINGS_FILE};
use serde_json::{Value, json};

fn temp_dir(tag: &str) -> PathBuf {
    let unique = format!(
        "np-i15-store-{}-{tag}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or_default(),
    );
    let path = std::env::temp_dir().join(unique);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("a temporary data directory");
    path
}

fn read_settings(directory: &Path) -> Value {
    serde_json::from_str(
        &std::fs::read_to_string(directory.join(SETTINGS_FILE)).expect("settings.json is there"),
    )
    .expect("settings.json is JSON")
}

fn leftovers(directory: &Path) -> Vec<String> {
    std::fs::read_dir(directory)
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains(".tmp-"))
        .collect()
}

#[test]
fn a_setting_survives_a_restart_of_the_store() {
    let directory = temp_dir("restart");

    let mut store = Store::open(&directory);
    store.set("playlist/unsaved_changes", json!("discard")).unwrap();
    store.set("video_defaults/rate", json!(1.75)).unwrap();
    store
        .set_many(&json!({
            "playlist/save_position": true,
            "player/keymap": {"seek.forward": ["mod+right", "mod+shift+right"]},
        }))
        .unwrap();
    drop(store);

    let reopened = Store::open(&directory);
    assert_eq!(reopened.get("playlist/unsaved_changes"), json!("discard"));
    assert_eq!(reopened.get("video_defaults/rate"), json!(1.75));
    assert_eq!(reopened.get("playlist/save_position"), json!(true));
    assert_eq!(
        reopened.settings().keymap_overrides()["seek.forward"],
        vec!["mod+right".to_owned(), "mod+shift+right".to_owned()],
    );
    assert_eq!(
        reopened.get("video_defaults/scale"),
        json!(1.0),
        "a setting the user never touched answers the upstream default",
    );
    assert!(reopened.report().warning.is_none());

    assert!(leftovers(&directory).is_empty());
    std::fs::remove_dir_all(&directory).ok();
}

#[test]
fn a_corrupt_file_is_backed_up_and_reported_then_replaced_by_a_valid_one() {
    let directory = temp_dir("corrupt");
    std::fs::write(directory.join(SETTINGS_FILE), "not json, just text").unwrap();

    let mut store = Store::open(&directory);

    assert!(store.report().recovered_from_corrupt);
    let backup = store
        .report()
        .corrupt_backup
        .clone()
        .expect("the bad file is kept");
    assert!(backup.exists());
    assert_eq!(
        std::fs::read_to_string(&backup).unwrap(),
        "not json, just text"
    );
    assert_eq!(
        store.get("playlist/unsaved_changes"),
        json!("ask"),
        "the app starts on the defaults",
    );

    let snapshot = snapshot_json(&store);
    assert_eq!(snapshot["recoveredFromCorrupt"], json!(true));
    assert!(
        snapshot["warning"].as_str().unwrap().contains("not JSON"),
        "the snapshot carries the warning the shell shows: {snapshot}",
    );

    store
        .set("playlist/save_window", json!(true))
        .expect("a valid write after recovery");
    assert_eq!(read_settings(&directory)["playlist/save_window"], json!(true));
    assert_eq!(
        Store::open(&directory).get("playlist/save_window"),
        json!(true),
        "the next launch reads the recovered file",
    );

    std::fs::remove_dir_all(&directory).ok();
}

#[test]
fn a_corrupt_backup_never_overwrites_an_earlier_one() {
    let directory = temp_dir("backups");

    for text in ["{", "[]", "0"] {
        std::fs::write(directory.join(SETTINGS_FILE), text).unwrap();
        let store = Store::open(&directory);
        assert!(store.report().corrupt_backup.is_some());
    }

    let backups = std::fs::read_dir(&directory)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().contains(".corrupt-"))
        .count();
    assert_eq!(backups, 3, "three bad files, three backups");

    std::fs::remove_dir_all(&directory).ok();
}

#[test]
fn a_failed_write_keeps_the_last_known_good_value_on_disk_and_in_memory() {
    let directory = temp_dir("write-failure");
    let mut store = Store::open(&directory);
    store.set("video_defaults/volume", json!(0.5)).unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let good = std::fs::read_to_string(directory.join(SETTINGS_FILE)).unwrap();
        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o555)).unwrap();

        let error = store.set("video_defaults/volume", json!(0.9)).unwrap_err();
        assert!(error.contains("could not save"), "{error}");
        assert_eq!(store.get("video_defaults/volume"), json!(0.5));
        assert_eq!(
            std::fs::read_to_string(directory.join(SETTINGS_FILE)).unwrap(),
            good,
        );

        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    store.set("video_defaults/volume", json!(0.9)).unwrap();
    assert_eq!(Store::open(&directory).get("video_defaults/volume"), json!(0.9));

    std::fs::remove_dir_all(&directory).ok();
}

#[test]
fn an_out_of_range_or_wrong_typed_value_is_refused() {
    let directory = temp_dir("validation");
    let mut store = Store::open(&directory);

    for (key, value) in [
        ("video_defaults/rate", json!(0.05)),
        ("video_defaults/rate", json!("faster")),
        ("video_defaults/volume_max", json!(125)),
        ("video_defaults/cell_view_mode", json!("cover")),
        ("video_defaults/end_action", json!("explode")),
        ("playlist/unsaved_changes", json!("maybe")),
        ("player/keymap", json!({"x": "mod+k"})),
        ("no/such/setting", json!(true)),
        ("recent_list_videos", json!([{"path": 1}])),
    ] {
        let error = store
            .set(key, value.clone())
            .expect_err("must be refused");
        assert!(!error.is_empty(), "{key} = {value} has a reason");
    }

    assert_eq!(store.get("video_defaults/rate"), json!(1.0));
    assert!(
        !directory.join(SETTINGS_FILE).exists(),
        "a refused value never creates the file",
    );

    std::fs::remove_dir_all(&directory).ok();
}

#[test]
fn the_recent_lists_persist_newest_first_and_capped() {
    let directory = temp_dir("recent");
    let mut store = Store::open(&directory);

    let files: Vec<RecentEntry> = (0..25)
        .map(|index| RecentEntry::new(format!("/media/{index}.mp4"), index))
        .collect();
    store.add_recent(RecentKind::Videos, files).unwrap();
    store
        .add_recent(
            RecentKind::Playlists,
            vec![RecentEntry::new("/lists/a.gpls", 1)],
        )
        .unwrap();

    let reopened = Store::open(&directory);
    let videos = reopened.recent(RecentKind::Videos);
    assert_eq!(videos.len(), 20, "the persisted cap is 20");
    assert_eq!(videos.paths()[0], "/media/0.mp4");
    assert_eq!(
        reopened.recent(RecentKind::Playlists).paths(),
        ["/lists/a.gpls"],
    );

    let mut store = reopened;
    let list = store
        .add_recent(
            RecentKind::Videos,
            vec![RecentEntry::new("/media/24.mp4", 24)],
        )
        .unwrap();
    assert_eq!(list.paths()[0], "/media/24.mp4");
    assert_eq!(list.paths().len(), 20);
    assert!(
        !list.paths().contains(&"/media/19.mp4".to_owned()),
        "the oldest entry left the list",
    );

    std::fs::remove_dir_all(&directory).ok();
}

#[test]
fn the_data_directory_resolution_honours_the_cli_then_the_env_then_the_host() {
    assert_eq!(
        Store::resolve_data_dir(Some("/cli"), Some("/env"), Some("/host")),
        Some(PathBuf::from("/cli")),
    );
    assert_eq!(
        Store::resolve_data_dir(Some(""), Some("/env"), Some("/host")),
        Some(PathBuf::from("/env")),
    );
    assert_eq!(
        Store::resolve_data_dir(None, None, Some("/host")),
        Some(PathBuf::from("/host")),
    );
    assert_eq!(Store::resolve_data_dir(None, None, None), None);
}

#[test]
fn the_defaults_are_typed_and_sparse() {
    let settings = AppSettings::new();
    assert_eq!(settings.rate(), 1.0);
    assert_eq!(settings.volume(), 1.0);
    assert_eq!(settings.volume_max(), 100);
    assert_eq!(
        settings.unsaved_changes(),
        player_core::playlist::enums::UnsavedChangesMode::Ask,
    );
    assert!(settings.stored().is_empty());

    assert_eq!(
        settings.get("playlist/overlay_show"),
        json!("pointer"),
        "the overlay defaults are upstream's",
    );
    assert_eq!(settings.get("playlist/overlay_delayed"), json!(true));
    assert_eq!(settings.get("playlist/overlay_delay"), json!(0.3));
    assert_eq!(settings.get("playlist/seek_step_short"), json!(5.0));
    assert_eq!(settings.get("playlist/seek_step_long"), json!(30.0));
}
