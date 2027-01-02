//! Local `.m3u` / `.m3u8` reading and writing (P3.5, issue #29).
//!
//! The port of upstream GridPlayer's `gridplayer/utils/list_files.py`
//! `parse_m3u` / `m3u_text` / `entry_uri` / `is_list_file_name` /
//! `is_list_path` (commit `0d39520`, GPL-3.0-or-later), with the local-only
//! scope Issue #29 asks for: network entries still parse into
//! [`M3uItem`]s exactly as upstream reads them, and
//! [`parse_m3u_local`] is the wrapper the local player uses to keep the
//! local files and count what it leaves out.
//!
//! Nothing here touches the network, a panel, mpv or the screen: the whole
//! module is pure string and path work, so `cargo test` pins it against the
//! committed upstream oracle (`tests/fixtures/library/m3u_delete_oracle.json`,
//! `m3u_parse_cases` 135 + `m3u_export_cases` 188 + `relativize_cases` 6).
//!
//! Details that are upstream's and must stay:
//!
//! - `#EXTINF` attributes are `name="value"` pairs, the length before the
//!   first space and the title after the first comma **outside quotes**;
//! - a title is the text after the comma, or else `tvg-name`;
//! - `#EXTGRP` fills in a group only where `#EXTINF` said nothing;
//! - `#EXTVLCOPT` carries the user agent, the referrer, an aspect ratio and a
//!   crop, each only when it is a ratio VLC could parse;
//! - `#EXTHTTP` is a JSON object of headers, and Kodi-style `|` headers ride
//!   at the end of a link;
//! - `file:` URLs are percent-decoded with `+` staying a plus, and a non-local
//!   host becomes a `//host/share/file` path;
//! - an HLS stream's own playlist (`#EXT-X-…`) is not a list of videos;
//! - `_seconds_ms` answers `None` for `<= 0`; writing rounds milliseconds to
//!   seconds with Python's half-to-even `round`, so `0` is written `0` and
//!   reads back as `None` (this is upstream's own round trip, not a bug here).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::bookmarks::posix_normpath;
use crate::playlist::model::{Extra, HttpHeaders, ItemShape, ListItem, parse_aspect_ratio};

/// The extensions a player's list file comes in, upstream
/// `SUPPORTED_LIST_EXT`. `.gpls` is **not** one of them: it is this app's own
/// format, not a player list a cell reads through `parse_m3u`.
pub const SUPPORTED_LIST_EXT: [&str; 4] = ["m3u", "m3u8", "pls", "xspf"];

/// The `.m3u` extensions (an M3U8 is the same format in UTF-8).
pub const SUPPORTED_M3U_EXT: [&str; 2] = ["m3u", "m3u8"];

/// The link schemes a list entry may name, upstream
/// `models/video_uri.py::URL_ALLOWED_SCHEMES`.
pub const URL_ALLOWED_SCHEMES: [&str; 8] =
    ["http", "https", "rtp", "rtsp", "rtmp", "udp", "mms", "mmsh"];

/// How many items are read between progress reports (upstream
/// `PROGRESS_EVERY_ITEMS`).
pub const PROGRESS_EVERY_ITEMS: usize = 2000;

/// The tag only an HLS stream's own playlist has.
const HLS_TAG: &str = "#EXT-X-";

/// What went wrong reading a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum M3uError {
    /// An HLS stream's playlist: one video's pieces, not a list of videos
    /// (upstream `NotAListError`).
    NotAList,
}

impl std::fmt::Display for M3uError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAList => formatter.write_str("NotAListError"),
        }
    }
}

impl std::error::Error for M3uError {}

/// One entry of a list, as read.
///
/// `uri_is_path` says which half of upstream's `Path | str` the URI is: only a
/// path is a local file the local player can open (and the only kind
/// [`parse_m3u_local`] keeps).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct M3uItem {
    /// The file's absolute path, or the link as written.
    pub uri: String,
    /// Whether `uri` is a path (local) rather than a link (string).
    pub uri_is_path: bool,
    /// What the list calls it.
    pub title: Option<String>,
    /// How long the list says it is, in milliseconds.
    pub duration_ms: Option<i64>,
    /// The group a channel list puts it in.
    pub group: Option<String>,
    /// The `User-Agent` to fetch it with.
    pub user_agent: Option<String>,
    /// The `Referer` to fetch it with.
    pub referrer: Option<String>,
    /// The shape to show it in (`#EXTVLCOPT:aspect-ratio=`).
    pub aspect_ratio: Option<String>,
    /// The shape to cut it to (`#EXTVLCOPT:crop=`).
    pub crop_ratio: Option<String>,
    /// Put on the list by hand rather than read from the list (never true for
    /// a parsed entry; kept so a conversion round trip is lossless).
    pub is_added: bool,
}

