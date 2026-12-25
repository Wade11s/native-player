//! Which files a folder scan and the intake accept, by extension alone.
//!
//! The three sets are upstream GridPlayer's, transcribed from
//! `gridplayer/params/extensions.py` at commit
//! `0d395209d6a59a98c64019ab0fbe92d147602f83` and pinned by the
//! `library_oracle` test against
//! `tests/fixtures/library/upstream_oracle.json`. They are deliberately
//! wider than [`crate::platform::media`]'s panel lists: the panels offer the
//! containers the open dialog should show, while a folder of a GridPlayer
//! playlist must step through every format libmpv can demux, exactly as
//! upstream did.
//!
//! `has_extension` reproduces upstream's `name.rpartition(".")` rule: the
//! **last** dot separates the extension, no dot at all means no extension,
//! and the comparison is case-insensitive. `media_kind` reproduces
//! upstream's classification, including `SOUND_FIRST_EXT` (an `.ogg` or
//! `.mp2` is sound, though both are also video containers) and the rule that
//! a `.strm` file is a video whatever its one link points at.

/// Upstream `SUPPORTED_VIDEO_EXT` (VLC's list, 67 containers), lower case.
pub const SUPPORTED_VIDEO_EXT: &[&str] = &[
    "3g2", "3gp", "3gp2", "3gpp", "amv", "asf", "avi", "bik", "crf", "divx", "drc", "dv", "dvr-ms",
    "evo", "f4v", "flv", "gvi", "gxf", "h265", "hevc", "iso", "m1v", "m2t", "m2ts", "m2v", "m4v",
    "mkv", "mov", "mp2", "mp2v", "mp4", "mp4v", "mpe", "mpeg", "mpeg1", "mpeg2", "mpeg4", "mpg",
    "mpv2", "mts", "mtv", "mxf", "mxg", "nsv", "nuv", "ogg", "ogm", "ogv", "ogx", "ps", "rec",
    "rm", "rmvb", "rpl", "thp", "tod", "ts", "tts", "txd", "vob", "vro", "webm", "wm", "wmv",
    "wtv", "xesc",
];

/// Upstream `SUPPORTED_AUDIO_EXT` (VLC's list, 58 containers), lower case.
pub const SUPPORTED_AUDIO_EXT: &[&str] = &[
    "3ga", "669", "a52", "aac", "ac3", "adt", "adts", "aif", "aifc", "aiff", "amb", "amr", "aob",
    "ape", "au", "awb", "caf", "dts", "flac", "it", "kar", "m4a", "m4b", "m4p", "m5p", "mka",
    "mlp", "mod", "mp1", "mp2", "mp3", "mpa", "mpc", "mpga", "mus", "oga", "ogg", "oma", "opus",
    "qcp", "ra", "rmi", "s3m", "sid", "spx", "tak", "thd", "tta", "voc", "vqf", "w64", "wav",
    "wma", "wv", "xa", "xm",
];

/// Upstream `SUPPORTED_IMAGE_EXT`: still pictures, kept out of a folder of
/// videos unless the cell asks for pictures too.
pub const SUPPORTED_IMAGE_EXT: &[&str] = &[
    "apng", "avif", "bmp", "gif", "heic", "heif", "jfif", "jpeg", "jpg", "jxl", "png", "tif",
    "tiff", "webp",
];

/// Upstream `SUPPORTED_STRM_EXT`: a text file holding one link.
pub const SUPPORTED_STRM_EXT: &[&str] = &["strm"];

/// Upstream `SOUND_FIRST_EXT`: in both lists, but nearly always sound.
pub const SOUND_FIRST_EXT: &[&str] = &["mp2", "ogg"];

/// What a file is, by its extension alone — upstream `MediaKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MediaKind {
    /// A video container.
    Video,
    /// A sound container.
    Audio,
    /// A still picture.
    Picture,
}

impl MediaKind {
    /// The exact upstream `MediaKind` value (`"video"`, `"audio"`,
    /// `"picture"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Picture => "picture",
        }
    }

    /// Every kind, video first (upstream's declaration order).
    pub const ALL: [Self; 3] = [Self::Video, Self::Audio, Self::Picture];
}

/// The extension of `name`: the text after the last dot, lower-cased, or
/// `None` when the name has no dot (`name.rpartition(".")`).
pub fn extension_of(name: &str) -> Option<String> {
    name.rsplit_once('.')
        .map(|(_, extension)| extension.to_lowercase())
}

/// Upstream `has_extension`: whether the name ends in one of these,
/// case-insensitively and compared without the dot.
pub fn has_extension(name: &str, extensions: &[&str]) -> bool {
    extension_of(name).is_some_and(|extension| {
        extensions
            .iter()
            .any(|known| known.eq_ignore_ascii_case(&extension))
    })
}

/// Upstream `is_picture_name`.
pub fn is_picture_name(name: &str) -> bool {
    has_extension(name, SUPPORTED_IMAGE_EXT)
}

