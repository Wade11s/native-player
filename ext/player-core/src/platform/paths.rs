//! Path and `file:` URI conversions: the one convention the panels and the
//! engine share.
//!
//! Panels answer with **plain absolute POSIX paths** (`NSURL.path`, already
//! percent-decoded by AppKit) and TSX state keeps paths; the `file://` URI is
//! built only at the `MediaSource` boundary where libmpv is handed the source
//! (SPEC §5.6: "local: file:// URI (canonical encoding)"). Both directions are
//! pure string work, unit-tested here so the rules never drift between the
//! panels, drag and drop and the (later) playlist import.
//!
//! Percent-encoding follows RFC 3986 §3.3: everything but unreserved
//! characters, the path separators and the legal `pchar` punctuation is
//! escaped as UTF-8 bytes, so spaces, `#`, `%` and non-ASCII names survive
//! round trips unchanged.

/// Whether `path` is an absolute POSIX path (`/…`) with no NUL byte.
pub fn is_absolute_posix_path(path: &str) -> bool {
    path.starts_with('/') && !path.contains('\0')
}

/// Whether `path` is an absolute Windows path (drive-letter `C:\…` / `C:/…`
/// or UNC `\\server\share…`) with no NUL byte.
pub fn is_absolute_windows_path(path: &str) -> bool {
    if path.is_empty() || path.contains('\0') {
        return false;
    }
    let bytes = path.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        return true;
    }
    if let Some(rest) = path.strip_prefix(r"\\") {
        if let Some((host, share)) = rest.split_once('\\') {
            return !host.is_empty() && !share.is_empty();
        }
    }
    false
}

/// Whether `path` is an absolute filesystem path for the current platform
/// (POSIX `/…` on macOS/Linux; drive-letter or UNC path on Windows) with no
/// NUL byte.
pub fn is_absolute_native_path(path: &str) -> bool {
    #[cfg(windows)]
    {
        is_absolute_windows_path(path)
    }
    #[cfg(not(windows))]
    {
        is_absolute_posix_path(path)
    }
}

/// The `file://` URI of the absolute POSIX `path`, percent-encoded.
///
/// A path that is not absolute is returned as it came: the panels only ever
/// answer absolute paths, and silently inventing a root would hide a bug.
pub fn file_uri(path: &str) -> String {
    if !is_absolute_posix_path(path) {
        return path.to_owned();
    }
    let mut uri = String::with_capacity(path.len() + 8);
    uri.push_str("file://");
    for byte in path.bytes() {
        if is_uri_path_byte(byte) {
            uri.push(char::from(byte));
        } else {
            uri.push('%');
            uri.push(hex_digit(byte >> 4));
            uri.push(hex_digit(byte & 0x0f));
        }
    }
    uri
}

/// The absolute POSIX path `uri` names, when it is a local one.
///
/// Accepts `file:///a/b`, `file://localhost/a/b` and the schema-less
/// `/a/b` the panels answer with, so callers can normalize input from any of
/// their sources through one function. Any other scheme, a remote host, a
/// relative path or malformed percent escapes answer `None` rather than a
/// best guess.
pub fn path_from_file_uri(uri: &str) -> Option<String> {
    let rest = match uri.strip_prefix("file:") {
        Some(rest) => rest,
        None if is_absolute_posix_path(uri) => uri,
        None => return None,
    };
    let path = if let Some(after_slashes) = rest.strip_prefix("//") {
        // `file://<authority><path>`: only the empty authority (`file:///…`)
        // and `localhost` name this machine.
        let (authority, path) = match after_slashes.find('/') {
            Some(at) => after_slashes.split_at(at),
            None => return None,
        };
        if !authority.is_empty() && !authority.eq_ignore_ascii_case("localhost") {
            return None;
        }
        path
    } else {
        rest
    };
    if !is_absolute_posix_path(path) {
        return None;
    }
    let decoded = percent_decode(path)?;
    is_absolute_posix_path(&decoded).then_some(decoded)
}

/// Whether `path`'s extension is `extension` (ASCII case-insensitive).
pub fn has_extension(path: &str, extension: &str) -> bool {
    let extension = extension.trim_start_matches('.');
    if extension.is_empty() {
        return false;
    }
    match path.rsplit_once('.') {
        Some((_, found)) if !found.is_empty() => found.eq_ignore_ascii_case(extension),
        _ => false,
    }
}

/// `path` with `extension` appended unless it already ends with it.
///
/// Save panels append the first allowed extension themselves when the user
/// leaves it out, but the answer is normalized here too: the path the app
/// writes to must be the file type the format requires whatever the panel's
/// version-specific behavior was.
pub fn ensure_extension(path: &str, extension: &str) -> String {
    let extension = extension.trim_start_matches('.');
    if extension.is_empty() || has_extension(path, extension) {
        return path.to_owned();
    }
    format!("{path}.{extension}")
}

/// A usable file name from `name`, falling back to `fallback`.
///
/// Removes what a path or a save panel's name field must not carry: path
/// separators and NUL, the `:` and line-break characters macOS forbids in a
/// Finder name, leading and trailing whitespace and leading dots (a hidden
/// file). Empty, or only such characters, answers `fallback` so a save panel
/// never opens with a blank name that fails validation.
pub fn sanitize_file_name(name: &str, fallback: &str) -> String {
    let cleaned: String = name
        .chars()
        .filter(|c| !matches!(c, '/' | '\\' | ':' | '\0' | '\n' | '\r'))
        .collect();
    let cleaned = cleaned.trim().trim_start_matches('.').trim();
    if cleaned.is_empty() {
        return fallback.to_owned();
    }
    // 255 bytes is the per-component limit on APFS/HFS+; leave the extension
    // room by truncating the stem on a character boundary.
    const MAX_STEM_BYTES: usize = 200;
    if cleaned.len() <= MAX_STEM_BYTES {
        return cleaned.to_owned();
    }
    let mut end = MAX_STEM_BYTES;
    while end > 0 && !cleaned.is_char_boundary(end) {
        end -= 1;
    }
    cleaned[..end].trim_end_matches('.').trim_end().to_owned()
}