impl M3uItem {
    /// The item's URI as a path, for a local entry.
    pub fn path(&self) -> Option<PathBuf> {
        self.uri_is_path.then(|| PathBuf::from(&self.uri))
    }

    /// Whether a local entry's file is not on disk right now.
    ///
    /// Issue #29 keeps a missing local entry on the list with a badge (an
    /// unplugged drive must not silently shorten a list, upstream's
    /// missing-item policy); nothing here strips it.
    pub fn is_local_missing(&self) -> bool {
        self.uri_is_path && !Path::new(&self.uri).exists()
    }

    /// The name the item goes by: its title, or its file name (upstream
    /// `ListItem.uri_name`: a `.strm` file without its extension, a link as it
    /// is written).
    pub fn display_name(&self) -> String {
        match &self.title {
            Some(title) if !title.is_empty() => title.clone(),
            _ => uri_name(&self.uri, self.uri_is_path),
        }
    }
}

/// What a list calls itself and what it holds (upstream `ReadList`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct M3uList {
    /// The `#PLAYLIST:` name, when one was given.
    pub name: Option<String>,
    /// The entries, in order.
    pub items: Vec<M3uItem>,
}

/// A local list: the entries kept and what was left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct M3uLocalList {
    /// The `#PLAYLIST:` name, when one was given.
    pub name: Option<String>,
    /// The local entries, in the list's order, missing files included.
    pub items: Vec<M3uItem>,
    /// How many link entries were left out (network URLs are out of scope).
    pub network_skipped: usize,
    /// The non-blocking notice: `"2 network URLs skipped"`, or empty.
    pub notice: String,
}

/// The name a URI goes by (upstream `ListItem.uri_name` / `file_name_of`): a
/// local file's name, a `.strm` file's name without its extension, or the link
/// as written.
pub fn uri_name(uri: &str, uri_is_path: bool) -> String {
    if !uri_is_path {
        return uri.to_owned();
    }

    let name = file_name_of(uri);

    if is_strm_file_name(&name) {
        strip_extension(&name)
    } else {
        name
    }
}

/// A path's last component (Python `Path.name`).
pub fn file_name_of(uri: &str) -> String {
    #[cfg(windows)]
    let normalized = uri.replace('\\', "/");
    #[cfg(windows)]
    let uri = normalized.as_str();

    let trimmed = uri.trim_end_matches('/');

    match trimmed.rsplit('/').next() {
        Some(name) if !(name.is_empty() && trimmed.is_empty()) => name.to_owned(),
        _ => trimmed.to_owned(),
    }
}

/// The name without its extension (Python `Path.stem`).
fn strip_extension(name: &str) -> String {
    match name.rfind('.') {
        Some(index) if index > 0 => name[..index].to_owned(),
        _ => name.to_owned(),
    }
}

/// Whether the name is a `.strm` link file (upstream `is_strm_file_name`).
pub fn is_strm_file_name(name: &str) -> bool {
    extension_of(name).is_some_and(|extension| extension == "strm")
}

/// The lowercased extension after the last `.`, when there is one
/// (Python's `name.rpartition(".")`).
fn extension_of(name: &str) -> Option<String> {
    match name.rfind('.') {
        Some(index) => Some(name[index + 1..].to_lowercase()),
        None => None,
    }
}

/// Whether a file name is a player list file (upstream
/// `is_list_file_name`, extension in [`SUPPORTED_LIST_EXT`]).
pub fn is_list_file_name(name: &str) -> bool {
    extension_of(name).is_some_and(|extension| SUPPORTED_LIST_EXT.contains(&extension.as_str()))
}

/// Whether a path is a list file or a folder read as the list of what is in it
/// (upstream `is_list_path`).
pub fn is_list_path(path: impl AsRef<Path>) -> bool {
    let path = path.as_ref();

    if path
        .file_name()
        .map(|name| is_list_file_name(&name.to_string_lossy()))
        .unwrap_or(false)
    {
        return true;
    }

    path.is_dir()
}

/// Python `PurePath`'s normalization of a written path: `.` components go,
/// repeated separators collapse (two leading ones stay two), and `..` is kept
/// untouched (upstream collapses `..` with `normpath` later, never with
/// symlink-resolving `resolve()`).
pub fn pure_path(path: &str) -> String {
    let initial_slashes = if path.starts_with("//") && !path.starts_with("///") {
        2
    } else if path.starts_with('/') {
        1
    } else {
        0
    };

    let components: Vec<&str> = path
        .split('/')
        .filter(|component| !component.is_empty() && *component != ".")
        .collect();

    let joined = components.join("/");

    if initial_slashes == 0 {
        if joined.is_empty() {
            ".".to_owned()
        } else {
            joined
        }
    } else {
        let prefix = "/".repeat(initial_slashes);
        if joined.is_empty() {
            prefix
        } else {
            format!("{prefix}{joined}")
        }
    }
}