/// Upstream `is_strm_file_name`.
pub fn is_strm_file_name(name: &str) -> bool {
    has_extension(name, SUPPORTED_STRM_EXT)
}

/// Whether a name is a video, a sound or a picture container (`shall be
/// stepped through`: upstream's `SUPPORTED_MEDIA_EXT | SUPPORTED_IMAGE_EXT`).
pub fn is_media_file_name(name: &str) -> bool {
    has_extension(name, SUPPORTED_VIDEO_EXT)
        || has_extension(name, SUPPORTED_AUDIO_EXT)
        || has_extension(name, SUPPORTED_IMAGE_EXT)
        || is_strm_file_name(name)
}

/// A file a cell may play: a video, a sound, or a `.strm` file (a picture
/// is shown, not played, and is not what "next file" finds on its own).
pub fn is_playable_file_name(name: &str) -> bool {
    has_extension(name, SUPPORTED_VIDEO_EXT)
        || has_extension(name, SUPPORTED_AUDIO_EXT)
        || is_strm_file_name(name)
}

/// Upstream `media_kind`: what a file is by its extension alone.
///
/// A `.strm` file is a video whatever its link is to; an extension in both
/// the video and the audio list counts as a video, except `.mp2` and `.ogg`
/// (`SOUND_FIRST_EXT`).
pub fn media_kind(name: &str) -> MediaKind {
    let Some(extension) = extension_of(name) else {
        return MediaKind::Video;
    };

    if SUPPORTED_IMAGE_EXT.contains(&extension.as_str()) {
        return MediaKind::Picture;
    }

    let is_audio = SUPPORTED_AUDIO_EXT.contains(&extension.as_str());
    let is_video = SUPPORTED_VIDEO_EXT.contains(&extension.as_str());

    if is_audio && (!is_video || SOUND_FIRST_EXT.contains(&extension.as_str())) {
        return MediaKind::Audio;
    }

    MediaKind::Video
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_is_taken_after_the_last_dot() {
        assert_eq!(extension_of("clip.MP4").as_deref(), Some("mp4"));
        assert_eq!(extension_of("a.b.mkv").as_deref(), Some("mkv"));
        assert_eq!(extension_of("no-extension"), None);
        assert_eq!(extension_of("trailing.").as_deref(), Some(""));
        assert!(!has_extension("trailing.", SUPPORTED_VIDEO_EXT));
        assert!(!has_extension("mp4", SUPPORTED_VIDEO_EXT));
        assert!(has_extension("clip.Mp4", SUPPORTED_VIDEO_EXT));
    }

    #[test]
    fn media_kind_mirrors_upstream_classification() {
        assert_eq!(media_kind("clip.mp4"), MediaKind::Video);
        assert_eq!(media_kind("track.flac"), MediaKind::Audio);
        assert_eq!(media_kind("cover.JPG"), MediaKind::Picture);
        // In both lists: sound first for `mp2`/`ogg`, a video otherwise.
        assert_eq!(media_kind("sound.mp2"), MediaKind::Audio);
        assert_eq!(media_kind("sound.ogg"), MediaKind::Audio);
        assert_eq!(media_kind("clip.ogg"), MediaKind::Audio);
        assert_eq!(media_kind("clip.mkv"), MediaKind::Video);
        // Unknown counts as a video (`media_kind`'s fallback), never a panic.
        assert_eq!(media_kind("notes.txt"), MediaKind::Video);
        assert_eq!(media_kind("no-extension"), MediaKind::Video);
    }

    #[test]
    fn media_names_include_pictures_and_strm_files() {
        assert!(is_media_file_name("cover.png"));
        assert!(is_media_file_name("link.strm"));
        assert!(!is_media_file_name("notes.txt"));
        assert!(!is_playable_file_name("cover.png"));
        assert!(is_playable_file_name("link.strm"));
        assert!(is_playable_file_name("track.aiff"));
    }

    #[test]
    fn the_panel_lists_stay_inside_the_scan_lists() {
        // A file the open panel offers must be a file the scan finds: the
        // two doors into the grid cannot disagree.
        for extension in crate::platform::media::VIDEO_EXTENSIONS {
            assert!(
                SUPPORTED_VIDEO_EXT.contains(extension),
                "panel video extension {extension} missing from the scan set"
            );
        }
        for extension in crate::platform::media::AUDIO_EXTENSIONS {
            assert!(
                SUPPORTED_AUDIO_EXT.contains(extension),
                "panel audio extension {extension} missing from the scan set"
            );
        }
    }

    #[test]
    fn every_extension_is_lower_case_and_dotless() {
        for set in [
            SUPPORTED_VIDEO_EXT,
            SUPPORTED_AUDIO_EXT,
            SUPPORTED_IMAGE_EXT,
            SUPPORTED_STRM_EXT,
        ] {
            for extension in set {
                assert_eq!(*extension, extension.to_lowercase());
                assert!(!extension.contains('.'));
            }
        }
    }
}
