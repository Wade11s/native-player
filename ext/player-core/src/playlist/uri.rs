//! Path and URI rules for `.gpls`, ported from `gridplayer/models/video_uri.py`.
//!
//! A video's `uri` is either a **URL string** — anything containing `"://"` —
//! which is kept verbatim, or a **local path**, which is written as a plain
//! POSIX path string (`videos/Clip A.mp4`, `../videos/Clip A.mp4`), never as a
//! `file://` URL (verified by the oracle fixtures). Local paths are made
//! absolute against the playlist's `base_dir` on load and relativized against
//! the target file's directory on save.
//!
//! Paths are only ever normalized **lexically** (`os.path.normpath` in
//! upstream): `..` collapses, symlinks are not resolved, so a playlist stays
//! portable (SPEC §6.6).

use std::path::{Component, Path, PathBuf};

/// Whether a `uri` is a URL string rather than a local path.
///
/// Upstream's whole test is `"://" in uri` — so `file://` strings are URLs too
/// and hold streaming-style semantics: no existence check, no relativization.
pub fn is_url(uri: &str) -> bool {
    uri.contains("://")
}

/// Whether a `uri` is a local path (the branch that is validated against the
/// filesystem on load).
pub fn is_local_path(uri: &str) -> bool {
    !is_url(uri)
}

/// The local path a `uri` names, or `None` for a URL string.
pub fn local_path(uri: &str) -> Option<&Path> {
    if is_url(uri) {
        None
    } else {
        Some(Path::new(uri))
    }
}

/// Whether a local path exists **and is a file** — upstream's `FilePath`
/// validation, which is what decides whether a missing entry loads.
pub fn is_existing_file(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|meta| meta.is_file())
        .unwrap_or(false)
}

/// Join `path` onto `base` and collapse `.`/`..` without touching the
/// filesystem (upstream `os.path.normpath`).
pub fn normalize_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();

    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                // `..` at the root stays there, as `normpath` keeps it.
                if !out.pop() && !out.has_root() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }

    if out.as_os_str().is_empty() {
        // normpath("") is ".", and an empty relative path names the cwd.
        if path.is_absolute() {
            return PathBuf::from("/");
        }
        return PathBuf::from(".");
    }

    out
}

/// Whether `path` is absolute on this OS OR a POSIX-rooted path (`/…`) from a
/// playlist created on macOS/Linux.
fn is_absolute_or_posix_root(path: &Path) -> bool {
    path.is_absolute() || path.to_string_lossy().starts_with('/')
}

/// Make `path` absolute without resolving symlinks: `os.path.abspath`.
fn absolute_path(path: &Path) -> PathBuf {
    if is_absolute_or_posix_root(path) {
        return normalize_path(path);
    }

    match std::env::current_dir() {
        Ok(cwd) => normalize_path(&cwd.join(path)),
        // No cwd to join onto (deleted while running): keep it as it is
        // rather than fail the whole playlist.
        Err(_) => normalize_path(path),
    }
}

/// Resolve a `uri` as upstream `parse_uri` does.
///
/// - a URL string (`"://"`) comes back unchanged;
/// - a relative path is joined onto `base_dir` and normalized;
/// - an absolute path is normalized;
/// - without a `base_dir`, a relative path is made absolute against the
///   process working directory.
pub fn parse_uri(uri: &str, base_dir: Option<&Path>) -> String {
    if is_url(uri) {
        return uri.to_owned();
    }

    let path = Path::new(uri);

    if is_absolute_or_posix_root(path) {
        return path_to_uri(&normalize_path(path));
    }

    match base_dir {
        Some(base_dir) => path_to_uri(&normalize_path(&absolute_path(base_dir).join(path))),
        None => path_to_uri(&absolute_path(path)),
    }
}

/// A local path as the `.gpls` writes it: a plain POSIX-slash path string
/// (matching upstream `Path.as_posix()` across platforms).
pub fn path_to_uri(path: &Path) -> String {
    #[cfg(windows)]
    {
        path.to_string_lossy().replace('\\', "/")
    }
    #[cfg(not(windows))]
    {
        path.to_string_lossy().into_owned()
    }
}