fn normalize_m3u_sep(path: &str) -> std::borrow::Cow<'_, str> {
    #[cfg(windows)]
    {
        if path.contains('\\') {
            return std::borrow::Cow::Owned(path.replace('\\', "/"));
        }
    }
    std::borrow::Cow::Borrowed(path)
}

fn is_windows_drive_or_unc(path: &str) -> bool {
    #[cfg(windows)]
    {
        let bytes = path.as_bytes();
        if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && bytes[2] == b'/'
        {
            return true;
        }
        if let Some(rest) = path.strip_prefix("//") {
            if let Some((host, share)) = rest.split_once('/') {
                return !host.is_empty() && !share.is_empty();
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = path;
    }
    false
}

/// Where a plain (not-`file:`, not-link) entry is: an absolute path as
/// written, else one resolved against the list's own folder (upstream
/// `models/video_uri.py::parse_uri`).
pub fn parse_uri(entry: &str, base_dir: Option<&Path>) -> String {
    let normalized = normalize_m3u_sep(entry);
    let pure = pure_path(&normalized);

    if pure.starts_with('/') || is_windows_drive_or_unc(&pure) {
        return posix_normpath(&pure);
    }

    if let Some(base_dir) = base_dir {
        let base_raw = base_dir.to_string_lossy();
        let base = normalize_m3u_sep(&base_raw);
        return posix_normpath(&format!("{}/{}", base.trim_end_matches('/'), pure));
    }

    pure
}

/// The path a relative URI makes of `base_dir` when written under it, as
/// `os.path.relpath(uri, base_dir).as_posix()` (upstream `relativize_uri`).
pub fn relativize_uri(uri: &str, base_dir: &str) -> String {
    let uri = posix_normpath(&pure_path(&normalize_m3u_sep(uri)));
    let base_dir = posix_normpath(&pure_path(&normalize_m3u_sep(base_dir)));

    let uri_parts: Vec<&str> = uri.split('/').filter(|part| !part.is_empty()).collect();
    let base_parts: Vec<&str> = base_dir
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();

    let shared = uri_parts
        .iter()
        .zip(&base_parts)
        .take_while(|(one, other)| one == other)
        .count();

    let mut out: Vec<String> = Vec::new();

    for _ in shared..base_parts.len() {
        out.push("..".to_owned());
    }

    for part in &uri_parts[shared..] {
        out.push((*part).to_owned());
    }

    if out.is_empty() {
        ".".to_owned()
    } else {
        out.join("/")
    }
}

/// Python's `urllib.parse.unquote`: percent-decoded UTF-8 bytes, with `+`
/// staying a plus, and undecodable bytes replaced.
fn unquote(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;

    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) = (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
            {
                out.push(high * 16 + low);
                index += 3;
                continue;
            }
        }

        out.push(bytes[index]);
        index += 1;
    }

    String::from_utf8_lossy(&out).into_owned()
}

