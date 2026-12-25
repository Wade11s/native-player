//! The TSX seam: a tiny summary of a `.gpls` text, for a headless smoke test.
//!
//! The real work stays in Rust and is covered by `cargo test`; this module
//! exists so the TSX side can prove the playlist codec is reachable across the
//! bridge (and so `PlaylistCodec.inspect` can back a future "open playlist…"
//! pre-flight without loading anything into cells).
//!
//! It takes text, not a path: no filesystem, no state, and therefore no way for
//! a UI test to depend on machine-specific files.

use nsh_core::prelude::*;
use serde::Serialize;

use super::error::PlaylistResult;

/// What a `.gpls` text turned out to be, as one flat object TSX can read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistInspection {
    /// Whether the text is a playlist this build can open.
    pub ok: bool,
    /// How many videos loaded (0 when the file is invalid).
    pub video_count: usize,
    /// How many loaded videos are local files (what can play here).
    pub local_count: usize,
    /// How many loaded videos are network/streaming entries.
    pub non_local_count: usize,
    /// The format the text is in: `"json"` or `"legacy"` (`None` when invalid).
    pub format: Option<String>,
    /// A stable machine code for the failure: `unsupported_version`,
    /// `invalid_playlist`, `io`. `None` when the text is a valid playlist.
    pub error_code: Option<String>,
    /// The canonical message a user would see, as upstream words it.
    pub error_message: Option<String>,
}

impl PlaylistInspection {
    /// A summary of a loaded document.
    fn from_document(document: &super::PlaylistDocument, format: &str) -> Self {
        let plan = document.local_playback_plan();

        Self {
            ok: true,
            video_count: document.playlist.videos.len(),
            local_count: plan.playable.len() + plan.missing_local.len(),
            non_local_count: plan.non_local.len(),
            format: Some(format.to_owned()),
            error_code: None,
            error_message: None,
        }
    }

    /// A summary of a failure, with the code TSX branches on.
    fn from_error(error: &super::PlaylistError) -> Self {
        Self {
            ok: false,
            video_count: 0,
            local_count: 0,
            non_local_count: 0,
            format: None,
            error_code: Some(error.code().to_owned()),
            error_message: Some(error.to_string()),
        }
    }
}

/// The playlist codec's TSX-facing module: `PlaylistCodec.inspect(text)`.
#[module]
pub struct PlaylistCodec;

#[module]
impl PlaylistCodec {
    /// Inspect `.gpls` text and return a JSON summary.
    ///
    /// `{"ok": true, "videoCount": 3, "localCount": 2, "nonLocalCount": 1,
    /// "format": "json", "errorCode": null, "errorMessage": null}` — or the same
    /// shape with `ok: false` and the error's canonical message, never a thrown
    /// exception, so a UI can show it.
    pub fn inspect(text: String) -> String {
        let summary = match inspect_text(&text) {
            Ok(document) => {
                let format = if text
                    .trim_start()
                    .trim_start_matches('\u{feff}')
                    .starts_with('{')
                {
                    "json"
                } else {
                    "legacy"
                };

                PlaylistInspection::from_document(&document, format)
            }
            Err(error) => PlaylistInspection::from_error(&error),
        };

        serde_json::to_string(&summary).unwrap_or_else(|_| {
            // Only a bug in the summary's own Serialize impl gets here.
            "{\"ok\":false,\"errorCode\":\"io\",\"errorMessage\":\"summary failed\"}".to_owned()
        })
    }
}

/// Inspect text the way the module does, for tests on both sides of the bridge.
///
/// No `base_dir`: a summary never touches the filesystem, so a relative path
/// stays relative and any local entry counts as local.
pub fn inspect_text(text: &str) -> PlaylistResult<super::PlaylistDocument> {
    super::parse_playlist_text(text, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspects_a_valid_playlist() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.mp4");
        std::fs::write(&file, b"fixture").unwrap();

        let summary = PlaylistCodec::inspect(format!(
            r#"{{"format": "gridplayer-playlist", "videos": [
                {{"uri": "{}"}},
                {{"uri": "https://example.com/live.m3u8"}}
            ]}}"#,
            file.display(),
        ));

        let value: serde_json::Value = serde_json::from_str(&summary).unwrap();

        assert_eq!(value["ok"], serde_json::json!(true));
        assert_eq!(value["format"], serde_json::json!("json"));
        assert_eq!(
            value["videoCount"],
            serde_json::json!(2),
            "with no base_dir both entries land in the file model",
        );
        assert_eq!(value["nonLocalCount"], serde_json::json!(1));
        assert_eq!(value["errorCode"], serde_json::Value::Null);
    }

    #[test]
    fn inspects_a_legacy_playlist() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.mp4");
        std::fs::write(&file, b"fixture").unwrap();

        let summary = PlaylistCodec::inspect(format!("#GRIDPLAYER\n{}\n", file.display()));
        let value: serde_json::Value = serde_json::from_str(&summary).unwrap();

        assert_eq!(value["ok"], serde_json::json!(true));
        assert_eq!(value["format"], serde_json::json!("legacy"));
    }

    #[test]
    fn an_invalid_playlist_reports_the_canonical_message_not_an_exception() {
        let summary = PlaylistCodec::inspect("nonsense".to_owned());
        let value: serde_json::Value = serde_json::from_str(&summary).unwrap();

        assert_eq!(value["ok"], serde_json::json!(false));
        assert_eq!(value["errorCode"], serde_json::json!("invalid_playlist"));
        assert_eq!(
            value["errorMessage"],
            serde_json::json!("Playlist format is not valid"),
        );

        let summary =
            PlaylistCodec::inspect(r#"{"format": "gridplayer-playlist", "version": 9}"#.to_owned());
        let value: serde_json::Value = serde_json::from_str(&summary).unwrap();
        assert_eq!(value["errorCode"], serde_json::json!("unsupported_version"));
        assert_eq!(
            value["errorMessage"],
            serde_json::json!("Playlist format version 9 is not supported"),
        );
    }
}