/// Rewrite an absolute path relative to `base_dir`, as `os.path.relpath` +
/// `as_posix()` (upstream `relativize_uri`).
pub fn relativize_uri(uri: &str, base_dir: &Path) -> String {
    if is_url(uri) {
        return uri.to_owned();
    }

    let target = absolute_path(Path::new(uri));
    let base = absolute_path(base_dir);

    let target_parts: Vec<Component<'_>> = target.components().collect();
    let base_parts: Vec<Component<'_>> = base.components().collect();

    // On Windows, two paths on different drives (or one Windows drive path and
    // one POSIX-rooted path) cannot be relativized; keep the absolute path.
    let target_prefix = target_parts.first().filter(|c| matches!(c, Component::Prefix(_)));
    let base_prefix = base_parts.first().filter(|c| matches!(c, Component::Prefix(_)));
    if target_prefix != base_prefix {
        return path_to_uri(&target);
    }

    let shared = target_parts
        .iter()
        .zip(base_parts.iter())
        .take_while(|(left, right)| left == right)
        .count();

    let mut parts: Vec<String> = Vec::new();

    for component in &base_parts[shared..] {
        if matches!(component, Component::Normal(_)) {
            parts.push("..".to_owned());
        }
    }

    for component in &target_parts[shared..] {
        parts.push(component.as_os_str().to_string_lossy().into_owned());
    }

    if parts.is_empty() {
        return ".".to_owned();
    }

    parts.join("/")
}

/// `_dump_uri`: the way a local path (or URL) is written to the file.
///
/// URLs are written verbatim; local paths are relativized against `base_dir`
/// when the playlist saves relative paths and the path is absolute, else
/// written as they are.
pub fn dump_uri(uri: &str, relative: bool, base_dir: Option<&Path>) -> String {
    if is_url(uri) {
        return uri.to_owned();
    }

    match base_dir {
        Some(base_dir) if relative && is_absolute_or_posix_root(Path::new(uri)) => {
            relativize_uri(uri, base_dir)
        }
        _ => uri.to_owned(),
    }
}

/// The `base_dir` of a playlist file: its absolute parent directory
/// (upstream `_playlist_base_dir`).
pub fn playlist_base_dir(filename: &Path) -> PathBuf {
    let absolute = absolute_path(filename);

    let parent = absolute
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("/"));
    #[cfg(windows)]
    {
        if filename.to_string_lossy().starts_with('/') {
            return PathBuf::from(path_to_uri(&parent));
        }
    }
    parent
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_keep_their_whole_test() {
        // Upstream's test is just `"://" in uri`, so `file://` counts too.
        assert!(is_url("https://example.com/a.mp4"));
        assert!(is_url("file:///tmp/a.mp4"));
        assert!(is_url("rtsp://host/a"));
        assert!(!is_url("/tmp/a.mp4"));
        assert!(!is_url("videos/a.mp4"));
        assert!(
            !is_url("videos/weird#name 100%.mp4"),
            "plain paths with # and % are paths, not URL fragments",
        );
    }

    #[test]
    fn parse_uri_joins_and_collapses_without_resolving_symlinks() {
        let base = Path::new("/base/dir");
        assert_eq!(
            parse_uri("../videos/a.mp4", Some(base)),
            "/base/videos/a.mp4",
        );
        assert_eq!(
            parse_uri("videos/a.mp4", Some(base)),
            "/base/dir/videos/a.mp4"
        );
        assert_eq!(parse_uri("/abs/a.mp4", Some(base)), "/abs/a.mp4");
        assert_eq!(
            parse_uri("https://example.com/a", Some(base)),
            "https://example.com/a",
        );
        assert_eq!(parse_uri("/abs/./x/../y.mp4", None), "/abs/y.mp4");
    }

    #[test]
    fn relative_paths_for_a_saved_playlist() {
        let base = Path::new("/base/media/nested");
        assert_eq!(
            relativize_uri("/base/videos/Clip A.mp4", base),
            "../../videos/Clip A.mp4",
        );
        assert_eq!(relativize_uri("/base/media/nested/a.mp4", base), "a.mp4");
        assert_eq!(
            relativize_uri("https://example.com/a", base),
            "https://example.com/a"
        );
    }

    #[test]
    fn dump_uri_only_relativizes_when_asked() {
        let base = Path::new("/base/dir");
        assert_eq!(dump_uri("/base/dir/a.mp4", true, Some(base)), "a.mp4");
        assert_eq!(
            dump_uri("/base/dir/a.mp4", false, Some(base)),
            "/base/dir/a.mp4",
        );
        assert_eq!(dump_uri("a.mp4", true, Some(base)), "a.mp4");
        assert_eq!(
            dump_uri("http://a/b", true, Some(base)),
            "http://a/b",
            "URLs are never relativized",
        );
    }

    #[test]
    fn playlist_base_dir_is_the_absolute_parent() {
        assert_eq!(
            playlist_base_dir(Path::new("/tmp/x/media/list.gpls")),
            PathBuf::from("/tmp/x/media"),
        );
    }

    #[test]
    fn missing_files_are_not_existing_files() {
        assert!(!is_existing_file(Path::new("/tmp/np-no-such-file-8.mp4")));
        assert!(!is_existing_file(Path::new("/tmp")), "a folder is no file");
    }
}
