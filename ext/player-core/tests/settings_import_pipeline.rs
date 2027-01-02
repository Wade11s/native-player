//! End-to-end legacy settings import (issue #24): discover a candidate in a
//! **temporary** home, analyze the committed real-Qt fixtures, apply to a
//! temporary data directory, and prove the file-level guarantees.
//!
//! Everything here uses `std::env::temp_dir()` and explicit paths: no test
//! touches the user's real `~/Library/Preferences`, real
//! `~/Library/Application Support/GridPlayer`, real `settings.json` or the real
//! clipboard. Applying goes through `LegacyImport.apply_import`, which uses the
//! settings store's one atomic writer.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use player_core::settings_import::bridge::LegacyImport;
use serde_json::{Value, json};

fn temp_dir(tag: &str) -> PathBuf {
    let unique = format!(
        "np-i24-pipeline-{}-{tag}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or_default()
    );
    let path = std::env::temp_dir().join(unique);
    std::fs::create_dir_all(&path).expect("temp dir");
    path
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(format!(
        "{}/tests/fixtures/legacy_settings/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
}

fn parse(text: String) -> Value {
    serde_json::from_str(&text).expect("a JSON envelope")
}

/// Copy a committed fixture into a fake GridPlayer home, as a user's file would
/// be, without ever reading or writing the real one.
fn seed_gridplayer_home(home: &Path, fixture_name: &str) -> PathBuf {
    let directory = home.join("Library/Application Support/GridPlayer");
    std::fs::create_dir_all(&directory).expect("gridplayer dir");
    let target = directory.join("settings.ini");
    std::fs::copy(fixture(fixture_name), &target).expect("copy the fixture");
    target
}

#[test]
fn discover_then_analyze_then_apply_imports_the_real_qt_ini() {
    let home = temp_dir("home");
    let data_dir = temp_dir("data");
    let legacy_path = seed_gridplayer_home(&home, "settings.ini");

    let discovered = parse(LegacyImport::discover(
        home.display().to_string(),
        String::new(),
        String::new(),
        String::new(),
    ));
    let candidates = discovered["candidates"].as_array().expect("candidates");
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0]["kind"], json!("ini"));
    assert_eq!(candidates[0]["origin"], json!("macOS application support"));
    assert_eq!(
        candidates[0]["path"].as_str().unwrap().replace('\\', "/"),
        legacy_path.display().to_string().replace('\\', "/")
    );

    let plan = parse(LegacyImport::analyze(legacy_path.display().to_string()));
    assert_eq!(plan["ok"], json!(true));
    assert_eq!(plan["settings"]["playlist/grid_rows"], json!(2));
    assert_eq!(plan["settings"]["playlist/grid_cols"], json!(4));
    assert_eq!(plan["settings"]["playlist/grid_mode"], json!("auto_cols"));
    assert_eq!(plan["settings"]["playlist/overlay_show"], json!("always"));
    assert_eq!(plan["settings"]["playlist/overlay_timeout"], json!(5));
    assert_eq!(plan["settings"]["playlist/seek_step_short"], json!(3.0));
    assert_eq!(plan["settings"]["video_defaults/rate"], json!(1.5));
    assert_eq!(plan["settings"]["video_defaults/volume"], json!(1.25));
    assert_eq!(plan["settings"]["video_defaults/volume_max"], json!(150));
    assert_eq!(plan["settings"]["video_defaults/subtitle_font"], json!("Helvetica"));
    assert_eq!(plan["settings"]["video_defaults/subtitle_size"], json!(120));
    // A `#`-prefixed colour survives the whole pipeline: not a comment line,
    // not truncated, still the exact value the text setting accepts (L5).
    assert_eq!(plan["settings"]["video_defaults/subtitle_color"], json!("#ffcc00"));
    assert_eq!(plan["settings"]["player/language"], json!("zh_CN"));
    // Every proposed setting is one the store knows (and would accept).
    for key in plan["settings"].as_object().expect("settings").keys() {
        assert!(
            player_core::settings::schema::is_known(key),
            "{key} must be a known setting"
        );
    }
    // The issue's safety rule: no mpv driver option is ever proposed.
    assert!(!plan["settings"].as_object().expect("settings").contains_key("player/mpv_output"));
    assert!(!plan["settings"].as_object().expect("settings").contains_key("player/video_driver"));

    let applied = parse(LegacyImport::apply_import(
        data_dir.display().to_string(),
        plan["settings"].to_string(),
        json!({"playback.playPause": ["mod+space"]}).to_string(),
        legacy_path.display().to_string(),
    ));
    assert_eq!(applied["ok"], json!(true));
    assert_eq!(applied["backupPath"], json!(null));

    let settings: Value = serde_json::from_str(
        &std::fs::read_to_string(data_dir.join("settings.json")).expect("settings.json"),
    )
    .expect("settings JSON");
    assert_eq!(settings["playlist/grid_rows"], json!(2));
    assert_eq!(settings["player/keymap"]["playback.playPause"], json!(["mod+space"]));

    let offered = parse(LegacyImport::offered_state(data_dir.display().to_string()));
    assert_eq!(offered["offered"], json!(true));
    assert_eq!(offered["decision"], json!("imported"));
    assert_eq!(offered["source"], json!(legacy_path.display().to_string()));

    std::fs::remove_dir_all(&home).expect("cleanup home");
    std::fs::remove_dir_all(&data_dir).expect("cleanup data");
}