/// Python's `urllib.parse.unquote_plus` (a `+` is a space).
fn unquote_plus(text: &str) -> String {
    unquote(&text.replace('+', " "))
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// The pieces of a URL Python's `urlparse` separates: the part after the
/// scheme, the netloc, and the path (with the query and fragment cut off).
struct UrlParts {
    netloc: String,
    path: String,
}

/// `urllib.parse.urlparse` for the `file:` entries a list may hold.
fn parse_file_url(entry: &str) -> UrlParts {
    let rest = match entry.find(':') {
        Some(index) => &entry[index + 1..],
        None => entry,
    };

    let (netloc, path) = if let Some(after) = rest.strip_prefix("//") {
        let end = after
            .find(['/', '?', '#'])
            .unwrap_or(after.len());
        (after[..end].to_owned(), after[end..].to_owned())
    } else {
        (String::new(), rest.to_owned())
    };

    // `?query` then `#fragment`, in that order, both cut off the path.
    let path = match path.find('?') {
        Some(index) => path[..index].to_owned(),
        None => path,
    };

    let path = match path.find('#') {
        Some(index) => path[..index].to_owned(),
        None => path,
    };

    UrlParts { netloc, path }
}

/// A `file:` URL's path (upstream `_file_url_path`).
fn file_url_path(entry: &str) -> Option<String> {
    let parts = parse_file_url(&entry.trim());

    let path = if !parts.netloc.is_empty() && !parts.netloc.eq_ignore_ascii_case("localhost") {
        format!("//{}{}", parts.netloc, unquote(&parts.path))
    } else {
        unquote(&parts.path)
    };

    if path.is_empty() { None } else { Some(path) }
}

/// Where an entry is: a link, a path, or `None` for what is neither
/// (upstream `entry_uri`).
pub fn entry_uri(entry: &str, base_dir: Option<&Path>) -> Option<(String, bool)> {
    let entry = entry.trim();

    if entry.is_empty() {
        return None;
    }

    if entry.to_lowercase().starts_with("file:") {
        if !entry[..entry.len().min(7)].eq_ignore_ascii_case("file://") {
            return None;
        }
        return file_url_path(entry).map(|path| (path, true));
    }

    if entry.contains("://") {
        let scheme = entry
            .split("://")
            .next()
            .unwrap_or_default()
            .to_lowercase();

        if !URL_ALLOWED_SCHEMES.contains(&scheme.as_str()) {
            return None;
        }

        return Some((entry.to_owned(), false));
    }

    Some((parse_uri(entry, base_dir), true))
}

/// The lines of a text one at a time (upstream `_lines`): a lone carriage
/// return separates lines when the text has no line feed at all.
fn lines(text: &str) -> Vec<&str> {
    if !text.contains('\n') {
        return splitlines(text);
    }

    let mut out = Vec::new();
    let mut start = 0;
    let size = text.len();

    while start < size {
        let end = text[start..]
            .find('\n')
            .map(|offset| start + offset)
            .unwrap_or(size);
        out.push(&text[start..end]);
        start = end + 1;
    }

    out
}

/// Python `str.splitlines()` for the boundaries a list file can carry.
fn splitlines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let bytes = text.as_bytes();
    let mut index = 0;

    while index < bytes.len() {
        let byte = bytes[index];

        let boundary = match byte {
            b'\n' | 0x0b | 0x0c | 0x1c | 0x1d | 0x1e => Some(1),
            b'\r' => {
                if bytes.get(index + 1) == Some(&b'\n') {
                    Some(2)
                } else {
                    Some(1)
                }
            }
            _ => None,
        };

        if let Some(width) = boundary {
            out.push(&text[start..index]);
            index += width;
            start = index;
            continue;
        }

        // U+0085, U+2028 and U+2029 are line boundaries too.
        let rest = &text[index..];
        if rest.starts_with('\u{85}') || rest.starts_with('\u{2028}') || rest.starts_with('\u{2029}') {
            out.push(&text[start..index]);
            index += rest.chars().next().map(char::len_utf8).unwrap_or(1);
            start = index;
            continue;
        }

        index += rest.chars().next().map(char::len_utf8).unwrap_or(1);
    }

    if start < text.len() {
        out.push(&text[start..]);
    }

    out
}

/// Whether a text is an HLS stream's own playlist (upstream
/// `is_hls_playlist`: a line that starts with `#EXT-X-`, whitespace allowed
/// before it and the line starting at the text's start, a `\r` or a `\n`).
pub fn is_hls_playlist(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut at_boundary = true;
    let mut index = 0;

    while index < bytes.len() {
        if at_boundary {
            let mut probe = index;

            while probe < bytes.len() && bytes[probe].is_ascii_whitespace() {
                probe += 1;
            }

            if text[probe..].starts_with(HLS_TAG) {
                return true;
            }
        }

        let character = text[index..].chars().next().unwrap_or('\0');
        at_boundary = character == '\n' || character == '\r';
        index += character.len_utf8();
    }

    false
}

/// The tags waiting for the entry they describe.
#[derive(Debug, Default, Clone)]
struct Pending {
    title: Option<String>,
    duration_ms: Option<i64>,
    group: Option<String>,
    user_agent: Option<String>,
    referrer: Option<String>,
    aspect_ratio: Option<String>,
    crop_ratio: Option<String>,
}

impl Pending {
    /// `pending.update({k: v for k, v in fields if v is not None})`.
    fn merge(&mut self, fields: Pending) {
        if fields.title.is_some() {
            self.title = fields.title;
        }
        if fields.duration_ms.is_some() {
            self.duration_ms = fields.duration_ms;
        }
        if fields.group.is_some() {
            self.group = fields.group;
        }
        if fields.user_agent.is_some() {
            self.user_agent = fields.user_agent;
        }
        if fields.referrer.is_some() {
            self.referrer = fields.referrer;
        }
        if fields.aspect_ratio.is_some() {
            self.aspect_ratio = fields.aspect_ratio;
        }
        if fields.crop_ratio.is_some() {
            self.crop_ratio = fields.crop_ratio;
        }
    }
}

