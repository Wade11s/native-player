//! The legacy `#GRIDPLAYER` text format: read-only, never written.
//!
//! Upstream `_parse_legacy`:
//!
//! ```text
//! #GRIDPLAYER
//! #P:{"save_paths_relative": false, "video_defaults": {"rate": 1.25}}
//! #V0:{"volume": 55}
//! #V2:{"volume": 90}
//! /videos/Clip A.mp4
//! /videos/gone.mp4
//! /videos/Clip B.mkv
//! ```
//!
//! Rules, all taken from `models/playlist.py`:
//!
//! - Blank lines are ignored; the **first** remaining line must be `#GRIDPLAYER`.
//! - `#P:` lines hold a playlist payload as JSON. The **first** one wins
//!   (`next((model_validate_json(c[3:]) for c in …), cls())`), and a broken one
//!   fails the whole file.
//! - `#V{index}:{json}` lines hold one video's parameters, keyed by that index.
//! - Every other non-empty line is a path, in file order, zipped with the
//!   `#V{index}` parameters of its position.
//! - A path that does not load (missing file, bad value) is skipped, not fatal.
//!
//! Saving always writes JSON v1: upstream's `dumps` has exactly one output
//! format, and so does this.

use std::path::Path;

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::defaults::Defaults;
use super::error::{PlaylistError, PlaylistResult};
use super::json::{self, ParsedEntries};
use super::model::Playlist;
use super::uri::parse_uri;

/// The first line of every legacy playlist.
pub const LEGACY_MAGIC: &str = "#GRIDPLAYER";

/// Parse a legacy `#GRIDPLAYER` text playlist.
pub fn parse_legacy(
    text: &str,
    base_dir: Option<&Path>,
    defaults: &Defaults,
) -> PlaylistResult<(Playlist, ParsedEntries)> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();

    if lines.first() != Some(&LEGACY_MAGIC) {
        return Err(PlaylistError::invalid("no #GRIDPLAYER header"));
    }

    let mut entries = ParsedEntries::default();

    // The first `#P:` line is the playlist's own payload; a broken one fails the
    // file, as upstream's generator expression does on its first item.
    let mut playlist = match lines.iter().find(|line| line.starts_with("#P:")) {
        Some(params_line) => parse_params(&params_line[3..])?,
        None => Playlist::default(),
    };

    let video_params = parse_video_params(&lines)?;
    let paths = parse_video_paths(&lines);

    let mut videos = Vec::new();

    for (index, path) in paths.iter().enumerate() {
        let mut args = match video_params.get(&(index as i64)) {
            Some(Value::Object(params)) => params.clone(),
            // `Video(**non_dict)` raises `TypeError`, which `_parse_videos` does
            // not catch: a `#V` line whose payload is no object is a broken
            // file, not a skipped entry.
            Some(_) => {
                return Err(PlaylistError::invalid(format!(
                    "#V{index}: parameters are no object",
                )));
            }
            None => Map::new(),
        };

        args.insert("uri".to_owned(), Value::from(parse_uri(path, base_dir)));

        // Resolved first, so an entry kept for a file that is only away for now
        // still points at the same file from wherever the playlist is saved.
        let args = match json::resolve_video_entry(&Value::Object(args), base_dir) {
            Ok((args, _uri)) => args,
            // Resolving checks no file, so these cannot happen here; keeping the
            // arms total means a new check upstream cannot be forgotten.
            Err(json::VideoSkip::Invalid(reason)) => {
                entries.skipped_invalid.push((Some(index), reason));
                continue;
            }
            Err(json::VideoSkip::MissingLocal(uri)) => {
                entries.skipped_missing_local.push(uri);
                continue;
            }
        };

        let raw_entry = Value::Object(args.clone());
        // A legacy path list has no lists for a missing file to go on along.
        let no_lists = BTreeMap::new();

        match json::build_video(args, &no_lists, defaults) {
            Ok(video) => {
                if !video.is_local_file() {
                    entries.skipped_non_local.push(video.uri.clone());
                }
                videos.push(video);
            }
            Err(json::VideoSkip::Invalid(reason)) => {
                entries.skipped_invalid.push((Some(index), reason));
            }
            Err(json::VideoSkip::MissingLocal(uri)) => {
                entries.skipped_missing_local.push(uri);
                entries.skipped_missing_local_raw.push(raw_entry);
            }
        }
    }

    playlist.videos = videos;

    if let Some(snapshots) = playlist.settings.snapshots.as_mut() {
        json::resolve_snapshot_uris(snapshots, base_dir);
    }

    Ok((playlist, entries))
}

/// The `#P:` payload: a playlist as JSON, without the envelope.
fn parse_params(json_text: &str) -> PlaylistResult<Playlist> {
    let payload: Value = serde_json::from_str(json_text)
        .map_err(|error| PlaylistError::invalid(format!("#P: {error}")))?;

    let Value::Object(payload) = payload else {
        return Err(PlaylistError::invalid("#P: is no object"));
    };

    // The same shape `_parse_json` validates after it has popped the top-level
    // arrays out of `settings`. A `#P:` line that carries them is read the same
    // way; the paths on the lines after it replace the videos anyway.
    //
    // Upstream validates this payload with `Playlist.model_validate_json`, which
    // knows no `base_dir`, so paths here are taken as written.
    let (playlist, _) = json::parse_payload(payload, None, Defaults::global())?;

    Ok(playlist)
}

