//! The legacy settings golden oracle (issue #24): all 214 upstream migration
//! cases, over both a typed `QSettings` map and **real INI text**.
//!
//! Fixture: `tests/fixtures/settings/legacy_settings_oracle.json` (93,490 bytes,
//! sha256 `cd34b704c95e6f2316d0a1d416dfca86b489935a30db1db1e8835198fb646292`),
//! copied byte-identical from the generator's output; its README is committed
//! beside it as `legacy_settings_oracle_README.md` because
//! `tests/fixtures/settings/README.md` belongs to issue #15. Source: upstream
//! `vzhd1701/gridplayer` commit `0d395209d6a59a98c64019ab0fbe92d147602f83`,
//! `gridplayer/settings.py:433-646`.
//!
//! Two independent runs, because they catch different mistakes:
//!
//! 1. **Typed map** — the oracle's own `input_ini` (JSON scalars, objects for
//!    the keymap) through [`player_core::settings_import::migrate::migrate`],
//!    compared to `expected_output_ini` exactly, then migrated again and
//!    compared to `second_run_output` (idempotency).
//! 2. **INI text** — the same input rendered with Qt's INI conventions
//!    (`[section]`, `%`/`\` key escapes, quoted strings, comma lists, model
//!    values as JSON strings), parsed by
//!    [`player_core::settings_import::ini::parse`], decoded by
//!    `decode_json_settings`, migrated, and compared to the oracle's expected
//!    output normalized to Qt's storage shape (booleans as `true`/`false`,
//!    numbers as text). This is the path a real file takes.
//!
//! The test asserts the fixture holds **214** cases and consumes every one.

use std::collections::BTreeMap;

use player_core::settings_import::decode_json_settings;
use player_core::settings_import::ini;
use player_core::settings_import::migrate::migrate;
use serde_json::{Value, json};