/// Read an M3U list (upstream `parse_m3u`).
///
/// `base_dir` is the folder the list file lives in, for entries written
/// relative to it; `None` keeps a relative entry relative (a list read from a
/// link has nowhere to find its files from). `progress` is called every
/// [`PROGRESS_EVERY_ITEMS`] items with `("items", read, percent)`.
pub fn parse_m3u(
    text: &str,
    base_dir: Option<&Path>,
    mut progress: Option<&mut dyn FnMut(&str, i64, i64)>,
) -> Result<M3uList, M3uError> {
    if is_hls_playlist(text) {
        return Err(M3uError::NotAList);
    }

    let mut name: Option<String> = None;
    let mut pending = Pending::default();
    let mut items: Vec<M3uItem> = Vec::new();

    // How far through the text, in Unicode code points, as Python counts.
    let size = text.chars().count().max(1);
    let mut passed = 0usize;

    for raw_line in lines(text) {
        passed += raw_line.chars().count() + 1;

        let line = raw_line.trim();

        if line.is_empty() {
            continue;
        }

        if let Some(tag_text) = line.strip_prefix('#') {
            let (tag, value) = match tag_text.find(':') {
                Some(index) => (&tag_text[..index], &tag_text[index + 1..]),
                None => (tag_text, ""),
            };
            let tag = tag.trim().to_uppercase();

            match tag.as_str() {
                "EXTINF" => pending.merge(extinf(value)),
                "EXTGRP" => {
                    if pending.group.is_none() {
                        let group = value.trim();
                        pending.group = (!group.is_empty()).then(|| group.to_owned());
                    }
                }
                "PLAYLIST" => {
                    let said = value.trim();
                    if !said.is_empty() {
                        name = Some(said.to_owned());
                    }
                }
                "EXTVLCOPT" => pending.merge(vlc_option(value)),
                "EXTHTTP" => pending.merge(http_headers(value)),
                _ => {}
            }

            continue;
        }

        let (entry, pipe_headers) = split_pipe_headers(line);
        let Some((uri, uri_is_path)) = entry_uri(entry, base_dir) else {
            pending = Pending::default();
            continue;
        };

        // `{**pipe_headers, **pending}`: the tags win over the link's own.
        let mut fields = pipe_headers;
        fields.merge(pending.clone());

        items.push(M3uItem {
            uri,
            uri_is_path,
            title: fields.title,
            duration_ms: fields.duration_ms,
            group: fields.group,
            user_agent: fields.user_agent,
            referrer: fields.referrer,
            aspect_ratio: fields.aspect_ratio,
            crop_ratio: fields.crop_ratio,
            is_added: false,
        });

        if let Some(callback) = progress.as_deref_mut() {
            if items.len() % PROGRESS_EVERY_ITEMS == 0 {
                let percent = (passed.saturating_mul(100) / size).min(100) as i64;
                callback("items", items.len() as i64, percent);
            }
        }

        pending = Pending::default();
    }

    Ok(M3uList { name, items })
}

/// The length, name and group of an `#EXTINF` line (upstream `_extinf`).
fn extinf(value: &str) -> Pending {
    let (head, title) = split_outside_quotes(value);

    let (length, attributes_txt) = match head.trim().find(' ') {
        Some(index) => {
            let head = head.trim();
            (&head[..index], &head[index + 1..])
        }
        None => (head.trim(), ""),
    };

    let attributes = extinf_attributes(attributes_txt);

    let title = title.trim();
    let title = if title.is_empty() {
        match attributes.get("tvg-name") {
            Some(name) if !name.trim().is_empty() => Some(name.trim().to_owned()),
            _ => None,
        }
    } else {
        Some(title.to_owned())
    };

    let group = attributes
        .get("group-title")
        .map(|group| group.trim())
        .filter(|group| !group.is_empty())
        .map(str::to_owned);

    Pending {
        title,
        duration_ms: seconds_ms(length),
        group,
        ..Pending::default()
    }
}

/// Every `name="value"` pair of an `#EXTINF` line's attributes, in order, the
/// last of a repeated name winning (upstream `_EXTINF_ATTRIBUTE.findall` and
/// `dict(...)`).
fn extinf_attributes(text: &str) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    let mut index = 0;

    while index < text.len() {
        let start = index;

        while index < text.len() {
            let character = text[index..].chars().next().unwrap_or('\0');
            if character.is_alphanumeric() || character == '_' || character == '-' {
                index += character.len_utf8();
            } else {
                break;
            }
        }

        let has_key = index > start;

        if !has_key || !text[index..].starts_with("=\"") {
            let step = text[index..].chars().next().map(char::len_utf8).unwrap_or(1);
            index += step;
            continue;
        }

        let key = &text[start..index];
        let value_start = index + 2;

        let Some(close) = text[value_start..].find('"') else {
            break;
        };

        out.insert(key.to_owned(), text[value_start..value_start + close].to_owned());
        index = value_start + close + 1;
    }

    out
}

