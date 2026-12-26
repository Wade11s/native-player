//! Reading a Qt `QSettings` **NativeFormat** plist (XML or binary).
//!
//! The `plist` crate parses both encodings from a byte cursor — no Python, no
//! Qt, no `cfprefsd` (`defaults read` is never run: it would ask a cached
//! preference daemon instead of the file the user pointed at).
//!
//! # Key layout (verified against real PyQt6 output)
//!
//! Qt's macOS plist backend writes each `QSettings` **group as a dot** in one
//! flat top-level key: `playlist/grid_rows` becomes `playlist.grid_rows`
//! (fixture `tests/fixtures/legacy_settings/qsettings_native.bin.plist`). A
//! nested dictionary (a `QVariantMap`, or a hand-made file) flattens the other
//! way, as `parent/child`. Both are handled here:
//!
//! - a key containing `/` is already a `QSettings` path;
//! - a key whose first dot follows one of upstream's group names becomes
//!   `group/rest` (dots in the rest are group separators too);
//! - anything else is kept verbatim and reported as unmapped later.
//!
//! # Values
//!
//! Strings, booleans, integers, reals and arrays map straight to JSON. A
//! `Data` payload that is printable UTF-8 becomes a string (Qt sometimes stores
//! a JSON string in a `QByteArray`); other data, a `Date` and a `Uid` are
//! reported in the skipped list with their key, never decoded lossily.

use std::collections::BTreeMap;
use std::io::Cursor;

use serde_json::Value;

/// The groups upstream's `_default_settings` uses, and therefore the prefixes
/// Qt's plist backend joins with a dot.
const KNOWN_GROUPS: &[&str] = &[
    "cache",
    "cookies",
    "internal",
    "last_playlist",
    "logging",
    "misc",
    "network",
    "player",
    "playlist",
    "recent_list_playlists",
    "recent_list_videos",
    "screenshots",
    "sponsorblock",
    "streaming",
    "subtitles",
    "video_defaults",
];

/// What reading one plist found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlistDocument {
    /// The flat `group/key` entries, sorted.
    pub entries: BTreeMap<String, Value>,
    /// Values that cannot become a setting, as `key=reason`, sorted.
    pub skipped: Vec<String>,
}

/// Read XML or binary plist bytes into flat `group/key` entries.
pub fn read(bytes: &[u8]) -> Result<PlistDocument, String> {
    let value = plist::Value::from_reader(Cursor::new(bytes))
        .map_err(|error| format!("not a readable property list: {error}"))?;

    let plist::Value::Dictionary(root) = value else {
        return Err("the property list's root is not a dictionary".to_owned());
    };

    let mut document = PlistDocument::default();
    for (key, value) in root.into_iter() {
        flatten(&normalise_key(&key), &value, &mut document);
    }

    document.skipped.sort();
    Ok(document)
}

/// Flatten one plist value under its `QSettings` path.
fn flatten(path: &str, value: &plist::Value, document: &mut PlistDocument) {
    match value {
        plist::Value::Dictionary(dictionary) => {
            for (key, value) in dictionary.into_iter() {
                flatten(&format!("{path}/{key}"), value, document);
            }
        }
        other => match convert(other) {
            Ok(value) => {
                document.entries.insert(path.to_owned(), value);
            }
            Err(reason) => document.skipped.push(format!("{path}={reason}")),
        },
    }
}

/// The `QSettings` path of a plist key: `[group] key` → `group.key`.
fn normalise_key(key: &str) -> String {
    if key.contains('/') {
        return key.to_owned();
    }

    let Some((head, rest)) = key.split_once('.') else {
        return key.to_owned();
    };

    if KNOWN_GROUPS.contains(&head) && !rest.is_empty() {
        format!("{head}/{}", rest.replace('.', "/"))
    } else {
        key.to_owned()
    }
}