/// Whether `byte` may appear unescaped in a URI path (RFC 3986 §3.3).
fn is_uri_path_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'-' | b'.'
                | b'_'
                | b'~'
                | b'/'
                | b':'
                | b'@'
                | b'!'
                | b'$'
                | b'&'
                | b'\''
                | b'('
                | b')'
                | b'*'
                | b'+'
                | b','
                | b';'
                | b'='
        )
}

fn hex_digit(nibble: u8) -> char {
    char::from(if nibble < 10 {
        b'0' + nibble
    } else {
        b'A' + nibble - 10
    })
}

/// Decodes `%XX` escapes into UTF-8; `None` on a malformed escape or invalid
/// UTF-8.
fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = hex_value(*bytes.get(index + 1)?)?;
            let low = hex_value(*bytes.get(index + 2)?)?;
            out.push((high << 4) | low);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_paths_round_trip() {
        assert_eq!(
            file_uri("/Users/a/Movies/clip.mp4"),
            "file:///Users/a/Movies/clip.mp4"
        );
        assert_eq!(
            path_from_file_uri("file:///Users/a/Movies/clip.mp4").as_deref(),
            Some("/Users/a/Movies/clip.mp4")
        );
        // A schema-less absolute path is accepted (the panels' own answer).
        assert_eq!(
            path_from_file_uri("/Users/a/clip.mp4").as_deref(),
            Some("/Users/a/clip.mp4")
        );
    }

    #[test]
    fn spaces_hashes_and_unicode_are_encoded_and_decoded() {
        let path = "/Users/a/My Movies/100% #1 – ünïcode.mp4";
        let uri = file_uri(path);
        assert!(
            uri.starts_with("file:///Users/a/My%20Movies/100%25%20%231"),
            "encoded: {uri}"
        );
        assert!(!uri.contains(' '), "no raw spaces in a URI: {uri}");
        assert!(
            !uri.contains('#'),
            "no raw fragment markers in a URI: {uri}"
        );
        assert!(uri.is_ascii(), "a URI is ASCII: {uri}");
        assert_eq!(path_from_file_uri(&uri).as_deref(), Some(path));
    }

    #[test]
    fn non_local_and_malformed_uris_are_rejected() {
        assert_eq!(path_from_file_uri("https://example.com/a.mp4"), None);
        assert_eq!(path_from_file_uri("file://server/share/a.mp4"), None);
        assert_eq!(
            path_from_file_uri("file://localhost/a.mp4").as_deref(),
            Some("/a.mp4")
        );
        assert_eq!(path_from_file_uri("file:relative/a.mp4"), None);
        assert_eq!(path_from_file_uri("file:///a/%ZZ.mp4"), None);
        assert_eq!(path_from_file_uri("file:///a/%FF.mp4"), None);
        assert_eq!(file_uri("relative/clip.mp4"), "relative/clip.mp4");
    }

    #[test]
    fn extensions_are_case_insensitive_and_appended_once() {
        assert!(has_extension("/a/B.MKV", "mkv"));
        assert!(has_extension("/a/b.gpls", ".gpls"));
        assert!(!has_extension("/a/b", "gpls"));
        assert!(!has_extension("/a/b.mkv.part", "mkv"));
        assert_eq!(ensure_extension("/a/b", "gpls"), "/a/b.gpls");
        assert_eq!(ensure_extension("/a/b.gpls", "gpls"), "/a/b.gpls");
        assert_eq!(ensure_extension("/a/b.GPLS", "gpls"), "/a/b.GPLS");
        assert_eq!(ensure_extension("/a/b.v2", "gpls"), "/a/b.v2.gpls");
        assert_eq!(ensure_extension("/a/b", ""), "/a/b");
    }

    #[test]
    fn windows_absolute_paths_accept_drive_and_unc_and_reject_relative() {
        assert!(is_absolute_windows_path(r"C:\Users\alice\clip.mp4"));
        assert!(is_absolute_windows_path("D:/Movies/clip.mp4"));
        assert!(is_absolute_windows_path(r"\\fileserver\media\clip.mp4"));
        assert!(!is_absolute_windows_path(r"relative\clip.mp4"));
        assert!(!is_absolute_windows_path("C:relative.mp4"));
        assert!(!is_absolute_windows_path(r"\\onlyhost"));
        assert!(!is_absolute_windows_path("C:\\bad\0.mp4"));
        assert!(!is_absolute_windows_path(""));
    }

    #[test]
    fn file_names_lose_paths_and_fall_back() {
        assert_eq!(
            sanitize_file_name("My Grid.gpls", "Playlist.gpls"),
            "My Grid.gpls"
        );
        assert_eq!(sanitize_file_name("a/b/c.gpls", "x"), "abc.gpls");
        assert_eq!(sanitize_file_name("  .hidden  ", "x"), "hidden");
        assert_eq!(sanitize_file_name("   ", "fallback.gpls"), "fallback.gpls");
        assert_eq!(sanitize_file_name("/", "fallback"), "fallback");
        assert_eq!(sanitize_file_name("a:b\nc", "x"), "abc");
        let long = "x".repeat(400);
        let trimmed = sanitize_file_name(&long, "x");
        assert!(
            trimmed.len() <= 200,
            "a long name is truncated: {}",
            trimmed.len()
        );
    }
}