#[test]
fn a_manual_import_backs_up_existing_settings_and_keeps_the_old_file_on_failure() {
    let data_dir = temp_dir("manual");
    let legacy_path = fixture("settings.ini");
    let original = "{\"playlist/grid_rows\": 6}\n";
    std::fs::write(data_dir.join("settings.json"), original).expect("seed settings");

    let plan = parse(LegacyImport::analyze(legacy_path.display().to_string()));
    let applied = parse(LegacyImport::apply_import(
        data_dir.display().to_string(),
        plan["settings"].to_string(),
        String::new(),
        legacy_path.display().to_string(),
    ));

    assert_eq!(applied["ok"], json!(true));
    assert_eq!(
        std::fs::read_to_string(data_dir.join("settings.json.pre-import-backup")).expect("backup"),
        original
    );

    // A corrupt plan from the shell changes nothing, backup included.
    let before = std::fs::read_to_string(data_dir.join("settings.json")).expect("settings");
    let refused = parse(LegacyImport::apply_import(
        data_dir.display().to_string(),
        json!({"player/mpv_output": "gpu"}).to_string(),
        String::new(),
        legacy_path.display().to_string(),
    ));
    assert_eq!(refused["ok"], json!(false));
    assert_eq!(
        std::fs::read_to_string(data_dir.join("settings.json")).expect("settings"),
        before
    );

    std::fs::remove_dir_all(&data_dir).expect("cleanup");
}

#[test]
fn start_fresh_is_remembered_so_the_prompt_never_returns() {
    let data_dir = temp_dir("fresh");

    assert!(!LegacyImport::settings_exists(data_dir.display().to_string()));
    assert_eq!(
        parse(LegacyImport::offered_state(data_dir.display().to_string()))["offered"],
        json!(false)
    );

    let marked = parse(LegacyImport::mark_offered(
        data_dir.display().to_string(),
        "start_fresh".to_owned(),
        String::new(),
    ));
    assert_eq!(marked["offered"], json!(true));
    assert_eq!(marked["decision"], json!("start_fresh"));

    // A fresh controller reading the same directory sees "already offered".
    assert_eq!(
        parse(LegacyImport::offered_state(data_dir.display().to_string()))["decision"],
        json!("start_fresh")
    );

    std::fs::remove_dir_all(&data_dir).expect("cleanup");
}