/// The oracle fixture, parsed.
fn oracle() -> Value {
    let path = format!(
        "{}/tests/fixtures/settings/legacy_settings_oracle.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).expect("the oracle fixture");
    serde_json::from_str(&text).expect("the oracle fixture is JSON")
}

fn as_map(value: &Value) -> BTreeMap<String, Value> {
    serde_json::from_value(value.clone()).expect("an object")
}

/// What Qt stores in an INI file for a typed JSON value.
fn storage_shape(value: &Value) -> Value {
    match value {
        Value::Bool(flag) => Value::from(if *flag { "true" } else { "false" }),
        Value::Number(number) => Value::from(number.to_string()),
        other => other.clone(),
    }
}

fn migrate_once(mut entries: BTreeMap<String, Value>) -> BTreeMap<String, Value> {
    migrate(&mut entries);
    entries
}

#[test]
fn the_oracle_is_the_pinned_214_case_fixture() {
    let oracle = oracle();
    assert_eq!(
        oracle["upstream_commit"],
        json!("0d395209d6a59a98c64019ab0fbe92d147602f83")
    );
    assert_eq!(oracle["renames_map"].as_object().expect("renames").len(), 18);
    assert_eq!(
        oracle["removed_legacy_keys"],
        json!(["internal/opaque_hw_overlay"])
    );

    let cases = oracle["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 214, "every oracle case must be consumed");
}

#[test]
fn every_oracle_case_migrates_and_is_idempotent_on_the_typed_map() {
    let oracle = oracle();
    let cases = oracle["cases"].as_array().expect("cases");
    let mut consumed = 0;

    for case in cases {
        let name = case["name"].as_str().expect("a case name");
        let input = as_map(&case["input_ini"]);
        let expected = case["expected_output_ini"].clone();
        let second_expected = case["second_run_output"].clone();
        let idempotent = case["idempotent"].as_bool().expect("idempotent flag");

        let first = migrate_once(input);
        assert_eq!(
            Value::Object(first.clone().into_iter().collect()),
            expected,
            "case {name}: the first migration"
        );

        let second = migrate_once(first);
        assert_eq!(
            Value::Object(second.into_iter().collect()),
            second_expected,
            "case {name}: the second migration"
        );

        // The oracle's flag means the second run changes nothing.
        if idempotent {
            assert_eq!(
                Value::Object(
                    migrate_once(as_map(&case["expected_output_ini"]))
                        .into_iter()
                        .collect()
                ),
                case["expected_output_ini"],
                "case {name}: flagged idempotent but the second run differs"
            );
        }

        consumed += 1;
    }

    assert_eq!(consumed, 214);
}

#[test]
fn every_oracle_case_passes_through_real_qt_ini_text() {
    let oracle = oracle();
    let cases = oracle["cases"].as_array().expect("cases");
    let mut consumed = 0;

    for case in cases {
        let name = case["name"].as_str().expect("a case name");
        let input = as_map(&case["input_ini"]);

        // Render the oracle input as Qt INI text, then read it the way a real
        // file is read: sections → `group/key`, model values as JSON strings
        // decoded back into objects.
        let text = ini::render(&input);
        let mut parsed = ini::parse(&text).entries;
        decode_json_settings(&mut parsed);

        let expected_input: BTreeMap<String, Value> = input
            .iter()
            .map(|(key, value)| (key.clone(), storage_shape(value)))
            .collect();
        assert_eq!(parsed, expected_input, "case {name}: the INI text round trip");

        let migrated: BTreeMap<String, Value> = migrate_once(parsed)
            .iter()
            .map(|(key, value)| (key.clone(), storage_shape(value)))
            .collect();

        let expected_output: BTreeMap<String, Value> = as_map(&case["expected_output_ini"])
            .iter()
            .map(|(key, value)| (key.clone(), storage_shape(value)))
            .collect();
        assert_eq!(migrated, expected_output, "case {name}: the migrated INI map");

        consumed += 1;
    }

    assert_eq!(consumed, 214);
}

#[test]
fn a_real_qt_ini_file_with_its_sections_lands_on_the_expected_flat_keys() {
    // The committed PyQt6 fixture (generated by `generate_fixtures.py`) is the
    // format proof: groups become `group/key`, a string list stays a list and
    // the keymap's JSON string survives the round trip.
    let path = format!(
        "{}/tests/fixtures/legacy_settings/settings.ini",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).expect("the Qt fixture");
    let mut entries = ini::parse(&text).entries;

    assert_eq!(entries["playlist/grid_rows"], json!("2"));
    assert_eq!(entries["playlist/overlay_marks_shown"], json!(["paused", "loud"]));
    assert_eq!(entries["video_defaults/subtitle_size"], json!("120"));
    assert_eq!(entries["player/language"], json!("zh_CN"));
    // A `#` at the start of a value is a hex colour, not a comment: Qt wrote it
    // unquoted and the reader must not strip the line (review L5).
    assert_eq!(entries["video_defaults/subtitle_color"], json!("#ffcc00"));

    decode_json_settings(&mut entries);
    assert_eq!(
        entries["player/keymap"],
        json!({
            "Play / Pause": ["Ctrl+Space"],
            "View Mode Fill": ["Meta+Shift+F"],
            "Play [ALL]": ["Ctrl+Alt+P"],
            "Unknown Action From A Later Release": ["Ctrl+U"],
        })
    );
}

#[test]
fn a_real_qt_ini_file_keeps_non_ascii_and_punctuated_values_exactly() {
    // `qt_utf8.ini` is real PyQt6 `QSettings(IniFormat)` output for non-ASCII
    // **values** (review H1). Qt stores them as raw UTF-8 — no `\x`/`%U`
    // escapes — so the reader must decode the bytes as UTF-8, never as Latin-1:
    // a byte-to-`char` cast turns `思源黑体` into `æ\x80…` mojibake that would be
    // written into `settings.json`.
    let path = format!(
        "{}/tests/fixtures/legacy_settings/qt_utf8.ini",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).expect("the UTF-8 Qt fixture");
    let document = ini::parse(&text);

    assert_eq!(document.entries["subtitles/font"], json!("思源黑体"));
    assert_eq!(document.entries["subtitles/color"], json!("#ffcc00"));
    // A quoted value with an embedded `"`, and a quoted one with `;`, `#` and a
    // space: neither is truncated or unescaped wrongly.
    assert_eq!(document.entries["misc/label"], json!("字体 \"黑体\""));
    assert_eq!(document.entries["screenshots/dir"], json!("/tmp/a;b#c dir"));
    assert!(document.skipped.is_empty());

    // The mojibake the Latin-1 cast produced is gone from every value.
    for value in document.entries.values() {
        assert!(!value.to_string().contains('æ'), "{value} still holds mojibake");
    }
}