/// The part of an `#EXTINF` line before the first comma outside quotes, and
/// after it (upstream `_split_outside_quotes`).
fn split_outside_quotes(value: &str) -> (&str, &str) {
    if !value.contains('"') {
        return match value.find(',') {
            Some(index) => (&value[..index], &value[index + 1..]),
            None => (value, ""),
        };
    }

    // `((?:[^,"]|"[^"]*")*),(.*)`: the first comma the quoted-aware prefix can
    // stop at.
    for (index, character) in value.char_indices() {
        if character == ',' && matches_extinf_prefix(&value[..index]) {
            return (&value[..index], &value[index + 1..]);
        }
    }

    // A quote left open: the long way, tracking the quotes.
    let mut is_quoted = false;

    for (index, character) in value.char_indices() {
        if character == '"' {
            is_quoted = !is_quoted;
        } else if character == ',' && !is_quoted {
            return (&value[..index], &value[index + 1..]);
        }
    }

    (value, "")
}

/// Whether a text is a full match of `(?:[^,"]|"[^"]*")*`.
fn matches_extinf_prefix(text: &str) -> bool {
    let mut rest = text;

    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('"') {
            match after.find('"') {
                Some(close) => rest = &after[close + 1..],
                None => return false,
            }
            continue;
        }

        let character = rest.chars().next().unwrap_or('\0');

        if character == ',' {
            return false;
        }

        rest = &rest[character.len_utf8()..];
    }

    true
}

/// The user agent, referrer, aspect ratio or crop an `#EXTVLCOPT` line asks for
/// (upstream `_vlc_option`).
fn vlc_option(value: &str) -> Pending {
    let value = value.trim();
    let (key, option) = match value.find('=') {
        Some(index) => (&value[..index], &value[index + 1..]),
        None => (value, ""),
    };
    let key = key.trim().to_lowercase();
    let option = option.trim().trim_matches('"');
    let option = if option.is_empty() {
        None
    } else {
        Some(option.to_owned())
    };

    match key.as_str() {
        "http-user-agent" => Pending {
            user_agent: option,
            ..Pending::default()
        },
        "http-referrer" | "http-referer" => Pending {
            referrer: option,
            ..Pending::default()
        },
        "aspect-ratio" if is_ratio(option.as_deref()) => Pending {
            aspect_ratio: option,
            ..Pending::default()
        },
        "crop" if is_ratio(option.as_deref()) => Pending {
            crop_ratio: option,
            ..Pending::default()
        },
        _ => Pending::default(),
    }
}

/// Whether a string is a ratio VLC can be told to show a picture in
/// (upstream `_is_ratio` through `aspect_calc.parse_aspect_ratio`).
fn is_ratio(option: Option<&str>) -> bool {
    option.is_some_and(|text| parse_aspect_ratio(text).is_some())
}

/// The known headers of an `#EXTHTTP:` JSON object (upstream `_http_headers`).
fn http_headers(value: &str) -> Pending {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(value) else {
        return Pending::default();
    };
    let Some(object) = json.as_object() else {
        return Pending::default();
    };

    let headers: std::collections::BTreeMap<String, String> = object
        .iter()
        .map(|(key, value)| (key.trim().to_lowercase(), value_to_text(value)))
        .collect();

    known_headers(&headers)
}

fn value_to_text(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(text) => text.clone(),
        serde_json::Value::Bool(true) => "True".to_owned(),
        serde_json::Value::Bool(false) => "False".to_owned(),
        serde_json::Value::Null => "None".to_owned(),
        other => other.to_string(),
    }
}

/// The user agent and referrer of a header map, the two this app fetches with
/// (upstream `_known_headers`).
fn known_headers(headers: &std::collections::BTreeMap<String, String>) -> Pending {
    let user_agent = headers
        .get("user-agent")
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .map(str::to_owned);

    let referrer = headers
        .get("referer")
        .or_else(|| headers.get("referrer"))
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .map(str::to_owned);

    Pending {
        user_agent,
        referrer,
        ..Pending::default()
    }
}

/// A link's `|`-separated headers, the way Kodi lists write them (upstream
/// `_split_pipe_headers`).
fn split_pipe_headers(entry: &str) -> (&str, Pending) {
    if !entry.contains("://") || !entry.contains('|') {
        return (entry, Pending::default());
    }

    let (link, headers_txt) = match entry.find('|') {
        Some(index) => (&entry[..index], &entry[index + 1..]),
        None => (entry, ""),
    };

    let mut headers = std::collections::BTreeMap::new();

    for pair in headers_txt.split('&') {
        let Some(index) = pair.find('=') else {
            continue;
        };

        let key = unquote_plus(&pair[..index]);
        let value = unquote_plus(&pair[index + 1..]);

        if value.is_empty() {
            continue;
        }

        headers.insert(key.trim().to_lowercase(), value);
    }

    (link, known_headers(&headers))
}

