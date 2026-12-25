//! Tracks: mpv's `track-list` parsed, labelled, and resolved from an
//! `AudioSelection` / `SubtitleSelection` exactly as upstream does.
//!
//! Citations:
//! - `wanted_audio_track_id` and `wanted_subtitle_track_id`
//!   (`vlc_player/static.py`): the defaults and the fallbacks between them.
//! - `_pick_tracks` and `_on_preloaded` (`mpv_player/player.py:1932-1950`,
//!   `:2058-2100`): tracks are chosen **on preloaded**, before anything is
//!   decoded, so mpv opens the right audio device and the first frame already
//!   has the right sound and subtitle.
//! - `track_number.track_in`: a saved track id is looked up by its position
//!   first, so a stream that renumbers its tracks still plays the same one.
//! - `active_block.py:1722-1812`: the label conventions ("language — title,
//!   codec") the menus use.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::playlist::{AudioSelection, SubtitleSelection};

use super::external::{language_name, normalize, parse_preferences, pick_index};

/// What kind of track an mpv `track-list` entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackType {
    /// A picture track.
    Video,
    /// A sound track.
    Audio,
    /// A subtitle track.
    Sub,
}

impl TrackType {
    /// Parse mpv's `type` string.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "video" => Some(Self::Video),
            "audio" => Some(Self::Audio),
            "sub" => Some(Self::Sub),
            _ => None,
        }
    }
}

/// One `track-list` entry, with the fields the parameters panel shows and
/// resolves. Everything but `id` may be absent, as mpv omits empty tags.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackInfo {
    /// mpv's track id (the number `aid`/`sid` take).
    pub id: i64,
    /// The kind of track.
    #[serde(rename = "type", default)]
    pub kind: Option<TrackType>,
    /// The container's language tag.
    #[serde(default)]
    pub lang: Option<String>,
    /// The container's title.
    #[serde(default)]
    pub title: Option<String>,
    /// The codec's short name.
    #[serde(default)]
    pub codec: Option<String>,
    /// A file attached beside the video (`audio-add`/`sub-add`).
    #[serde(default)]
    pub external: bool,
    /// The attached file's path, when mpv reports it.
    #[serde(rename = "external-filename", default)]
    pub external_filename: Option<String>,
    /// The container marks this track as the one to play.
    #[serde(default)]
    pub default: bool,
    /// The container marks this track as forced.
    #[serde(default)]
    pub forced: bool,
    /// The sound track's channel count.
    #[serde(default)]
    pub channels: Option<i64>,
    /// The sound track's sample rate.
    #[serde(default)]
    pub samplerate: Option<i64>,
    /// A still picture, not a video.
    #[serde(default)]
    pub image: bool,
    /// The selected track of its kind (mpv's `selected`).
    #[serde(default)]
    pub selected: bool,
}

impl TrackInfo {
    /// The track's language name for display, "English" for "eng".
    pub fn language_label(&self) -> Option<String> {
        self.lang
            .as_deref()
            .and_then(language_name)
            .or_else(|| self.lang.clone())
    }

    /// `codec_info` (`vlc_player/static.py:319-330`): the codec, the channels
    /// and the sample rate for a sound track.
    pub fn codec_info(&self) -> Option<String> {
        let mut parts = Vec::new();
        if let Some(codec) = self.codec.as_deref().filter(|codec| !codec.is_empty()) {
            parts.push(codec.to_owned());
        }
        if let Some(channels) = self.channels.filter(|channels| *channels > 0) {
            parts.push(format!("{channels} ch"));
        }
        if let Some(rate) = self.samplerate.filter(|rate| *rate > 0) {
            parts.push(format!("{} kHz", rate / 1000));
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(", "))
        }
    }

    /// `_track_description` (`active_block.py:1785-1812`): the container's
    /// title, unless it only repeats the language.
    fn description(&self) -> Option<String> {
        let description = self.title.as_deref().unwrap_or("").trim();
        if description.is_empty() {
            return None;
        }
        let language_label = self.language_label();
        let already_said = |value: &str| {
            Some(value.to_lowercase())
                == language_label.as_deref().map(str::to_lowercase)
                || Some(value.to_lowercase()) == self.lang.as_deref().map(str::to_lowercase)
        };
        (!already_said(description)).then(|| description.to_owned())
    }

    /// The label the Parameters list shows: `Track N — Language — Title
    /// (codec)` with any missing part left out, so an untagged track reads
    /// "Track 2 (ac3, 6 ch)" rather than showing empty separators.
    ///
    /// `number` is the track's 1-based place among tracks of its kind (the
    /// issue's "Track N" wording); the id is what is sent to mpv.
    pub fn label(&self, number: usize) -> String {
        let mut parts = vec![format!("Track {number}")];
        if let Some(language) = self.language_label() {
            parts.push(language);
        }
        if let Some(description) = self.description() {
            parts.push(description);
        }
        let mut label = parts.join(" \u{2014} ");
        if let Some(codec) = self.codec_info() {
            label.push_str(&format!(" ({codec})"));
        }
        label
    }
}