#[test]
fn the_binary_plist_candidate_imports_with_its_native_format_keys() {
    let home = temp_dir("plist-home");
    let preferences = home.join("Library/Preferences");
    std::fs::create_dir_all(&preferences).expect("prefs");
    let target = preferences.join("com.vzhd1701.GridPlayer.plist");
    std::fs::copy(fixture("qsettings_native.bin.plist"), &target).expect("copy");

    let discovered = parse(LegacyImport::discover(
        home.display().to_string(),
        String::new(),
        String::new(),
        String::new(),
    ));
    let candidates = discovered["candidates"].as_array().expect("candidates");
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0]["kind"], json!("plist"));
    assert_eq!(
        candidates[0]["origin"],
        json!("macOS preferences plist (reverse-DNS domain)")
    );

    let plan = parse(LegacyImport::analyze(target.display().to_string()));
    assert_eq!(plan["source"]["kind"], json!("plist"));
    assert_eq!(plan["settings"]["player/color_scheme"], json!("light"));
    assert_eq!(plan["settings"]["playlist/grid_rows"], json!(2));

    std::fs::remove_dir_all(&home).expect("cleanup");
}

#[test]
fn a_cjk_subtitle_font_survives_migrate_map_validate_and_apply() {
    // H1 end to end: a zh_CN GridPlayer user's non-ASCII font name is real Qt
    // INI output (`qt_utf8.ini`, raw UTF-8 on disk), is renamed by
    // `migrate::RENAMES` (`subtitles/font` → `video_defaults/subtitle_font`),
    // mapped and validated, and lands in `settings.json` exactly — never as the
    // Latin-1 mojibake a byte-to-`char` cast produced.
    let data_dir = temp_dir("utf8");
    let legacy_path = fixture("qt_utf8.ini");

    let plan = parse(LegacyImport::analyze(legacy_path.display().to_string()));
    assert_eq!(plan["ok"], json!(true));
    assert_eq!(plan["settings"]["video_defaults/subtitle_font"], json!("思源黑体"));
    assert_eq!(plan["settings"]["video_defaults/subtitle_color"], json!("#ffcc00"));

    for (key, value) in plan["settings"].as_object().expect("settings") {
        assert!(player_core::settings::schema::is_known(key), "{key}");
        player_core::settings::schema::validate(key, value)
            .unwrap_or_else(|reason| panic!("{key}: {reason}"));
    }

    // `screenshots/dir` and `misc/label` have no NativePlayer setting; they are
    // reported with their value intact, not silently corrupt or dropped.
    let unmapped = plan["unmapped"].as_array().expect("unmapped");
    assert!(unmapped.iter().any(|entry| entry["key"] == json!("screenshots/dir")));
    assert!(unmapped.iter().any(|entry| entry["key"] == json!("misc/label")));

    let applied = parse(LegacyImport::apply_import(
        data_dir.display().to_string(),
        plan["settings"].to_string(),
        String::new(),
        legacy_path.display().to_string(),
    ));
    assert_eq!(applied["ok"], json!(true));

    let settings: Value = serde_json::from_str(
        &std::fs::read_to_string(data_dir.join("settings.json")).expect("settings.json"),
    )
    .expect("settings JSON");
    assert_eq!(settings["video_defaults/subtitle_font"], json!("思源黑体"));
    assert_eq!(settings["video_defaults/subtitle_color"], json!("#ffcc00"));
    assert!(
        !settings.to_string().contains('æ'),
        "no value may hold Latin-1 mojibake: {settings}"
    );

    std::fs::remove_dir_all(&data_dir).expect("cleanup");
}

#[test]
fn the_user_data_dir_override_wins_over_the_application_support_candidate() {
    let home = temp_dir("override-home");
    let override_dir = temp_dir("override-data");
    std::fs::copy(fixture("settings.ini"), override_dir.join("settings.ini")).expect("copy");
    seed_gridplayer_home(&home, "settings.ini");

    let discovered = parse(LegacyImport::discover(
        home.display().to_string(),
        override_dir.display().to_string(),
        String::new(),
        String::new(),
    ));
    let candidates = discovered["candidates"].as_array().expect("candidates");
    assert_eq!(candidates.len(), 2);
    assert_eq!(candidates[0]["origin"], json!("--user-data-dir"));
    assert_eq!(candidates[1]["origin"], json!("macOS application support"));

    std::fs::remove_dir_all(&home).expect("cleanup home");
    std::fs::remove_dir_all(&override_dir).expect("cleanup data");
}
