//! What the panels offer: the video, audio, playlist and snapshot file types.
//!
//! One list, shared by the macOS panels and by every later consumer (drag and
//! drop intake, CLI arguments, `openFiles`), so the app can never accept a
//! folder of clips through one door and reject it through another. The
//! extensions mirror `nsh.json`'s `fileTypes` and the SPEC's macOS local
//! scope (§2.1); `nsh.json` stays authoritative for what Launch Services
//! offers to open, this list for what the panels enable.

/// Video container extensions the open panel offers, lower case, no dots.
///
/// These are the containers libmpv's FFmpeg demuxers open on macOS (SPEC
/// §7.2); they match `nsh.json`'s `Video` file type entry order for entry.
pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mov", "mkv", "avi", "webm", "mpg", "mpeg", "ts", "m2ts", "mts", "wmv", "flv",
    "3gp", "ogv",
];

/// Audio extensions a folder scan may pick up (SPEC §2.1: local audio files
/// play in the grid's cells too). The panel itself opens video containers;
/// folders bring their audio alongside.
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "m4a", "aac", "flac", "wav", "ogg", "oga", "opus", "wma", "aif", "aiff", "caf", "mka",
];

/// GridPlayer playlist extension (SPEC §6.1): the only playlist format v1
/// reads and writes.
pub const PLAYLIST_EXTENSION: &str = "gpls";

/// Snapshot extension: what `saveSnapshot` writes (SPEC §9.8).
pub const SNAPSHOT_EXTENSION: &str = "png";

/// One named group of extensions, as a platform dialog shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileFilter {
    /// What the panel shows for the group (`"Video"`).
    pub name: &'static str,
    /// The extensions it enables, lower case, no dots.
    pub extensions: &'static [&'static str],
}

/// The video files the user picks with `Panel.pickVideos`.
pub const VIDEO_FILTER: FileFilter = FileFilter {
    name: "Video",
    extensions: VIDEO_EXTENSIONS,
};

/// The `.gpls` playlists `Panel.pickPlaylist` and `Panel.savePlaylist` use.
pub const PLAYLIST_FILTER: FileFilter = FileFilter {
    name: "GridPlayer Playlist",
    extensions: &[PLAYLIST_EXTENSION],
};

/// What `Panel.saveSnapshot` writes.
pub const SNAPSHOT_FILTER: FileFilter = FileFilter {
    name: "PNG Image",
    extensions: &[SNAPSHOT_EXTENSION],
};

/// Whether `path` is one of `VIDEO_EXTENSIONS` (case-insensitive), which is
/// also what the folder intake uses to tell playable files from the rest.
pub fn is_video(path: &str) -> bool {
    matches_extension(path, VIDEO_EXTENSIONS)
}

/// Whether `path` is one of `AUDIO_EXTENSIONS` (case-insensitive).
pub fn is_audio(path: &str) -> bool {
    matches_extension(path, AUDIO_EXTENSIONS)
}

/// Whether `path` is a `.gpls` playlist (case-insensitive).
pub fn is_playlist(path: &str) -> bool {
    matches_extension(path, &[PLAYLIST_EXTENSION])
}

/// Whether `path` is media the grid can play (video or audio).
pub fn is_media(path: &str) -> bool {
    is_video(path) || is_audio(path)
}

fn matches_extension(path: &str, extensions: &[&str]) -> bool {
    extensions
        .iter()
        .any(|extension| super::paths::has_extension(path, extension))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_audio_and_playlist_recognition() {
        assert!(is_video("/a/clip.MP4"));
        assert!(is_video("/a/clip.mkv"));
        assert!(is_video("/a/clip.m2ts"));
        assert!(!is_video("/a/clip.mp3"));
        assert!(!is_video("/a/clip.gpls"));
        assert!(!is_video("/a/clip"));
        assert!(is_audio("/a/track.flac"));
        assert!(is_media("/a/track.flac"));
        assert!(is_media("/a/clip.webm"));
        assert!(!is_media("/a/clip.txt"));
        assert!(is_playlist("/a/list.GPLS"));
        assert!(!is_playlist("/a/list.m3u"));
    }

    #[test]
    fn filters_carry_the_lists_the_panels_enable() {
        assert_eq!(VIDEO_FILTER.name, "Video");
        assert!(VIDEO_FILTER.extensions.contains(&"mkv"));
        assert_eq!(VIDEO_FILTER.extensions, VIDEO_EXTENSIONS);
        assert_eq!(PLAYLIST_FILTER.extensions, [PLAYLIST_EXTENSION]);
        assert_eq!(SNAPSHOT_FILTER.extensions, [SNAPSHOT_EXTENSION]);
        assert!(
            VIDEO_EXTENSIONS
                .iter()
                .all(|extension| !extension.contains('.')),
            "extensions carry no dots"
        );
        assert!(
            VIDEO_EXTENSIONS
                .iter()
                .all(|extension| extension.to_lowercase() == *extension),
            "extensions are lower case"
        );
        // The Launch Services declarations in `nsh.json` and the panel list
        // cannot drift apart: a file the Finder offers to open must be one
        // the open panel enables.
        let manifest = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../nsh.json"),
        )
        .expect("nsh.json is readable");
        let manifest: serde_json::Value =
            serde_json::from_str(&manifest).expect("nsh.json is JSON");
        let declared: Vec<&str> = manifest["fileTypes"]
            .as_array()
            .expect("fileTypes is an array")
            .iter()
            .find(|entry| entry["name"] == "Video")
            .expect("a Video file type")
            .get("extensions")
            .and_then(|value| value.as_array())
            .expect("extensions is an array")
            .iter()
            .filter_map(|value| value.as_str())
            .collect();
        assert_eq!(declared, VIDEO_EXTENSIONS, "nsh.json and the panel list");
    }
}