/// The tracks of one file, by kind, in mpv's order.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackList {
    /// Every track, in the order mpv lists them.
    pub tracks: Vec<TrackInfo>,
}

impl TrackList {
    /// Parse mpv's `track-list` property (a JSON array).
    pub fn parse(json: &str) -> Result<Self, String> {
        let value: Value = serde_json::from_str(json).map_err(|error| error.to_string())?;
        let array = value.as_array().ok_or_else(|| "track-list is not an array".to_owned())?;
        let mut tracks = Vec::with_capacity(array.len());
        for entry in array {
            let track: TrackInfo = serde_json::from_value(entry.clone())
                .map_err(|error| format!("a track-list entry is not a track: {error}"))?;
            tracks.push(track);
        }
        Ok(Self { tracks })
    }

    /// The tracks of one kind.
    pub fn of_kind(&self, kind: TrackType) -> Vec<&TrackInfo> {
        self.tracks
            .iter()
            .filter(|track| track.kind == Some(kind))
            .collect()
    }

    /// The audio tracks.
    pub fn audio(&self) -> Vec<&TrackInfo> {
        self.of_kind(TrackType::Audio)
    }

    /// The subtitle tracks.
    pub fn subtitles(&self) -> Vec<&TrackInfo> {
        self.of_kind(TrackType::Sub)
    }

    /// The video tracks.
    pub fn video(&self) -> Vec<&TrackInfo> {
        self.of_kind(TrackType::Video)
    }

    /// A track by id.
    pub fn by_id(&self, id: i64) -> Option<&TrackInfo> {
        self.tracks.iter().find(|track| track.id == id)
    }

    /// The labels for a Select: `(id as string, label)` for one kind.
    pub fn labels(&self, kind: TrackType) -> Vec<(String, String)> {
        self.of_kind(kind)
            .iter()
            .enumerate()
            .map(|(index, track)| (track.id.to_string(), track.label(index + 1)))
            .collect()
    }

    /// The ids of the tracks an attached file brought, in the order mpv lists
    /// them (`Media.external_audio_ids` upstream).
    pub fn external_ids(&self, kind: TrackType, file: &str) -> Vec<i64> {
        self.of_kind(kind)
            .iter()
            .filter(|track| {
                track.external
                    && track
                        .external_filename
                        .as_deref()
                        .is_some_and(|filename| same_file(filename, file))
            })
            .map(|track| track.id)
            .collect()
    }

    /// The id of the container's default track of a kind.
    pub fn default_id(&self, kind: TrackType) -> Option<i64> {
        self.of_kind(kind)
            .iter()
            .find(|track| track.default)
            .map(|track| track.id)
    }
}

/// Whether two paths name the same file: mpv reports the path it was handed,
/// which may be spelled with `.`/`..` components or a trailing slash. The
/// comparison is lexical on purpose — a pure resolver never stats the disk.
pub fn same_file(left: &str, right: &str) -> bool {
    left == right || normalized_path(left) == normalized_path(right)
}

/// A path with `.` components dropped and `..` applied to the previous
/// component, without touching the filesystem.
fn normalized_path(path: &str) -> String {
    use std::path::{Component, Path, PathBuf};
    let mut out = PathBuf::new();
    for component in Path::new(path).components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out.to_string_lossy().into_owned()
}

/// `track_of_file` (`models/audio_selection.py:87-100`): which of an attached
/// file's tracks the choice names — its index, or the first where the file
/// holds fewer tracks than it did.
pub fn track_of_file(track: i64, from_file: &[i64]) -> Option<i64> {
    if from_file.is_empty() {
        return None;
    }
    if track >= 0 && (track as usize) < from_file.len() {
        return Some(from_file[track as usize]);
    }
    from_file.first().copied()
}