/// A length as lists write it, in milliseconds (upstream `_seconds_ms`): `-1`
/// for none or for live, `<= 0` read as none, the rest rounded half-to-even.
fn seconds_ms(seconds_txt: &str) -> Option<i64> {
    let seconds = parse_python_float(seconds_txt)?;

    if !seconds.is_finite() || seconds <= 0.0 {
        return None;
    }

    Some(seconds.mul_add(1000.0, 0.0).round_ties_even() as i64)
}

/// Python `float()` for the text a list writes, or `None` where it raises.
fn parse_python_float(text: &str) -> Option<f64> {
    let trimmed = text.trim();

    if trimmed.is_empty() {
        return None;
    }

    // Python accepts `1_000.5`, Rust does not; the separator goes first.
    let cleaned = trimmed.replace('_', "");

    cleaned.parse::<f64>().ok()
}

/// Python's `round(duration_ms / 1000)`: half to even, which is exact for the
/// `.5` and `.25` cases a millisecond count makes.
pub fn seconds_of(duration_ms: i64) -> i64 {
    (duration_ms as f64 / 1000.0).round_ties_even() as i64
}

/// A list written as an extended M3U (upstream `m3u_text`).
///
/// Paths under `base_dir` are written relative to it, so the file and the
/// media move together; a link is written as it is.
pub fn m3u_text(name: &str, items: &[M3uItem], base_dir: Option<&Path>) -> String {
    let mut lines: Vec<String> = vec!["#EXTM3U".to_owned()];

    if !name.is_empty() {
        lines.push(format!("#PLAYLIST:{}", one_line(name)));
    }

    for item in items {
        let seconds = match item.duration_ms {
            None => -1,
            Some(duration_ms) => seconds_of(duration_ms),
        };

        let group = match item.group.as_deref().filter(|group| !group.is_empty()) {
            Some(group) => format!(
                " group-title=\"{}\"",
                one_line(group).replace('"', "'")
            ),
            None => String::new(),
        };

        let title = one_line(
            item.title
                .as_deref()
                .filter(|title| !title.is_empty())
                .unwrap_or(&uri_name(&item.uri, item.uri_is_path)),
        );

        lines.push(format!("#EXTINF:{seconds}{group},{title}"));

        if let Some(user_agent) = item.user_agent.as_deref().filter(|value| !value.is_empty()) {
            lines.push(format!("#EXTVLCOPT:http-user-agent={}", one_line(user_agent)));
        }
        if let Some(referrer) = item.referrer.as_deref().filter(|value| !value.is_empty()) {
            lines.push(format!("#EXTVLCOPT:http-referrer={}", one_line(referrer)));
        }
        if let Some(aspect_ratio) = item.aspect_ratio.as_deref().filter(|value| !value.is_empty()) {
            lines.push(format!("#EXTVLCOPT:aspect-ratio={aspect_ratio}"));
        }
        if let Some(crop_ratio) = item.crop_ratio.as_deref().filter(|value| !value.is_empty()) {
            lines.push(format!("#EXTVLCOPT:crop={crop_ratio}"));
        }

        lines.push(m3u_location(item, base_dir));
    }

    lines.join("\n") + "\n"
}

/// Where the writer puts an item: relative to the list's folder when the path
/// is under it, else as it is (upstream `_m3u_location`).
fn m3u_location(item: &M3uItem, base_dir: Option<&Path>) -> String {
    if !item.uri_is_path {
        return item.uri.clone();
    }

    if let Some(base_dir) = base_dir {
        let base_raw = base_dir.to_string_lossy();
        let base = posix_normpath(&pure_path(&normalize_m3u_sep(&base_raw)));
        let uri = posix_normpath(&pure_path(&normalize_m3u_sep(&item.uri)));

        if let Some(relative) = relative_to(&uri, &base) {
            return relative;
        }
    }

    item.uri.clone()
}

/// Python `Path.relative_to`: `uri` under `base` by whole components, or
/// `None`.
pub fn relative_to(uri: &str, base: &str) -> Option<String> {
    let base = if base.ends_with('/') && base.len() > 1 {
        base[..base.len() - 1].to_owned()
    } else {
        base.to_owned()
    };

    if uri == base {
        return Some(String::new());
    }

    let prefix = if base == "/" {
        "/".to_owned()
    } else {
        format!("{base}/")
    };

    uri.strip_prefix(&prefix).map(str::to_owned)
}

