//! Qt's `QSettings` INI dialect: the format upstream GridPlayer actually
//! writes on every platform (`gridplayer/settings.py:423-427`).
//!
//! Real Qt output (fixture `tests/fixtures/legacy_settings/settings.ini`,
//! produced by PyQt6 in `generate_fixtures.py`) shows every rule implemented
//! here:
//!
//! - sections are `[group]`, and a key inside one becomes `group/key`;
//! - in a **key**, `/` is written as a bare `\`, while a literal `\`, `%` and a
//!   space are percent-encoded (`%5C`, `%25`, `%20`) and non-ASCII text as
//!   `%U` plus four hex digits of a UTF-16 code unit;
//! - in a **value**, `"` and `\` are backslash-escaped and a value that
//!   contains a comma, a `;`, an `=` (or starts/ends with a space) is wrapped
//!   in double quotes; an unquoted value with a comma is a `QStringList`
//!   (`paused, loud`);
//! - a value's non-ASCII text is **raw UTF-8** on disk — a real PyQt6
//!   `QSettings(IniFormat)` writes `subtitle_font=思源黑体` and
//!   `mixed=Font Café 日本語 🎬` verbatim, with no `\x`/`%U` escapes; the only
//!   byte escapes Qt writes in a value are `\n`, `\r`, `\t`, `\0` for NUL and
//!   `\x` plus one or two hex digits for any other byte below `0x20` (Qt pads
//!   nothing, and escapes a hex digit that follows so the two cannot run
//!   together: `a` + `0x01` + `b` is written `a\x1\x62`). A string that holds
//!   a NUL is wrapped in `@String(...)`. Sixteen-bit `\x` code units never
//!   appear in
//!   an INI value: UTF-16 is what `@Variant(...)` blobs use, and those are
//!   reported and skipped;
//! - `@ByteArray(...)` holds bytes with the same escapes; a UTF-8 payload is
//!   decoded (Qt sometimes stores a JSON string in a `QByteArray`), anything
//!   else is reported, never corrupted;
//! - `@Variant(...)` (Qt's binary variant blob), `@Invalid()` and a
//!   `@String(...)` value (a string with a NUL in it) are reported and
//!   skipped, with the key list in the import report.
//!
//! A value whose bytes are not valid UTF-8 is skipped the same way, mirroring
//! the `@ByteArray` branch, so a legacy value can never reach `settings.json`
//! as mojibake.
//!
//! Root-level keys (Qt's `General` group) are written before the first section
//! header and are kept as bare keys; a `[General]` or `[%General]` section is
//! treated the same way, because either spelling means the same group.

use std::collections::BTreeMap;

use serde_json::Value;

/// What parsing one INI file found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct IniDocument {
    /// The flat `group/key` entries, in sorted order.
    pub entries: BTreeMap<String, Value>,
    /// Values that were stored in a form this reader cannot turn into a
    /// setting (a `@Variant` blob, invalid data, a non-UTF-8 `@ByteArray`).
    /// Each entry is `key=reason`, sorted, so the report is deterministic.
    pub skipped: Vec<String>,
}

/// Parse Qt INI text into flat `group/key` entries.
///
/// Never panics and never loses the rest of the file over one unusable value:
/// an unreadable value lands in [`IniDocument::skipped`] and parsing continues.
pub fn parse(text: &str) -> IniDocument {
    let mut document = IniDocument::default();
    let mut group = String::new();

    for raw_line in text.strip_prefix('\u{feff}').unwrap_or(text).lines() {
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim();

        if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('#') {
            continue;
        }

        if let Some(name) = trimmed.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
            let name = unescape_key(name.trim());
            group = if name == "General" || name == "%General" {
                String::new()
            } else {
                name
            };
            continue;
        }

        let Some((raw_key, raw_value)) = line.split_once('=') else {
            document
                .skipped
                .push(format!("{trimmed}=not a key=value line"));
            continue;
        };

        let key = join_key(&group, &unescape_key(raw_key.trim()));

        match parse_value(raw_value) {
            ParsedValue::Value(value) => {
                document.entries.insert(key, value);
            }
            ParsedValue::Skipped(reason) => document.skipped.push(format!("{key}={reason}")),
        }
    }

    document.skipped.sort();
    document
}