/// What to do with one track kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TrackPick {
    /// Set nothing: mpv's own choice stands (`AudioDefault`,
    /// `SubtitleDefault`). `PlayerSession::select_track(kind, None)` would
    /// **disable** the track, so a default pick must send no command at all.
    Leave,
    /// Send `aid`/`sid` = `no`.
    Disable,
    /// Send `aid`/`sid` = the id.
    Select {
        /// The mpv track id.
        id: i64,
    },
    /// Attach the file first (`audio-add`/`sub-add`), then resolve again
    /// against the refreshed `track-list`; never attach twice.
    AttachExternal {
        /// The file to attach.
        file: String,
        /// Which of its tracks, 0 for the first.
        track: i64,
    },
}

/// The pre-playback track policy: what is set on `file-loaded`/`preloaded`,
/// per kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionPlan {
    /// The sound's pick.
    pub audio: TrackPick,
    /// The subtitles' pick.
    pub subtitle: TrackPick,
}

impl SelectionPlan {
    /// The commands the plan needs, in order, as `(track kind, id or None)`:
    /// `Leave` yields none. `Some(None)` is "no track", `Some(Some(id))` a
    /// pick. `AttachExternal` yields none here — the caller attaches the file
    /// and re-plans, which is what keeps an attachment from happening twice.
    pub fn commands(&self) -> Vec<(crate::engine::TrackKind, Option<i64>)> {
        use crate::engine::TrackKind;
        let mut commands = Vec::new();
        for (kind, pick) in [
            (TrackKind::Audio, &self.audio),
            (TrackKind::Subtitle, &self.subtitle),
        ] {
            match pick {
                TrackPick::Disable => commands.push((kind, None)),
                TrackPick::Select { id } => commands.push((kind, Some(*id))),
                TrackPick::Leave | TrackPick::AttachExternal { .. } => {}
            }
        }
        commands
    }
}

/// `wanted_audio_track_id` (`vlc_player/static.py`).
pub fn resolve_audio(
    selection: &AudioSelection,
    tracks: &TrackList,
    audio_languages: &str,
) -> TrackPick {
    let audio = tracks.audio();

    if let AudioSelection::External { file, track } = selection {
        return match track_of_file(*track, &tracks.external_ids(TrackType::Audio, file)) {
            Some(id) => TrackPick::Select { id },
            // The file the choice names is not in this list yet: a first add
            // (`audio-add` is still in flight), or a saved file a reload has
            // not re-attached. Attach it, and plan again against the list mpv
            // reports afterwards — mpv's own `select` flag picks it meanwhile.
            // Falling through here would end on the container default and
            // silently undo the add.
            None => TrackPick::AttachExternal {
                file: file.clone(),
                track: *track,
            },
        };
    }
    if matches!(selection, AudioSelection::Disabled) {
        // With no picture at all, mpv would have nothing to play and end the
        // file; upstream leaves the sound alone there (`player.py:2064-2072`).
        if tracks.video().is_empty() {
            return TrackPick::Leave;
        }
        return TrackPick::Disable;
    }
    if matches!(selection, AudioSelection::Default) {
        // Nothing is asked of mpv, so it opens on the track the file marks.
        return TrackPick::Leave;
    }
    if let AudioSelection::Language { tag } = selection {
        if let Some(index) = pick_index(&parse_preferences(tag), &candidates(&audio)) {
            return TrackPick::Select {
                id: audio[index].id,
            };
        }
    }
    if let AudioSelection::Track { id } = selection {
        if let Some(track) = audio.iter().find(|track| track.id == *id) {
            return TrackPick::Select { id: track.id };
        }
        // A pick these tracks cannot honour falls back to the preference.
    }

    // The preference, then the file's own choice: sound has to come from
    // somewhere, so silence is worse than a language nobody asked for.
    if let Some(index) = pick_index(&parse_preferences(audio_languages), &candidates(&audio)) {
        return TrackPick::Select {
            id: audio[index].id,
        };
    }
    if let Some(id) = tracks.default_id(TrackType::Audio) {
        return TrackPick::Select { id };
    }
    TrackPick::Leave
}