/// `_parse_video_params`: `#V{index}:{json}` lines, by index.
///
/// An index that is no integer, or a payload that is no JSON, is a broken file
/// (upstream's `int(v_idx)` and `json.loads` raise).
fn parse_video_params(lines: &[&str]) -> PlaylistResult<BTreeMap<i64, Value>> {
    let mut params = BTreeMap::new();

    for line in lines.iter().filter(|line| line.starts_with("#V")) {
        let (index, json_text) = line[2..].split_once(':').ok_or_else(|| {
            PlaylistError::invalid(format!("video parameters line has no index: {line}"))
        })?;

        let index: i64 = index.trim().parse().map_err(|_| {
            PlaylistError::invalid(format!("video parameters index is no integer: {line}"))
        })?;

        let value: Value = serde_json::from_str(json_text)
            .map_err(|error| PlaylistError::invalid(format!("#V{index}: {error}")))?;

        params.insert(index, value);
    }

    Ok(params)
}

/// `_parse_video_paths`: every non-empty line that is not a directive.
fn parse_video_paths(lines: &[&str]) -> Vec<String> {
    lines
        .iter()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| (*line).to_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_legacy_file_without_the_header_is_invalid() {
        let error = parse_legacy("#SOMETHING ELSE\n/tmp/a.mp4\n", None, Defaults::global());
        assert_eq!(
            error,
            Err(PlaylistError::invalid("no #GRIDPLAYER header")),
            "legacy text that is not a legacy playlist is the canonical error",
        );
        assert!(parse_legacy("", None, Defaults::global()).is_err());
    }

    #[test]
    fn paths_and_params_line_up_by_position() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first.mp4");
        let third = dir.path().join("third.mp4");
        std::fs::write(&first, b"fixture").unwrap();
        std::fs::write(&third, b"fixture").unwrap();

        let text = format!(
            "#GRIDPLAYER\n#V0:{{\"volume\": 55}}\n#V2:{{\"volume\": 90}}\n{}\n{}\n{}\n",
            first.display(),
            dir.path().join("missing.mp4").display(),
            third.display(),
        );

        let (playlist, entries) = parse_legacy(&text, Some(dir.path()), Defaults::global())
            .expect("the legacy playlist parses");

        assert_eq!(
            playlist.videos.len(),
            2,
            "the missing middle file is skipped"
        );
        assert_eq!(playlist.videos[0].volume, 55.0);
        assert_eq!(
            playlist.videos[1].volume, 90.0,
            "#V2's parameters belong to the third path, not the second",
        );
        assert_eq!(entries.skipped_missing_local.len(), 1);
        let missing = crate::playlist::uri::path_to_uri(&dir.path().join("missing.mp4"));
        assert_eq!(
            entries.skipped_missing_local_raw,
            vec![serde_json::json!({"uri": missing})],
            "the entry is kept as a video object, so a save does not lose it and \
             GridPlayer can read it back",
        );
    }

    #[test]
    fn only_the_first_params_line_counts() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.mp4");
        std::fs::write(&file, b"fixture").unwrap();

        let text = format!(
            "#GRIDPLAYER\n#P:{{\"save_position\": true}}\n#P:{{\"save_position\": false}}\n{}\n",
            file.display(),
        );

        let (playlist, _) =
            parse_legacy(&text, Some(dir.path()), Defaults::global()).expect("parses");

        assert_eq!(
            playlist.settings.save_position,
            Some(true),
            "upstream's `next(...)` takes the first #P line",
        );
    }

    #[test]
    fn a_broken_params_line_fails_the_file() {
        let text = "#GRIDPLAYER\n#P:{\"video_defaults\": {\"aspect\": \"16:9\"}}\n";
        assert!(matches!(
            parse_legacy(text, None, Defaults::global()),
            Err(PlaylistError::InvalidPlaylist { .. }),
        ));
        assert!(parse_legacy("#GRIDPLAYER\n#P:not json\n", None, Defaults::global()).is_err());
        assert!(
            parse_legacy(
                "#GRIDPLAYER\n#Vx:{}\n/tmp/a.mp4\n",
                None,
                Defaults::global()
            )
            .is_err(),
            "an index that is no integer is a broken file",
        );
    }

    #[test]
    fn the_header_may_follow_blank_lines() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.mp4");
        std::fs::write(&file, b"fixture").unwrap();

        let text = format!("\n\n  #GRIDPLAYER  \n\n   {}   \n\n", file.display());
        let (playlist, _) =
            parse_legacy(&text, Some(dir.path()), Defaults::global()).expect("parses");

        assert_eq!(playlist.videos.len(), 1);
        assert_eq!(
            playlist.videos[0].uri,
            crate::playlist::uri::path_to_uri(&file)
        );
    }
}