/// One parsed value, or why it could not be used.
enum ParsedValue {
    Value(Value),
    Skipped(&'static str),
}

fn join_key(group: &str, key: &str) -> String {
    if group.is_empty() {
        key.to_owned()
    } else {
        format!("{group}/{key}")
    }
}

/// Decode a Qt INI key: `%XX`, `%UXXXX`, and `\` standing for `/`.
fn unescape_key(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '\\' => out.push('/'),
            '%' => {
                // `%UXXXX` is one UTF-16 code unit; `%XX` is one byte.
                let mut digits = String::new();
                let wants_utf16 = chars.peek() == Some(&'U');

                if wants_utf16 {
                    digits.push(chars.next().unwrap_or('U'));
                }

                let wanted = if wants_utf16 { 4 } else { 2 };
                while digits.len() < wanted + usize::from(wants_utf16) {
                    match chars.peek().copied() {
                        Some(next) if next.is_ascii_hexdigit() => {
                            digits.push(next);
                            chars.next();
                        }
                        _ => break,
                    }
                }

                let hex = if wants_utf16 { &digits[1..] } else { digits.as_str() };
                let decoded = if hex.len() == wanted {
                    u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
                } else {
                    None
                };

                match decoded {
                    Some(code) => out.push(code),
                    None => {
                        out.push('%');
                        out.push_str(&digits);
                    }
                }
            }
            other => out.push(other),
        }
    }

    out
}

/// Decode a Qt INI value (the text after the first `=`).
fn parse_value(raw: &str) -> ParsedValue {
    let raw = raw.trim_start();

    // Qt quotes a value when it holds a comma, a quote, a backslash or leading/
    // trailing spaces — including a `@ByteArray(...)` payload that does.
    let (text, was_quoted) = match raw.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')) {
        Some(inner) => (inner, true),
        None => (raw, false),
    };

    if let Some(inner) = wrapper(text, "@ByteArray(") {
        return match unescape_bytes(inner) {
            Some(bytes) => match String::from_utf8(bytes) {
                Ok(decoded) if is_text(&decoded) => ParsedValue::Value(Value::String(decoded)),
                _ => ParsedValue::Skipped("a @ByteArray that is not printable UTF-8"),
            },
            None => ParsedValue::Skipped("a malformed @ByteArray"),
        };
    }

    if wrapper(text, "@Variant(").is_some() {
        return ParsedValue::Skipped("a @Variant blob this reader does not decode");
    }

    if text.starts_with("@Invalid(") {
        return ParsedValue::Skipped("an @Invalid value");
    }

    // Qt wraps a string that contains a NUL this way (`@String(a\0\x62)`). A
    // NUL cannot be a setting value here, so it is reported, never handed on.
    if wrapper(text, "@String(").is_some() {
        return ParsedValue::Skipped("a @String value with an embedded NUL byte");
    }

    if was_quoted {
        return match unescape_string(text) {
            Some(decoded) => ParsedValue::Value(Value::String(decoded)),
            None => ParsedValue::Skipped("a malformed quoted value"),
        };
    }

    // An unquoted comma list is a `QStringList` in Qt INI.
    if text.contains(',') {
        let items: Vec<Value> = text
            .split(',')
            .filter_map(|item| unescape_string(item.trim()))
            .map(Value::String)
            .collect();
        return ParsedValue::Value(Value::Array(items));
    }

    match unescape_string(text) {
        Some(decoded) => ParsedValue::Value(Value::String(decoded)),
        None => ParsedValue::Skipped("a malformed value"),
    }
}

/// The inner text of `@Wrapper(...)`, when `raw` starts with `prefix`.
///
/// A malformed wrapper (no closing parenthesis) still answers the rest of the
/// line, so the caller reports it as unusable instead of reading it as text.
fn wrapper<'a>(raw: &'a str, prefix: &str) -> Option<&'a str> {
    raw.strip_prefix(prefix)
        .map(|rest| rest.strip_suffix(')').unwrap_or(rest))
}