/// `wanted_subtitle_track_id` (`vlc_player/static.py`).
pub fn resolve_subtitle(
    selection: &SubtitleSelection,
    tracks: &TrackList,
    subtitle_languages: &str,
) -> TrackPick {
    if let SubtitleSelection::External { file, track } = selection {
        return match track_of_file(*track, &tracks.external_ids(TrackType::Sub, file)) {
            Some(id) => TrackPick::Select { id },
            // Not attached here yet: attach and re-plan (see `resolve_audio`).
            // The final `Disable` below must never answer this choice: it
            // would turn the subtitle mpv just selected straight back off.
            None => TrackPick::AttachExternal {
                file: file.clone(),
                track: *track,
            },
        };
    }
    if matches!(
        selection,
        SubtitleSelection::Disabled | SubtitleSelection::Site { .. }
    ) {
        return TrackPick::Disable;
    }
    if matches!(selection, SubtitleSelection::Default) {
        // What the container marks default or forced, as mpv opens on it.
        return TrackPick::Leave;
    }
    if let SubtitleSelection::Track { id } = selection
        && let Some(track) = tracks.subtitles().iter().find(|track| track.id == *id)
    {
        return TrackPick::Select { id: track.id };
    }

    // Tracks a file of its own brought are kept out of the language matching:
    // their "language" is the file's own name.
    let own: Vec<&TrackInfo> = tracks
        .subtitles()
        .into_iter()
        .filter(|track| !track.external)
        .collect();

    if let SubtitleSelection::Language { tag } = selection {
        if let Some(index) = pick_index(&parse_preferences(tag), &candidates(&own)) {
            return TrackPick::Select { id: own[index].id };
        }
    }

    match pick_index(&parse_preferences(subtitle_languages), &candidates(&own)) {
        Some(index) => TrackPick::Select { id: own[index].id },
        // Nothing in a language that was asked for is worse than nothing.
        None => TrackPick::Disable,
    }
}

/// The `(key, language tag)` pairs `pick_index` walks. The key is the id's
/// digits; only the tag is ever compared, and the index is what the caller
/// uses, so nothing has to outlive the list.
fn candidates<'a>(tracks: &'a [&'a TrackInfo]) -> Vec<(String, Option<&'a str>)> {
    tracks
        .iter()
        .map(|track| (track.id.to_string(), track.lang.as_deref()))
        .collect()
}

/// The plan applied on `preloaded`, before playback resumes: one pick per
/// kind (`_pick_tracks`, `mpv_player/player.py:2058-2100`).
pub fn initial_selection_plan(
    audio: &AudioSelection,
    subtitle: &SubtitleSelection,
    tracks: &TrackList,
    audio_languages: &str,
    subtitle_languages: &str,
) -> SelectionPlan {
    SelectionPlan {
        audio: resolve_audio(audio, tracks, audio_languages),
        subtitle: resolve_subtitle(subtitle, tracks, subtitle_languages),
    }
}

/// The `AudioSelection` a picked track id stands for: the exact id, so a
/// reload plays the same track (`AudioTrackId` upstream).
pub fn audio_selection_for_track(id: i64) -> AudioSelection {
    AudioSelection::Track { id }
}

/// The `SubtitleSelection` a picked track id stands for.
pub fn subtitle_selection_for_track(id: i64) -> SubtitleSelection {
    SubtitleSelection::Track { id }
}

/// The language a selection names, for the UI's "Preferred (English)" text.
pub fn language_label(tag: &str) -> Option<String> {
    language_name(tag).or_else(|| normalize(tag))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_label_drops_missing_parts_instead_of_leaving_gaps() {
        let track = TrackInfo {
            id: 2,
            kind: Some(TrackType::Audio),
            lang: Some("jpn".to_owned()),
            title: Some("Commentary".to_owned()),
            codec: Some("ac3".to_owned()),
            channels: Some(6),
            samplerate: Some(48_000),
            ..TrackInfo::default()
        };
        assert_eq!(
            track.label(1),
            "Track 1 \u{2014} Japanese \u{2014} Commentary (ac3, 6 ch, 48 kHz)"
        );

        let bare = TrackInfo {
            id: 5,
            kind: Some(TrackType::Sub),
            ..TrackInfo::default()
        };
        assert_eq!(bare.label(2), "Track 2");
    }

    #[test]
    fn a_title_that_only_repeats_the_language_is_not_shown_twice() {
        let track = TrackInfo {
            id: 1,
            lang: Some("eng".to_owned()),
            title: Some("English".to_owned()),
            codec: Some("aac".to_owned()),
            ..TrackInfo::default()
        };
        assert_eq!(track.label(1), "Track 1 \u{2014} English (aac)");
    }
}