/// One plist value as JSON, or why it has no setting shape.
fn convert(value: &plist::Value) -> Result<Value, &'static str> {
    Ok(match value {
        plist::Value::String(text) => Value::String(text.clone()),
        plist::Value::Boolean(flag) => Value::Bool(*flag),
        plist::Value::Integer(number) => {
            if let Some(signed) = number.as_signed() {
                Value::from(signed)
            } else if let Some(unsigned) = number.as_unsigned() {
                Value::from(unsigned)
            } else {
                return Err("an integer outside the 64-bit range");
            }
        }
        plist::Value::Real(real) => Value::from(*real),
        plist::Value::Array(items) => {
            let mut converted = Vec::with_capacity(items.len());
            for item in items {
                converted.push(convert(item).map_err(|_| "an array with an unusable item")?);
            }
            Value::Array(converted)
        }
        plist::Value::Dictionary(dictionary) => {
            let mut map = serde_json::Map::new();
            for (key, item) in dictionary.into_iter() {
                map.insert(
                    key.clone(),
                    convert(item).map_err(|_| "a dictionary with an unusable item")?,
                );
            }
            Value::Object(map)
        }
        plist::Value::Data(bytes) => match String::from_utf8(bytes.clone()) {
            Ok(text) if is_text(&text) => Value::String(text),
            _ => return Err("a data payload that is not printable UTF-8"),
        },
        plist::Value::Date(_) => return Err("a date"),
        plist::Value::Uid(_) => return Err("a UID"),
        // `plist::Value` is non-exhaustive; a future plist type has no
        // setting shape and is reported instead of guessed.
        _ => return Err("an unsupported property-list value"),
    })
}

fn is_text(text: &str) -> bool {
    text.chars()
        .all(|ch| ch == '\n' || ch == '\r' || ch == '\t' || !ch.is_control())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture(name: &str) -> PlistDocument {
        let path = format!(
            "{}/tests/fixtures/legacy_settings/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        let bytes = std::fs::read(&path).expect("fixture");
        read(&bytes).expect("a readable plist")
    }

    #[test]
    fn reads_the_real_binary_native_format_fixture() {
        let document = fixture("qsettings_native.bin.plist");

        // Real Qt macOS output joins the group with a dot.
        assert_eq!(document.entries["player/color_scheme"], json!("light"));
        assert_eq!(document.entries["playlist/grid_rows"], json!(2));
        assert_eq!(
            document.entries["playlist/disable_mouse_click_events"],
            json!(true)
        );
        assert_eq!(
            document.entries["playlist/overlay_marks_shown"],
            json!(["paused", "loud"])
        );
        assert_eq!(document.entries["video_defaults/rate"], json!(1.5));
        assert_eq!(document.entries["video_defaults/volume_max"], json!(150));
        assert_eq!(
            document.entries["player/keymap"],
            json!(r#"{"Play / Pause": ["Ctrl+Space"]}"#)
        );
        assert!(document.skipped.is_empty());
    }

    #[test]
    fn the_xml_fixture_reads_to_the_same_entries_as_the_binary_one() {
        assert_eq!(fixture("qsettings_native.xml.plist"), fixture("qsettings_native.bin.plist"));
    }

    #[test]
    fn flattens_nested_dictionaries_and_keeps_flat_slash_keys() {
        let xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>playlist</key><dict><key>grid_rows</key><integer>4</integer></dict>
<key>video_defaults/rate</key><real>1.5</real>
<key>unknown.thing</key><string>x</string>
</dict></plist>"#;

        let document = read(xml).expect("readable");

        assert_eq!(document.entries["playlist/grid_rows"], json!(4));
        assert_eq!(document.entries["video_defaults/rate"], json!(1.5));
        // A prefix that is not an upstream group stays as Qt wrote it.
        assert_eq!(document.entries["unknown.thing"], json!("x"));
    }

    #[test]
    fn data_dates_and_uids_are_reported_not_lossily_decoded() {
        let xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>internal/blob</key><data>eyJ4IjoxfQ==</data>
<key>internal/date</key><date>2024-01-02T03:04:05Z</date>
<key>internal/uid</key><string>plain</string>
</dict></plist>"#;

        let document = read(xml).expect("readable");
        assert_eq!(document.entries["internal/blob"], json!(r#"{"x":1}"#));
        assert_eq!(document.entries["internal/uid"], json!("plain"));
        assert_eq!(document.skipped.len(), 1);
        assert!(document.skipped[0].starts_with("internal/date="));
    }

    #[test]
    fn a_non_dictionary_root_is_an_error_not_a_panic() {
        assert!(read(b"not a plist at all").is_err());
        assert!(read(br#"<?xml version="1.0"?><plist version="1.0"><array/></plist>"#).is_err());
    }
}