/// Whether a decoded `@ByteArray` payload is ordinary text.
fn is_text(text: &str) -> bool {
    text.chars()
        .all(|ch| ch == '\n' || ch == '\r' || ch == '\t' || !ch.is_control())
}

/// Decode a value's text into the bytes Qt meant, then read them as UTF-8.
///
/// Qt escapes a value at the **byte** level and `QSettings` reads the result
/// back with `QString::fromUtf8`, so the same is done here: a non-ASCII value
/// arrives as its raw UTF-8 bytes and decoding must not touch them. Casting
/// each byte to a `char` instead (the first version of this function) read
/// `思源黑体` as five Latin-1 characters and wrote the mojibake into
/// `settings.json` — the reason this is `String::from_utf8`.
///
/// Bytes that are not valid UTF-8 answer `None`, which [`parse_value`] reports
/// as skipped: never Latin-1 mojibake, never a panic.
fn unescape_string(text: &str) -> Option<String> {
    String::from_utf8(unescape_bytes(text)?).ok()
}

/// Qt's value escapes, at the byte level.
///
/// - `\\`, `\"`, `\n`, `\r`, `\t` and `\0` (NUL) are the named ones;
/// - `\x` plus **one or two** hex digits is any other byte below `0x20` — Qt
///   pads nothing and escapes a following hex digit so the value stays
///   unambiguous (`a\x1\x62` is `a`, `0x01`, `b`);
/// - any other escaped character keeps that character (the backslash is
///   dropped), as Qt's own reader does for an escape it does not know;
/// - a lone trailing backslash answers `None` (the value stops mid-escape).
///
/// Non-ASCII characters are copied through as their UTF-8 bytes, which is
/// exactly what Qt wrote on disk.
fn unescape_bytes(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch != '\\' {
            let mut buffer = [0u8; 4];
            bytes.extend_from_slice(ch.encode_utf8(&mut buffer).as_bytes());
            continue;
        }

        match chars.next()? {
            '\\' => bytes.push(b'\\'),
            '"' => bytes.push(b'"'),
            'n' => bytes.push(b'\n'),
            'r' => bytes.push(b'\r'),
            't' => bytes.push(b'\t'),
            '0' => bytes.push(0),
            // Qt writes a `QByteArray`'s non-printable bytes and any other
            // control byte as `\x` plus one or two hex digits.
            'x' => {
                let mut hex = String::with_capacity(2);
                while hex.len() < 2 {
                    match chars.peek().copied() {
                        Some(next) if next.is_ascii_hexdigit() => {
                            hex.push(next);
                            chars.next();
                        }
                        _ => break,
                    }
                }

                match u8::from_str_radix(&hex, 16) {
                    Ok(byte) if !hex.is_empty() => bytes.push(byte),
                    _ => {
                        // `\xz`: not a hex escape, keep the text as it is.
                        bytes.extend_from_slice(b"\\x");
                        bytes.extend_from_slice(hex.as_bytes());
                    }
                }
            }
            other => {
                let mut buffer = [0u8; 4];
                bytes.extend_from_slice(other.encode_utf8(&mut buffer).as_bytes());
            }
        }
    }

    Some(bytes)
}

/// Render flat entries as Qt INI text.
///
/// The import never writes a legacy file; this exists for the round-trip tests
/// that prove the reader against the golden oracle through **real INI text**
/// (section headers and all), and for the diagnostics module.
pub fn render(entries: &BTreeMap<String, Value>) -> String {
    let mut sections: BTreeMap<&str, Vec<(&str, &Value)>> = BTreeMap::new();

    for (key, value) in entries {
        match key.split_once('/') {
            Some((group, leaf)) => sections.entry(group).or_default().push((leaf, value)),
            None => sections.entry("").or_default().push((key.as_str(), value)),
        }
    }

    let mut out = String::new();

    for (group, items) in &sections {
        if group.is_empty() {
            continue;
        }
        out.push_str(&format!("[{}]\n", escape_key(group)));
        for (leaf, value) in items {
            out.push_str(&format!("{}={}\n", escape_key(leaf), render_value(value)));
        }
        out.push('\n');
    }

    if let Some(items) = sections.get("") {
        // Qt writes root-level keys before the first section.
        let mut root = String::new();
        for (leaf, value) in items {
            root.push_str(&format!("{}={}\n", escape_key(leaf), render_value(value)));
        }
        out = format!("{root}\n{out}");
    }

    out
}

