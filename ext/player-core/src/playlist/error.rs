//! Whole-file `.gpls` errors, with upstream GridPlayer's own message strings.
//!
//! Upstream raises plain `ValueError("Playlist format is not valid")` for
//! every envelope problem (bad JSON, non-object root, wrong `format`,
//! `version` 0/boolean/string/negative, non-object `settings`, text that is
//! neither JSON nor `#GRIDPLAYER`) and `UnsupportedPlaylistVersion` for a
//! `version` newer than this build understands. Pydantic `ValidationError`s
//! (e.g. `video_defaults.cell_view_mode` holding a value that is no view
//! mode) are user-visible as an invalid playlist too, so they map to
//! [`PlaylistError::InvalidPlaylist`] — see `docs/SPEC.md` §6.7.

use std::path::PathBuf;

/// Why a whole playlist file could not be used.
///
/// Per-video problems never surface here: a single bad entry is skipped and
/// reported in [`crate::playlist::PlaylistLoadReport`], as upstream does
/// (`playlist.py` `_parse_json_videos`).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlaylistError {
    /// The file is a `.gpls` of a newer format version than this build reads.
    #[error("Playlist format version {version} is not supported")]
    UnsupportedVersion {
        /// The `version` the file declares.
        version: i64,
    },

    /// Anything else that makes the file unusable as a playlist. Displayed to
    /// users as upstream does — the canonical message — while `detail` carries
    /// the concrete reason for logs and tests.
    #[error("Playlist format is not valid")]
    InvalidPlaylist {
        /// The concrete reason, e.g. `expected value at line 1 column 1`.
        detail: String,
    },

    /// The file could not be read or written.
    #[error("playlist {operation} failed for {path}: {message}")]
    Io {
        /// `read` or `write`.
        operation: &'static str,
        /// The file that could not be read or written.
        path: PathBuf,
        /// The underlying OS error's message.
        message: String,
    },
}

impl PlaylistError {
    /// The canonical invalid-playlist error, with the reason kept for logs.
    pub fn invalid(detail: impl Into<String>) -> Self {
        Self::InvalidPlaylist {
            detail: detail.into(),
        }
    }

    /// The unsupported-version error for a file's declared `version`.
    pub fn unsupported_version(version: i64) -> Self {
        Self::UnsupportedVersion { version }
    }

    /// A stable machine code for TSX to branch on, independent of the message
    /// wording.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnsupportedVersion { .. } => "unsupported_version",
            Self::InvalidPlaylist { .. } => "invalid_playlist",
            Self::Io { .. } => "io",
        }
    }

    /// The reason behind an [`PlaylistError::InvalidPlaylist`], for logs and
    /// tests — never shown to users, who get the canonical message.
    pub fn detail(&self) -> Option<&str> {
        match self {
            Self::InvalidPlaylist { detail } => Some(detail),
            _ => None,
        }
    }
}

/// Convenience alias for the playlist codec's results.
pub type PlaylistResult<T> = Result<T, PlaylistError>;

#[cfg(test)]
mod tests {
    use super::PlaylistError;

    #[test]
    fn messages_match_upstream_strings() {
        assert_eq!(
            PlaylistError::unsupported_version(2).to_string(),
            "Playlist format version 2 is not supported",
        );
        assert_eq!(
            PlaylistError::invalid("boom").to_string(),
            "Playlist format is not valid",
        );
        assert_eq!(
            PlaylistError::invalid("boom").detail(),
            Some("boom"),
            "the detail stays available for logs even though users see the \
             canonical message",
        );
        assert_eq!(
            PlaylistError::invalid("boom").code(),
            "invalid_playlist",
            "TSX branches on stable codes, not on message text",
        );
    }
}