/// `" ".join(text.splitlines())` (upstream `_one_line`).
pub fn one_line(text: &str) -> String {
    splitlines(text).join(" ")
}

/// Read a list file's bytes as text: UTF-8 with an optional BOM, else best
/// effort (a list written by another player on another system).
pub fn decode_list_text(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);

    String::from_utf8_lossy(bytes).into_owned()
}

/// Read a `.m3u` file from disk and parse it against its own folder.
///
/// Only UTF-8 (with or without a BOM) is decoded; bytes that are not UTF-8 are
/// replaced, which never loses an entry, only a character of one.
pub fn read_m3u_file(path: impl AsRef<Path>) -> Result<M3uLocalList, ListFileError> {
    let path = path.as_ref();
    let bytes = std::fs::read(path).map_err(|error| ListFileError::Io(error.to_string()))?;
    let text = decode_list_text(&bytes);

    let local = parse_m3u_local(&text, path.parent())?;

    Ok(local)
}

/// What reading a list file can fail with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListFileError {
    /// The file could not be read.
    Io(String),
    /// It is an HLS stream's playlist, not a list of videos.
    NotAList,
}

impl std::fmt::Display for ListFileError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "could not read the list file: {error}"),
            Self::NotAList => formatter.write_str("this is an HLS stream playlist, not a list"),
        }
    }
}

impl std::error::Error for ListFileError {}

impl From<M3uError> for ListFileError {
    fn from(_: M3uError) -> Self {
        Self::NotAList
    }
}

/// Read a list for the **local** player: keep every local entry in order
/// (missing files included and flaggable) and count the link entries left out.
pub fn parse_m3u_local(text: &str, base_dir: Option<&Path>) -> Result<M3uLocalList, M3uError> {
    let list = parse_m3u(text, base_dir, None)?;

    let is_safe_local = |item: &M3uItem| {
        item.uri_is_path
            && crate::engine::model::MediaSource::local(&item.uri).is_ok()
    };

    let network_skipped = list.items.iter().filter(|item| !is_safe_local(item)).count();

    let items: Vec<M3uItem> = list
        .items
        .into_iter()
        .filter(is_safe_local)
        .collect();

    let notice = if network_skipped > 0 {
        format!("{network_skipped} network URLs skipped")
    } else {
        String::new()
    };

    Ok(M3uLocalList {
        name: list.name,
        items,
        network_skipped,
        notice,
    })
}

/// A parsed entry as the playlist model's `ListItem`, keeping every field.
///
/// `key` is upstream's runtime item key, not part of the file: each converted
/// item gets a fresh one from a process-wide counter, exactly as upstream's
/// `itertools.count` hands them out, so two items are never the same key.
pub fn to_list_item(item: &M3uItem) -> ListItem {
    let http_headers = if item.user_agent.is_some() || item.referrer.is_some() {
        Some(HttpHeaders {
            user_agent: item.user_agent.clone(),
            referrer: item.referrer.clone(),
            extra: Extra::default(),
        })
    } else {
        None
    };

    let shape = if item.aspect_ratio.is_some() || item.crop_ratio.is_some() {
        Some(ItemShape {
            aspect_ratio: item.aspect_ratio.clone(),
            crop_ratio: item.crop_ratio.clone(),
            extra: Extra::default(),
        })
    } else {
        None
    };

    ListItem {
        uri: item.uri.clone(),
        title: item.title.clone(),
        duration_ms: item.duration_ms,
        group: item.group.clone(),
        http_headers,
        shape,
        is_added: item.is_added,
        is_renamed: false,
        details: None,
        key: next_item_key(),
        extra: Extra::default(),
    }
}

/// The next runtime item key (upstream `new_item_key`).
pub fn next_item_key() -> i64 {
    use std::sync::atomic::{AtomicI64, Ordering};

    static NEXT: AtomicI64 = AtomicI64::new(1);

    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// A playlist item as a parsed entry, for writing it back out.
pub fn from_list_item(item: &ListItem) -> M3uItem {
    M3uItem {
        uri: item.uri.clone(),
        uri_is_path: !item.uri.contains("://"),
        title: item.title.clone(),
        duration_ms: item.duration_ms,
        group: item.group.clone(),
        user_agent: item
            .http_headers
            .as_ref()
            .and_then(|headers| headers.user_agent.clone()),
        referrer: item
            .http_headers
            .as_ref()
            .and_then(|headers| headers.referrer.clone()),
        aspect_ratio: item.shape.as_ref().and_then(|shape| shape.aspect_ratio.clone()),
        crop_ratio: item.shape.as_ref().and_then(|shape| shape.crop_ratio.clone()),
        is_added: item.is_added,
    }
}