fn escape_key(text: &str) -> String {
    let mut out = String::with_capacity(text.len());

    for ch in text.chars() {
        match ch {
            '/' => out.push('\\'),
            '\\' => out.push_str("%5C"),
            '%' => out.push_str("%25"),
            ' ' => out.push_str("%20"),
            ch if ch.is_ascii_graphic() => out.push(ch),
            ch if (ch as u32) < 0x80 => out.push_str(&format!("%{:02X}", ch as u32)),
            ch => {
                let mut units = [0u16; 2];
                for unit in ch.encode_utf16(&mut units) {
                    out.push_str(&format!("%U{unit:04X}"));
                }
            }
        }
    }

    out
}

fn render_value(value: &Value) -> String {
    match value {
        Value::Bool(flag) => if *flag { "true" } else { "false" }.to_owned(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => render_string(text),
        Value::Array(items) => items
            .iter()
            .map(|item| match item {
                Value::String(text) => render_string(text),
                other => render_value(other),
            })
            .collect::<Vec<_>>()
            .join(", "),
        other => render_string(&other.to_string()),
    }
}

fn render_string(text: &str) -> String {
    let needs_quotes = text.contains(',')
        || text.starts_with(' ')
        || text.ends_with(' ')
        || text.contains('"')
        || text.contains('\\')
        || text.contains('\n')
        || text.contains('\r');

    let escaped = text
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r");

    if needs_quotes || escaped.is_empty() {
        format!("\"{escaped}\"")
    } else {
        escaped
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_sections_keys_and_qt_key_escapes() {
        let text = "[playlist]\ngrid_rows=2\noverlay_marks_shown=paused, loud\n\
                    [player]\nkeymap=\"{\\\"Play / Pause\\\": [\\\"Ctrl+Space\\\"]}\"\n\
                    sp%20ace=v\nlit%5Ceral=w\ngrp\\sub=deep\nuni%U4E2D=zh\n";
        let document = parse(text);

        assert_eq!(
            document.entries["playlist/grid_rows"],
            json!("2")
        );
        assert_eq!(
            document.entries["playlist/overlay_marks_shown"],
            json!(["paused", "loud"])
        );
        assert_eq!(
            document.entries["player/keymap"],
            json!(r#"{"Play / Pause": ["Ctrl+Space"]}"#)
        );
        assert_eq!(document.entries["player/sp ace"], json!("v"));
        assert_eq!(document.entries["player/lit\\eral"], json!("w"));
        assert_eq!(document.entries["player/grp/sub"], json!("deep"));
        assert_eq!(document.entries["player/uni中"], json!("zh"));
        assert!(document.skipped.is_empty());
    }

    #[test]
    fn parses_bare_root_keys_and_general_sections() {
        let document = parse("last_playlist=/tmp/a.gpls\n[General]\nother=1\n");
        assert_eq!(document.entries["last_playlist"], json!("/tmp/a.gpls"));
        assert_eq!(document.entries["other"], json!("1"));
        assert_eq!(document.entries.len(), 2);
    }

    #[test]
    fn skips_variant_blobs_and_reports_them() {
        let document = parse(
            "[bin]\nblob=@Variant(\\0\\0\\0\\f)\\x00)\ninvalid=@Invalid()\ndata=@ByteArray({\\\"x\\\":1})\n",
        );

        assert_eq!(document.entries["bin/data"], json!(r#"{"x":1}"#));
        assert_eq!(document.skipped.len(), 2);
        assert!(document.skipped[0].starts_with("bin/blob="));
        assert!(document.skipped[1].starts_with("bin/invalid="));
    }

    #[test]
    fn quoted_values_keep_their_commas_and_escapes() {
        let document = parse("[qstr]\nsingle=\"a,b\"\nquoted=say \\\"hi\\\"\nempty=\"\"\n");
        assert_eq!(document.entries["qstr/single"], json!("a,b"));
        assert_eq!(document.entries["qstr/quoted"], json!(r#"say "hi""#));
        assert_eq!(document.entries["qstr/empty"], json!(""));
    }

    #[test]
    fn a_non_utf8_byte_array_is_skipped_not_lossily_decoded() {
        let document = parse("[bin]\nb=@ByteArray(\\xff\\xfe)\n");
        assert!(document.entries.is_empty());
        assert_eq!(document.skipped.len(), 1);
    }

    #[test]
    fn raw_utf8_values_are_decoded_without_mojibake() {
        // Real PyQt6 `QSettings(IniFormat)` output: a non-ASCII value is raw
        // UTF-8 on disk (no `\x`/`%U` escapes), so the reader must not read
        // those bytes through a Latin-1 cast.
        let document = parse(
            "[video_defaults]\nsubtitle_font=思源黑体\n\
             [misc]\nmixed=Font Café 日本語 🎬\n\
             quoted=字体 \\\"黑体\\\"\n\
             hash=#ffcc00\n\
             path=\"path=/tmp/a;b#c.txt\"\n",
        );

        assert_eq!(document.entries["video_defaults/subtitle_font"], json!("思源黑体"));
        assert_eq!(document.entries["misc/mixed"], json!("Font Café 日本語 🎬"));
        assert_eq!(document.entries["misc/quoted"], json!("字体 \"黑体\""));
        assert_eq!(document.entries["misc/hash"], json!("#ffcc00"));
        assert_eq!(document.entries["misc/path"], json!("path=/tmp/a;b#c.txt"));
        assert!(document.skipped.is_empty());
    }

    #[test]
    fn qt_byte_escapes_decode_the_way_qt_writes_them() {
        // `@ByteArray(\xe6\x80\x9d…)` is real PyQt6 output for a UTF-8
        // QByteArray; `a\x1\x62` is what Qt writes for `a` + `0x01` + `b`
        // (one hex digit, then the following hex digit escaped).
        let document = parse(
            "[bin]\npayload=@ByteArray(\\xe6\\x80\\x9d\\xe6\\xba\\x90)\n\
             ctrl=a\\x1\\x62\n\
             nul=@String(a\\0\\x62)\n",
        );

        assert_eq!(document.entries["bin/payload"], json!("思源"));
        assert_eq!(document.entries["bin/ctrl"], json!("a\u{1}b"));
        assert!(document.skipped.iter().any(|entry| entry.starts_with("bin/nul=")));
    }

    #[test]
    fn invalid_utf8_values_are_skipped_and_never_mojibaked() {
        let document = parse("[bin]\nquoted=\"\\xe6\\x80\"\nraw=\\xff\\xfe\nok=思源\n");

        assert_eq!(document.entries.len(), 1);
        assert_eq!(document.entries["bin/ok"], json!("思源"));
        assert_eq!(document.skipped.len(), 2);
        assert!(document.skipped[0].starts_with("bin/quoted="));
        assert!(document.skipped[1].starts_with("bin/raw="));
    }

    #[test]
    fn render_then_parse_round_trips_the_storage_shape() {
        let entries = BTreeMap::from([
            ("playlist/grid_rows".to_owned(), json!(4)),
            ("playlist/overlay_marks_shown".to_owned(), json!(["paused", "loud"])),
            ("player/color_scheme".to_owned(), json!("dark")),
            ("player/keymap".to_owned(), json!(r#"{"Play / Pause": ["Ctrl+Space"]}"#)),
            ("last_playlist".to_owned(), json!("/tmp/a.gpls")),
        ]);

        let parsed = parse(&render(&entries));

        assert_eq!(parsed.entries["playlist/grid_rows"], json!("4"));
        assert_eq!(parsed.entries["playlist/overlay_marks_shown"], json!(["paused", "loud"]));
        assert_eq!(parsed.entries["player/keymap"], entries["player/keymap"]);
        assert_eq!(parsed.entries["last_playlist"], json!("/tmp/a.gpls"));
        assert!(parsed.skipped.is_empty());
    }
}
