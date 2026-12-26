//! Bookmark backups in upstream's `FileBookmarks` shape (P3.5, issue #29).
//!
//! The export/import pair is checked for the three tolerances upstream's
//! Pydantic models have, and for the exact JSON keys the shape carries:
//!
//! - a colour that is not `#rrggbb` degrades to `null`, keeping the bookmark;
//! - one broken bookmark (`time_ms: -1`) costs itself only;
//! - a file's bookmarks are first to last with one per place, the first at a
//!   place winning;
//! - a top-level value that is not an array is a clean error;
//! - entries that are not file objects are counted as rejected.

use player_core::media_lists::{
    export_bookmarks_json, file_bookmarks, parse_bookmarks_import,
};
use player_core::playlist::model::Bookmark;

fn bookmark(time_ms: i64, name: Option<&str>, color: Option<&str>) -> Bookmark {
    Bookmark {
        time_ms,
        name: name.map(str::to_owned),
        color: color.map(str::to_owned),
        extra: Default::default(),
    }
}

/// The exported document has upstream's exact fields, and reading it back
/// gives the same bookmarks.
#[test]
fn export_and_import_round_trip() {
    let entries = vec![
        file_bookmarks(
            "/media/film.mkv",
            None,
            vec![
                bookmark(30_000, Some("End"), None),
                bookmark(12_000, Some("Intro"), Some("#FF0000")),
            ],
        ),
        file_bookmarks(
            "https://example.com/v.mp4",
            Some(uuid::Uuid::parse_str("b7f9f6b0-5a3e-4e3e-9f43-0d9f7f1c2b11").unwrap()),
            vec![bookmark(1_000, None, None)],
        ),
    ];

    let text = export_bookmarks_json(&entries);
    let value: serde_json::Value = serde_json::from_str(&text).expect("the backup is JSON");
    let files = value.as_array().expect("an array of files");

    assert_eq!(files.len(), 2);
    assert_eq!(files[0]["uri"], "/media/film.mkv");
    assert_eq!(files[0]["cell"], serde_json::Value::Null);
    // First to last, the colour lowercased.
    assert_eq!(files[0]["bookmarks"][0]["time_ms"], 12_000);
    assert_eq!(files[0]["bookmarks"][0]["name"], "Intro");
    assert_eq!(files[0]["bookmarks"][0]["color"], "#ff0000");
    assert_eq!(files[0]["bookmarks"][1]["time_ms"], 30_000);
    assert_eq!(files[1]["cell"], "b7f9f6b0-5a3e-4e3e-9f43-0d9f7f1c2b11");

    let keys: Vec<String> = files[0]
        .as_object()
        .expect("an object")
        .keys()
        .cloned()
        .collect();
    // `serde_json`'s maps are ordered; the fields are upstream's three, and
    // `cell` is written even as `null`.
    assert_eq!(keys, vec!["bookmarks", "cell", "uri"], "upstream's three fields");

    let imported = parse_bookmarks_import(&text).expect("the backup reads");

    assert_eq!(imported.entries.len(), 2);
    assert_eq!(imported.rejected_files, 0);
    assert_eq!(imported.dropped_bookmarks, 0);
    assert_eq!(imported.entries[0].bookmarks.len(), 2);
    assert_eq!(
        imported.entries[0]
            .bookmarks
            .iter()
            .map(|bookmark| bookmark.time_ms)
            .collect::<Vec<_>>(),
        vec![12_000, 30_000]
    );
}

/// A hand-edited backup: a bad colour costs the colour, a bad `time_ms` costs
/// that one bookmark, and the rest of the file survives.
#[test]
fn broken_bookmarks_are_dropped_one_at_a_time() {
    let text = r##"[
      {"uri": "/media/film.mkv", "cell": null, "bookmarks": [
        {"time_ms": 1000, "name": "Kept", "color": "not a colour"},
        {"time_ms": -1, "name": "Broken", "color": null},
        {"time_ms": 2000, "name": "Also kept", "color": "#00FF00"},
        {"time_ms": "abc", "name": "Broken too"},
        {"time_ms": 2500, "name": "Bad colour too", "color": "#abc"}
      ]},
      "not a file",
      {"uri": "/media/other.mkv", "bookmarks": [{"time_ms": 500}]}
    ]"##;

    let imported = parse_bookmarks_import(text).expect("the backup reads");

    assert_eq!(imported.entries.len(), 2);
    assert_eq!(imported.rejected_files, 1, "the string is not a file");
    assert_eq!(imported.dropped_bookmarks, 2, "two broken bookmarks");

    let first = &imported.entries[0];
    assert_eq!(first.bookmarks.len(), 3);
    assert_eq!(first.bookmarks[0].time_ms, 1_000);
    assert_eq!(first.bookmarks[0].color, None, "the colour degraded");
    assert_eq!(first.bookmarks[1].time_ms, 2_000);
    assert_eq!(first.bookmarks[1].color.as_deref(), Some("#00ff00"));
    assert_eq!(first.bookmarks[2].color, None, "#abc is not #rrggbb");

    assert_eq!(imported.entries[1].uri, "/media/other.mkv");
    assert_eq!(imported.entries[1].cell, None);
    assert_eq!(imported.entries[1].bookmarks.len(), 1);
}

/// Two bookmarks at one place: the first in the file wins (upstream
/// `in_order`), and the result is sorted by time.
#[test]
fn one_bookmark_per_place_keeps_the_first() {
    let text = r#"[
      {"uri": "/media/film.mkv", "bookmarks": [
        {"time_ms": 5000, "name": "First"},
        {"time_ms": 1000, "name": "Only"},
        {"time_ms": 5000, "name": "Second"}
      ]}
    ]"#;

    let imported = parse_bookmarks_import(text).expect("the backup reads");

    let bookmarks = &imported.entries[0].bookmarks;
    assert_eq!(bookmarks.len(), 2);
    assert_eq!(bookmarks[0].time_ms, 1_000);
    assert_eq!(bookmarks[1].time_ms, 5_000);
    assert_eq!(bookmarks[1].name.as_deref(), Some("First"));
}

/// A top-level value that is not an array is a clean error, not a panic and
/// not a partial import.
#[test]
fn a_non_array_backup_is_rejected_cleanly() {
    for text in ["{}", "not json at all", "", "null"] {
        let error = parse_bookmarks_import(text).expect_err("not a backup");
        assert!(!error.reason.is_empty(), "{text:?} has a reason");
    }
}

/// The backup the Python parity script validates against real upstream
/// `FileBookmarks`, exactly as this exporter writes it.
#[test]
fn the_backup_fixture_is_what_the_exporter_writes() {
    let entries = vec![
        file_bookmarks(
            "/media/film.mkv",
            None,
            vec![
                bookmark(30_000, Some("End"), None),
                bookmark(12_000, Some("Intro"), Some("#FF0000")),
            ],
        ),
        file_bookmarks(
            "https://example.com/v.mp4",
            Some(uuid::Uuid::parse_str("b7f9f6b0-5a3e-4e3e-9f43-0d9f7f1c2b11").unwrap()),
            vec![bookmark(1_000, None, None)],
        ),
    ];

    let text = export_bookmarks_json(&entries);

    if std::env::var("NP_I29_WRITE_FIXTURES").is_ok() {
        std::fs::write(
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/lists/sample_bookmarks_backup.json"),
            &text,
        )
        .expect("the fixture writes");
    }

    assert_eq!(
        text,
        include_str!("fixtures/lists/sample_bookmarks_backup.json"),
        "the backup fixture is the exporter's own output"
    );
}
