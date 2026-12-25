//! The `.gpls` file model: exactly upstream GridPlayer's Pydantic models.
//!
//! These structs are the **file** shapes, not the player's runtime state. They
//! mirror `gridplayer/models/{video,playlist,grid_state,video_picture,bookmark,
//! file_bookmarks,media_list,audio_effects,audio_selection,subtitle_selection}.py`
//! field for field, including which fields a file leaves out:
//!
//! - `Option<T>` fields are written only when `Some` — Pydantic's
//!   `exclude_none=True`, which is how `Playlist`'s scalar settings and
//!   `Video`'s nullable fields behave.
//! - Empty collections that upstream drops are dropped here too
//!   (`skip_serializing_if`), e.g. `MediaList.removed` and a list item's
//!   `is_added: false`.
//! - `#[serde(flatten)] extra` keeps keys this build does not know, so a file
//!   written by a newer GridPlayer survives an open → save cycle. Upstream
//!   silently drops them (Pydantic `extra="ignore"`); keeping them is the
//!   deliberate, documented superset of `docs/SPEC.md` §6.7.
//!
//! Defaults are **not** baked into these structs with `#[serde(default)]`
//! tables of their own: `json.rs` fills the missing values from
//! `defaults::DEFAULTS` before deserializing, which is what upstream's
//! `session_field` does (see `defaults` and SPEC §6.4).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::color::Color;
use super::defaults::Defaults;
use super::enums::{
    AddMode, AudioChannelMode, AudioTrackMode, Background, DropAction, FolderKinds, GridMode,
    Levelling, ListEndAction, ListFailAction, ListSort, ListSourceKind, ListUpdate, ListView,
    NetworkRetryMode, OverlayMark, OverlayPart, OverlayShow, PictureScaling, SeekSyncMode,
    StripMode, StripSide, SubtitleOutline, SubtitleTrackMode, TileOverlap, TilePull, TileResize,
    TileSnap, UnsavedChangesMode, VideoAnchor, VideoCellViewMode, VideoDeinterlace,
    VideoDeinterlaceMode, VideoEndAction, VideoInitialState, VideoTransform,
};

/// Keys this build does not know, kept so a save does not drop them.
pub type Extra = BTreeMap<String, Value>;

/// `skip_serializing_if` for flags whose `false` is the default.
fn is_false(value: &bool) -> bool {
    !*value
}

/// `skip_serializing_if` for collection fields upstream drops when empty.
fn is_empty<T>(value: &[T]) -> bool {
    value.is_empty()
}

// ---------------------------------------------------------------------------
// Small value types
// ---------------------------------------------------------------------------

/// `VideoCrop`: upstream's `NamedTuple(Left, Top, Right, Bottom)`, which
/// Pydantic writes as a **4-element JSON array**, never an object
/// (oracle-verified; SPEC §6.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoCrop(pub [i64; 4]);

impl Default for VideoCrop {
    fn default() -> Self {
        Self([0, 0, 0, 0])
    }
}

impl From<[i64; 4]> for VideoCrop {
    fn from(value: [i64; 4]) -> Self {
        Self(value)
    }
}

/// `VideoShift`: upstream `NamedTuple(x, y)`, a **2-element JSON array** of
/// video pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoShift(pub [i64; 2]);

impl Default for VideoShift {
    fn default() -> Self {
        Self([0, 0])
    }
}

/// `WindowState`: upstream `NamedTuple(is_maximized, is_fullscreen, geometry)`,
/// a **3-element JSON array**. `geometry` is Qt's opaque encoded window
/// geometry byte string: it is never decoded, only round-tripped (SPEC §6.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowState(pub bool, pub bool, pub String);

impl WindowState {
    /// Whether the window was maximized.
    pub fn is_maximized(&self) -> bool {
        self.0
    }

    /// Whether the window was fullscreen.
    pub fn is_fullscreen(&self) -> bool {
        self.1
    }

    /// Qt's encoded geometry, round-tripped verbatim.
    pub fn geometry(&self) -> &str {
        &self.2
    }
}

/// `VideoPicture`: how a video's picture is changed (15 fields, exact names).
///
/// A video's own, never a default for new videos: a picture is changed to make
/// up for a source. Ranges are checked by [`Video::validate`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoPicture {
    /// Brightness adjust, -100 to 100, 0 for as it is.
    pub brightness: i64,
    /// Contrast adjust.
    pub contrast: i64,
    /// Saturation adjust.
    pub saturation: i64,
    /// Hue turn.
    pub hue: i64,
    /// Gamma adjust.
    pub gamma: i64,
    /// Inverted colours.
    pub invert: bool,
    /// No colour.
    pub grayscale: bool,
    /// Sepia tint.
    pub sepia: bool,
    /// Fewer colours.
    pub posterize: bool,
    /// Sharper.
    pub sharpen: bool,
    /// Film grain.
    pub grain: bool,
    /// How strong the sepia tint is, 1 to 100.
    pub sepia_amount: i64,
    /// How many each colour is brought down to, 2 to 16.
    pub posterize_levels: i64,
    /// How much sharpening is added, 1 to 100.
    pub sharpen_amount: i64,
    /// How much grain is added, 1 to 100.
    pub grain_amount: i64,
    /// Keys this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for VideoPicture {
    fn default() -> Self {
        Self {
            brightness: 0,
            contrast: 0,
            saturation: 0,
            hue: 0,
            gamma: 0,
            invert: false,
            grayscale: false,
            sepia: false,
            posterize: false,
            sharpen: false,
            grain: false,
            sepia_amount: 50,
            posterize_levels: 6,
            sharpen_amount: 50,
            grain_amount: 50,
            extra: Extra::new(),
        }
    }
}

/// `AudioEffects`: levelling, night mode and the equalizer (SPEC §6.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioEffects {
    /// How much the volume is evened out.
    pub levelling: Levelling,
    /// Loud parts quieter, quiet parts louder.
    pub is_night_mode: bool,
    /// `off`, `custom`, or one of VLC's preset keys.
    pub eq_preset: String,
    /// The preamp in plain dB, 0 for none.
    pub eq_preamp: f64,
    /// The ten bands in dB.
    pub eq_bands: Vec<f64>,
    /// Keys this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// How many bands the equalizer has (`EQ_BANDS_HZ` upstream).
pub const EQ_BAND_COUNT: usize = 10;

impl Default for AudioEffects {
    fn default() -> Self {
        Self {
            levelling: Levelling::Off,
            is_night_mode: false,
            eq_preset: "off".to_owned(),
            eq_preamp: 0.0,
            eq_bands: vec![0.0; EQ_BAND_COUNT],
            extra: Extra::new(),
        }
    }
}

/// `AudioDevice`: which way out of the machine a video's sound goes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioDevice {
    /// The id the output module in force calls the device.
    pub id: String,
    /// What both output modules call it, word for word.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Keys this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// `HttpHeaders`: what a channel list says to fetch a channel with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HttpHeaders {
    /// The `User-Agent` to fetch with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    /// The `Referer` to fetch with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub referrer: Option<String>,
    /// Keys this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

// ---------------------------------------------------------------------------
// Audio and subtitle selections (tagged by `kind`)
// ---------------------------------------------------------------------------

/// `AudioSelection`: what a video's sound was chosen to be.
///
/// Tagged objects, `{"kind": ...}`, exactly as the oracle writes them: a pick
/// is remembered by the one key that outlives a reload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AudioSelection {
    /// Whichever track the file puts forward.
    Default,
    /// Whichever track answers the languages asked for.
    Preferred,
    /// No sound at all (not the same as muted).
    Disabled,
    /// One of the video's own tracks, by id.
    Track {
        /// The track id.
        id: i64,
    },
    /// The track in a language.
    Language {
        /// The language tag.
        tag: String,
    },
    /// The sound in a file of its own.
    External {
        /// That file's path, resolved against the playlist.
        file: String,
        /// Which of the file's tracks, 0 for the first.
        #[serde(default)]
        track: i64,
    },
}

impl Default for AudioSelection {
    fn default() -> Self {
        Self::Default
    }
}

impl AudioSelection {
    /// The tag string the file writes.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Preferred => "preferred",
            Self::Disabled => "disabled",
            Self::Track { .. } => "track",
            Self::Language { .. } => "language",
            Self::External { .. } => "external",
        }
    }

    /// The external file this pick names, if it names one.
    pub fn external_file(&self) -> Option<&str> {
        match self {
            Self::External { file, .. } => Some(file),
            _ => None,
        }
    }

    /// The default pick for a `video_defaults/audio_track_mode` value.
    ///
    /// Upstream `default_audio_selection` maps `default`/`preferred`/`disabled`
    /// and falls back to `default` for anything else (a playlist can name a
    /// mode that was never one — `explicit` is per-video only).
    pub fn from_track_mode(mode: &str) -> Self {
        match AudioTrackMode::parse(mode) {
            Some(AudioTrackMode::Preferred) => Self::Preferred,
            Some(AudioTrackMode::Disabled) => Self::Disabled,
            _ => Self::Default,
        }
    }
}

/// `SubtitleSelection`: what a video's subtitles were chosen to be.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SubtitleSelection {
    /// Nothing shown, which is where every video starts.
    Disabled,
    /// Whichever track answers the languages asked for.
    Preferred,
    /// Whichever track the container marks default or forced.
    Default,
    /// One of the video's own tracks, by id.
    Track {
        /// The track id.
        id: i64,
    },
    /// The track in a language.
    Language {
        /// The language tag.
        tag: String,
    },
    /// The subtitles in a file of its own.
    External {
        /// That file's path, resolved against the playlist.
        file: String,
        /// Which of the file's tracks, 0 for the first.
        #[serde(default)]
        track: i64,
    },
    /// One of the subtitles the site has for the video (streaming only).
    Site {
        /// The language asked for.
        language: String,
        /// Which subtitles: the site's own, or the speech it wrote out.
        #[serde(default = "default_site_source")]
        source: String,
    },
}

/// `SiteSubtitleKind.OWN`'s value: the site's own subtitles.
fn default_site_source() -> String {
    "own".to_owned()
}

impl Default for SubtitleSelection {
    fn default() -> Self {
        Self::Disabled
    }
}

impl SubtitleSelection {
    /// The tag string the file writes.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::Preferred => "preferred",
            Self::Default => "default",
            Self::Track { .. } => "track",
            Self::Language { .. } => "language",
            Self::External { .. } => "external",
            Self::Site { .. } => "site",
        }
    }

    /// The external file this pick names, if it names one.
    pub fn external_file(&self) -> Option<&str> {
        match self {
            Self::External { file, .. } => Some(file),
            _ => None,
        }
    }

    /// The default pick for a `video_defaults/subtitle_track_mode` value.
    ///
    /// Upstream `default_subtitle_selection`: subtitles are off until asked
    /// for, so anything unknown falls back to `disabled`.
    pub fn from_track_mode(mode: &str) -> Self {
        match SubtitleTrackMode::parse(mode) {
            Some(SubtitleTrackMode::Preferred) => Self::Preferred,
            Some(SubtitleTrackMode::Default) => Self::Default,
            _ => Self::Disabled,
        }
    }
}

// ---------------------------------------------------------------------------
// Bookmarks
// ---------------------------------------------------------------------------

/// `Bookmark`: a place in a video the viewer marked.
///
/// Three things upstream does per bookmark, all verified by running it:
///
/// - `time_ms` is a required, non-negative integer (a numeric string is
///   accepted, `1000.5` is not);
/// - a `color` that is not exactly `#rrggbb` becomes `None` — it costs the
///   bookmark its colour, never the bookmark;
/// - a bookmark that fails any other rule is **dropped on its own**, and its
///   file's other bookmarks stay (`FileBookmarks._drop_broken_bookmarks`).
///
/// The first two are enforced by the field deserializers below, so no caller can
/// skip them; [`Bookmark::from_value`] is the "read it or drop it" wrapper.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    /// Where it is, in milliseconds.
    #[serde(deserialize_with = "deserialize_time_ms")]
    pub time_ms: i64,
    /// What the viewer called it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `#rrggbb`, or `None` for the bookmarks' own colour.
    #[serde(
        default,
        deserialize_with = "deserialize_bookmark_color",
        skip_serializing_if = "Option::is_none"
    )]
    pub color: Option<String>,
    /// Keys this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

impl Bookmark {
    /// One file bookmark as upstream reads it: `None` when the entry is not a
    /// bookmark at all (no usable `time_ms`, a `name` that is no string), with
    /// `color` normalized.
    pub fn from_value(value: &Value) -> Option<Self> {
        serde_json::from_value(value.clone()).ok()
    }
}

/// The largest `time_ms` an f64 holds exactly (`2^53`); a float beyond it is no
/// integer any more.
const MAX_TIME_MS: f64 = 9_007_199_254_740_992.0;

/// Read `Bookmark.time_ms` as upstream's `int` field with `ge=0` does: an
/// integer, an integral float, or a numeric string, and never negative.
fn deserialize_time_ms<'de, D>(deserializer: D) -> Result<i64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;

    let time_ms = match &value {
        Value::Number(number) => {
            let number = number
                .as_f64()
                .ok_or_else(|| serde::de::Error::custom("time_ms is no number"))?;

            if number.fract() != 0.0 || number.abs() > MAX_TIME_MS {
                return Err(serde::de::Error::custom(
                    "time_ms is no whole number of milliseconds",
                ));
            }

            number as i64
        }
        // Pydantic's lax mode reads a numeric string as an int.
        Value::String(text) => text
            .trim()
            .parse::<i64>()
            .map_err(|_| serde::de::Error::custom("time_ms is no number"))?,
        _ => return Err(serde::de::Error::custom("time_ms must be a number")),
    };

    if time_ms < 0 {
        return Err(serde::de::Error::custom("time_ms must not be negative"));
    }

    Ok(time_ms)
}

/// Deserialize `Bookmark.color` the way upstream's before-validator does: any
/// value at all, kept only as a lowercase `#rrggbb`.
fn deserialize_bookmark_color<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;

    Ok(bookmark_color(Some(&value)))
}

/// A colour as a bookmark keeps it: lowercase `#rrggbb`, else `None`
/// (upstream `models/bookmark.py` `bookmark_color`).
///
/// Only exactly six hex digits after a `#` count: a named colour, `#abc`,
/// `#rrggbbaa`, `hsl(...)` and anything that is not a string all become `None`.
/// A playlist is a text file anybody can edit, so a colour gone wrong costs the
/// bookmark its colour, not the bookmark. (A video's own colour is a different
/// thing entirely — it takes named, hex, `rgb()` and `hsl()` forms; see
/// `color::Color`.)
pub fn bookmark_color(color: Option<&Value>) -> Option<String> {
    let text = color?.as_str()?.trim().to_lowercase();

    let is_hex = text.len() == 7
        && text.starts_with('#')
        && text[1..].chars().all(|c| c.is_ascii_hexdigit());

    if is_hex { Some(text) } else { None }
}

/// `FileBookmarks`: the bookmarks the playlist keeps for one file.
///
/// `uri` is a plain `Path | str`, not a `FilePath`: a file that is gone stays a
/// path so its bookmarks can be seen and cleared away. `cell` is a UUID or
/// nothing, so a malformed one costs the whole entry (upstream validates the
/// field, and `_parse_json_bookmarks` skips the entry).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileBookmarks {
    /// The file or link, resolved against the playlist.
    pub uri: String,
    /// The cell whose own bookmarks these are, where the playlist keeps them
    /// that way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell: Option<Uuid>,
    /// The marks, first to last, one to a place.
    pub bookmarks: Vec<Bookmark>,
    /// Keys this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

impl FileBookmarks {
    /// First to last, and only one to a place: the first of those at one
    /// (upstream `utils/bookmarks.py` `in_order`).
    ///
    /// Upstream builds `{time_ms: bookmark for bookmark in reversed(bookmarks)}`,
    /// so a later assignment wins and the dict ends up holding the **first**
    /// bookmark of the file at each time; then it sorts by `time_ms`.
    pub fn sort_bookmarks(bookmarks: Vec<Bookmark>) -> Vec<Bookmark> {
        let mut first_at_time: BTreeMap<i64, Bookmark> = BTreeMap::new();

        for bookmark in bookmarks {
            first_at_time.entry(bookmark.time_ms).or_insert(bookmark);
        }

        first_at_time.into_values().collect()
    }

    /// Keep only the bookmarks upstream would keep, in upstream's order.
    ///
    /// This is `_drop_broken_bookmarks` (per-bookmark) followed by
    /// `_sort_bookmarks` (`in_order`).
    pub fn normalize_bookmarks(bookmarks: Vec<Bookmark>) -> Vec<Bookmark> {
        Self::sort_bookmarks(bookmarks)
    }
}

// ---------------------------------------------------------------------------
// Grid state
// ---------------------------------------------------------------------------

/// `GridCell`: one video's place in the grid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GridCell {
    /// The video's id, as text.
    pub video_id: String,
    /// The row it starts in.
    pub row: i64,
    /// The column it starts in.
    pub col: i64,
    /// How many rows it takes.
    #[serde(default = "one")]
    pub rowspan: i64,
    /// How many columns it takes.
    #[serde(default = "one")]
    pub colspan: i64,
    /// Keys this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// The default of a cell's `rowspan`/`colspan`.
fn one() -> i64 {
    1
}

/// `GridTile`: a video's tile in Free Tiles.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GridTile {
    /// The video's id, as text.
    pub video_id: String,
    /// Its edges as shares of the page: left, top, right, bottom.
    #[serde(rename = "box")]
    pub box_shape: TileBox,
    /// Keys this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// A tile's edges as shares of the page: `[left, top, right, bottom]`.
pub type TileBox = Vec<f64>;

/// `LockedHome`: where a locked tile was put.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LockedHome {
    /// The video's id, as text.
    pub video_id: String,
    /// Its edges on the page.
    #[serde(rename = "box")]
    pub box_shape: TileBox,
    /// The page it was put on: width over height, and height in pixels.
    pub page: Vec<f64>,
    /// Keys this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// `GridState`: the grid, as the playlist file keeps it.
///
/// The twelve setting attributes (`mode`, `is_fit`, … `tile_crop`) are
/// `Option<T>` on purpose: upstream writes **only the attributes the file
/// actually stored** (`_grid_state_data` drops everything not in
/// `model_fields_set`, so the next load takes inherited ones from global
/// settings — SPEC §6.3). `None` here *is* "not stored".
///
/// Collections are written only when non-empty, exactly like upstream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GridState {
    /// How the cells are laid out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<GridMode>,
    /// Whether cells are fitted to the window.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_fit: Option<bool>,
    /// Whether cells take their videos' shapes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_match_shapes: Option<bool>,
    /// How much of each cell is cropped, in pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crop: Option<i64>,
    /// Whether the cells were reordered by hand.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_reordered: Option<bool>,
    /// Whether scrolling one cell scrolls the others.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_linked: Option<bool>,
    /// The cell size step.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<i64>,
    /// Fixed rows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rows: Option<i64>,
    /// Fixed columns.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cols: Option<i64>,
    /// Whether cells for files not added yet are made room for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preallocate: Option<bool>,
    /// Whether a resized tile keeps its picture's shape.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tile_resize: Option<TileResize>,
    /// How much of a tile is cropped, in pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tile_crop: Option<i64>,
    /// The cells, in the order the grid placed them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cells: Vec<GridCell>,
    /// The videos' order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub video_order: Vec<String>,
    /// In Fit Shapes, how many steps bigger videos are made, by id.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub sizes: BTreeMap<String, i64>,
    /// Each column's share of the width, moved by hand.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub col_weights: Vec<f64>,
    /// Each row's share of the height, moved by hand.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub row_weights: Vec<f64>,
    /// Each video's share of a row with lines of its own, by row.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub line_weights: Vec<Vec<f64>>,
    /// In Single Mode, the strip's share of the window.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strip_share: Option<f64>,
    /// In Free Tiles, the videos' tiles, the one in front last.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tiles: Vec<GridTile>,
    /// The Free Tiles page's width over its height.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_shape: Option<f64>,
    /// The Free Tiles page's height in pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_height: Option<f64>,
    /// Whether the tiles are shown as they were placed. Upstream excludes it
    /// from the file (`exclude=True`): never written, `true` on load.
    #[serde(skip)]
    pub is_tiles_as_placed: bool,
    /// The videos whose tiles are locked.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub locked_tiles: Vec<String>,
    /// Where each locked tile was put.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub locked_homes: Vec<LockedHome>,
    /// Keys this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for GridState {
    fn default() -> Self {
        Self {
            mode: None,
            is_fit: None,
            is_match_shapes: None,
            crop: None,
            is_reordered: None,
            is_linked: None,
            size: None,
            rows: None,
            cols: None,
            preallocate: None,
            tile_resize: None,
            tile_crop: None,
            cells: Vec::new(),
            video_order: Vec::new(),
            sizes: BTreeMap::new(),
            col_weights: Vec::new(),
            row_weights: Vec::new(),
            line_weights: Vec::new(),
            strip_share: None,
            tiles: Vec::new(),
            page_shape: None,
            page_height: None,
            is_tiles_as_placed: true,
            locked_tiles: Vec::new(),
            locked_homes: Vec::new(),
            extra: Extra::new(),
        }
    }
}

impl GridState {
    /// Parse a `grid_state` object, leaving `is_tiles_as_placed` at its
    /// never-written default of `true`.
    pub fn from_value(value: &Value) -> Result<Self, String> {
        let mut state: Self = serde_json::from_value(value.clone())
            .map_err(|error| format!("grid_state: {error}"))?;
        state.is_tiles_as_placed = true;

        Ok(state)
    }

    /// The twelve setting attributes, as the file stored them:
    /// `(playlist/grid_* setting key, JSON value)`.
    ///
    /// This is upstream `grid_overrides_from_state`: only attributes the file
    /// actually holds become playlist overrides, so a playlist written before a
    /// setting existed does not pin it to that era's default.
    pub fn overrides(&self) -> Vec<(String, Value)> {
        use super::defaults::GRID_SETTING_KEYS;

        let mut out = Vec::new();

        let attrs: [(&str, Option<Value>); 12] = [
            (
                GRID_SETTING_KEYS[0],
                self.mode.map(|mode| Value::from(mode.as_str())),
            ),
            (GRID_SETTING_KEYS[1], self.size.map(Value::from)),
            (GRID_SETTING_KEYS[2], self.is_fit.map(Value::from)),
            (GRID_SETTING_KEYS[3], self.is_match_shapes.map(Value::from)),
            (GRID_SETTING_KEYS[4], self.crop.map(Value::from)),
            (GRID_SETTING_KEYS[5], self.is_reordered.map(Value::from)),
            (GRID_SETTING_KEYS[6], self.is_linked.map(Value::from)),
            (GRID_SETTING_KEYS[7], self.rows.map(Value::from)),
            (GRID_SETTING_KEYS[8], self.cols.map(Value::from)),
            (GRID_SETTING_KEYS[9], self.preallocate.map(Value::from)),
            (
                GRID_SETTING_KEYS[10],
                self.tile_resize.map(|resize| Value::from(resize.as_str())),
            ),
            (GRID_SETTING_KEYS[11], self.tile_crop.map(Value::from)),
        ];

        for (key, value) in attrs {
            if let Some(value) = value {
                out.push((key.to_owned(), value));
            }
        }

        out
    }

    /// The `grid_state` object a file gets: `None` when nothing was stored
    /// (upstream `_grid_state_data` returning `None`, so `settings` has no
    /// `grid_state` key at all).
    pub fn to_file_value(&self) -> Option<Value> {
        let value = serde_json::to_value(self).ok()?;

        match value {
            Value::Object(map) if map.is_empty() => None,
            other => Some(other),
        }
    }

    /// The grid with inherited attributes filled from the global defaults —
    /// the values the app runs with for a playlist that stored only some of
    /// them (upstream `PlaylistSettings.applied_grid_state`).
    pub fn resolved(&self, defaults: &Defaults) -> ResolvedGridState {
        let default_of = |key: &str| defaults.get(key).cloned().unwrap_or(Value::Null);

        let mode = self
            .mode
            .or_else(|| default_of(GRID_KEY_MODE).as_str().and_then(GridMode::parse));

        ResolvedGridState {
            mode: mode.unwrap_or(GridMode::AutoRows),
            size: self
                .size
                .or_else(|| default_of(GRID_KEY_SIZE).as_i64())
                .unwrap_or(0),
            is_fit: self
                .is_fit
                .or_else(|| default_of(GRID_KEY_FIT).as_bool())
                .unwrap_or(true),
            is_match_shapes: self
                .is_match_shapes
                .or_else(|| default_of(GRID_KEY_MATCH_SHAPES).as_bool())
                .unwrap_or(true),
            crop: self
                .crop
                .or_else(|| default_of(GRID_KEY_CROP).as_i64())
                .unwrap_or(0),
            is_reordered: self
                .is_reordered
                .or_else(|| default_of(GRID_KEY_REORDER).as_bool())
                .unwrap_or(false),
            is_linked: self
                .is_linked
                .or_else(|| default_of(GRID_KEY_LINK).as_bool())
                .unwrap_or(true),
            rows: self
                .rows
                .or_else(|| default_of(GRID_KEY_ROWS).as_i64())
                .unwrap_or(3),
            cols: self
                .cols
                .or_else(|| default_of(GRID_KEY_COLS).as_i64())
                .unwrap_or(3),
            preallocate: self
                .preallocate
                .or_else(|| default_of(GRID_KEY_PREALLOCATE).as_bool())
                .unwrap_or(false),
            tile_resize: self
                .tile_resize
                .or_else(|| {
                    default_of(GRID_KEY_TILE_RESIZE)
                        .as_str()
                        .and_then(TileResize::parse)
                })
                .unwrap_or(TileResize::Fit),
            tile_crop: self
                .tile_crop
                .or_else(|| default_of(GRID_KEY_TILE_CROP).as_i64())
                .unwrap_or(20),
        }
    }
}

// The grid setting keys the codec reads by name (same strings as
// `defaults::GRID_SETTING_KEYS`, spelled out where the resolver uses them).
const GRID_KEY_MODE: &str = "playlist/grid_mode";
const GRID_KEY_SIZE: &str = "playlist/grid_size";
const GRID_KEY_FIT: &str = "playlist/grid_fit";
const GRID_KEY_MATCH_SHAPES: &str = "playlist/grid_match_shapes";
const GRID_KEY_CROP: &str = "playlist/grid_crop";
const GRID_KEY_REORDER: &str = "playlist/grid_reorder";
const GRID_KEY_LINK: &str = "playlist/grid_link";
const GRID_KEY_ROWS: &str = "playlist/grid_rows";
const GRID_KEY_COLS: &str = "playlist/grid_cols";
const GRID_KEY_PREALLOCATE: &str = "playlist/grid_preallocate";
const GRID_KEY_TILE_RESIZE: &str = "playlist/tile_resize";
const GRID_KEY_TILE_CROP: &str = "playlist/tile_crop";

/// A grid state with every attribute filled in, ready for the layout engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedGridState {
    /// How the cells are laid out.
    pub mode: GridMode,
    /// The cell size step.
    pub size: i64,
    /// Whether cells are fitted to the window.
    pub is_fit: bool,
    /// Whether cells take their videos' shapes.
    pub is_match_shapes: bool,
    /// Cell crop in pixels.
    pub crop: i64,
    /// Whether the cells were reordered by hand.
    pub is_reordered: bool,
    /// Whether scrolling one cell scrolls the others.
    pub is_linked: bool,
    /// Fixed rows.
    pub rows: i64,
    /// Fixed columns.
    pub cols: i64,
    /// Whether cells are preallocated.
    pub preallocate: bool,
    /// Whether a resized tile keeps its picture's shape.
    pub tile_resize: TileResize,
    /// Tile crop in pixels.
    pub tile_crop: i64,
}

// ---------------------------------------------------------------------------
// Playlist video defaults (`settings.video_defaults`)
// ---------------------------------------------------------------------------

/// `PlaylistVideoDefaults`: the playlist's own values for new videos.
///
/// Every field is `Option<T>`: a file stores only what the playlist overrides,
/// so `None` means "not overridden" (and the global default applies). Field
/// names are upstream's, which differ from `Video`'s in eleven places — see
/// the `video_defaults.rs` bridge table in `defaults`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaylistVideoDefaults {
    /// How a video is fitted into its cell.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cell_view_mode: Option<VideoCellViewMode>,
    /// The shape the picture is shown in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aspect_ratio: Option<String>,
    /// A turn or mirror of the picture.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transform: Option<VideoTransform>,
    /// Whether deinterlacing is used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deinterlace: Option<VideoDeinterlace>,
    /// Which deinterlacing filter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deinterlace_mode: Option<VideoDeinterlaceMode>,
    /// What a video does when it ends.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_action: Option<VideoEndAction>,
    /// How long a still picture is shown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture_time: Option<i64>,
    /// Whether folders under the video's own are stepped through.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dir_recursive: Option<bool>,
    /// Which files a folder action steps through.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder_kinds: Option<FolderKinds>,
    /// What a cell does at the end of its list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list_end_action: Option<ListEndAction>,
    /// What a cell does when a list item will not play.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list_fail_action: Option<ListFailAction>,
    /// How many seconds a list item's error shows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list_fail_wait: Option<i64>,
    /// Which speakers the sound goes to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_mode: Option<AudioChannelMode>,
    /// Which sound track a video plays.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_track_mode: Option<AudioTrackMode>,
    /// The languages to go by where nothing was picked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_languages: Option<String>,
    /// Whether external audio beside the video is found automatically.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_audio_autodiscover: Option<bool>,
    /// Which subtitle track a video shows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle_track_mode: Option<SubtitleTrackMode>,
    /// The subtitle languages to go by.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle_languages: Option<String>,
    /// What a text subtitle file is read as.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle_encoding: Option<String>,
    /// Whether external subtitles beside the video are found automatically.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_subtitle_autodiscover: Option<bool>,
    /// Subtitle text size.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle_size: Option<i64>,
    /// Subtitle margin.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle_margin: Option<i64>,
    /// Subtitle text colour.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle_color: Option<String>,
    /// Subtitle font.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle_font: Option<String>,
    /// Bold subtitles.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle_bold: Option<bool>,
    /// How subtitle text is outlined.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle_outline: Option<SubtitleOutline>,
    /// The outline's colour.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle_outline_color: Option<String>,
    /// A shadow behind subtitle text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle_shadow: Option<bool>,
    /// The shadow's colour.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle_shadow_color: Option<String>,
    /// A background box behind subtitle text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle_background: Option<bool>,
    /// The background box's colour.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle_background_color: Option<String>,
    /// Whether the first file played is picked at random.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub random_loop: Option<bool>,
    /// Muted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub muted: Option<bool>,
    /// How a video starts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initial_state: Option<VideoInitialState>,
    /// Playback rate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate: Option<f64>,
    /// Zoom scale.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// Whether a zoom goes about the point under the pointer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zoom_to_cursor: Option<bool>,
    /// How a still picture is scaled up.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture_scaling: Option<PictureScaling>,
    /// Volume multiplier, 1.0 for 100%.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume: Option<f64>,
    /// How loud it may be set, in percent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume_max: Option<i64>,
    /// How much the volume is evened out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_levelling: Option<Levelling>,
    /// Night mode on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub night_mode: Option<bool>,
    /// The equalizer preset key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub equalizer: Option<String>,
    /// The colour a cell's title bar is drawn in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    /// Crop margins.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crop: Option<VideoCrop>,
    /// The shape the picture is cut to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crop_ratio: Option<String>,
    /// What a zoomed picture is anchored to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor: Option<VideoAnchor>,
    /// Whether the picture may be shifted past the cell's edges.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shift_past_edges: Option<bool>,
    /// Stream quality.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream_quality: Option<String>,
    /// How long quality adaptation waits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quality_adapt_delay: Option<i64>,
    /// How a dropped stream is retried.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub network_retry_mode: Option<NetworkRetryMode>,
    /// How many times a dropped stream is retried.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub network_retry_times: Option<i64>,
    /// How often a stream is reloaded, in minutes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_reload_timer: Option<i64>,
    /// Keys this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

impl PlaylistVideoDefaults {
    /// Whether the playlist overrides nothing at all: upstream serializes the
    /// model with `exclude_none=True` and drops the key when the result is an
    /// empty object, so a `video_defaults` that only names nothing is not
    /// written.
    pub fn is_empty(&self) -> bool {
        serde_json::to_value(self)
            .map(|value| value.as_object().is_some_and(|map| map.is_empty()))
            .unwrap_or(false)
    }
}

// ---------------------------------------------------------------------------
// Playlist settings (`settings` in the file)
// ---------------------------------------------------------------------------

/// The playlist-scoped settings a `.gpls` `"settings"` object holds.
///
/// Every scalar field is `Option<T>`: upstream `Playlist`'s settings fields
/// default to `None` and are dumped with `exclude_none=True`, so only what the
/// playlist overrides is written (SPEC §6.1). `videos`, `bookmarks` and `lists`
/// are NOT here — upstream pops them out of `settings`, so they are never read
/// from inside it, and never written there.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaylistSettings {
    /// The grid, as nested JSON (written by `Playlist::dumps` from
    /// [`GridState::to_file_value`], not from this struct).
    #[serde(skip)]
    pub grid_state: GridState,
    /// The window's placement: a Qt geometry string, never decoded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_state: Option<WindowState>,
    /// How seeks are synced between cells.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seek_sync_mode: Option<SeekSyncMode>,
    /// Whether views are synced.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view_sync: Option<bool>,
    /// Whether pauses are synced.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pause_sync: Option<bool>,
    /// Whether rates are synced.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate_sync: Option<bool>,
    /// Whether bookmarks are shared by every cell playing a file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bookmarks_shared: Option<bool>,
    /// Short seek step, in seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seek_step_short: Option<f64>,
    /// Medium seek step, in seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seek_step_medium: Option<f64>,
    /// Long seek step, in seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seek_step_long: Option<f64>,
    /// Zoom step, in percent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zoom_step: Option<i64>,
    /// Whether zoom steps are proportional to the current scale.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zoom_proportional: Option<bool>,
    /// Whether hidden files are skipped when reading folders.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder_skip_hidden: Option<bool>,
    /// How many entries a folder read is capped at.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder_max_entries: Option<i64>,
    /// Whether shuffling avoids files already open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shuffle_avoid_open: Option<bool>,
    /// Whether files are shuffled as the playlist opens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shuffle_on_load: Option<bool>,
    /// Whether mouse clicks are ignored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disable_mouse_click_events: Option<bool>,
    /// Whether the mouse wheel is ignored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disable_mouse_wheel_events: Option<bool>,
    /// Whether videos behind the active one are paused.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pause_background_videos: Option<bool>,
    /// The Single Mode strip.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub single_mode_strip: Option<StripMode>,
    /// Which side the Single Mode strip is on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub single_mode_strip_side: Option<StripSide>,
    /// How much the Single Mode strip is cropped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub single_mode_crop: Option<i64>,
    /// Whether videos pause when the window is minimized.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pause_minimized: Option<bool>,
    /// Whether the active cell's border is part of the overlay.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_overlay_border: Option<bool>,
    /// Whether grid lines are shown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_grid_lines: Option<bool>,
    /// Whether grid lines snap.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grid_line_snap: Option<bool>,
    /// What a moved tile snaps to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tile_snaps: Option<Vec<TileSnap>>,
    /// Free Tiles tiles that may overlap.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tile_overlap: Option<TileOverlap>,
    /// How hard a moved tile is pulled to what it lined up with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tile_pull: Option<TilePull>,
    /// Whether tiles animate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tile_animate: Option<bool>,
    /// Whether tiles lock automatically.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tile_auto_lock: Option<bool>,
    /// Whether arranging tiles asks first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tile_ask_arrange: Option<bool>,
    /// What fills the grid behind the cells.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<Background>,
    /// The custom background colour.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background_color: Option<String>,
    /// Whether the title bar follows the background.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background_title_bar_theme: Option<bool>,
    /// When a cell's overlay shows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlay_show: Option<OverlayShow>,
    /// Whether the overlay waits for the pointer to rest.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlay_delayed: Option<bool>,
    /// How long the pointer rests before the overlay shows, in seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlay_delay: Option<f64>,
    /// How long the overlay stays up, in seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlay_timeout: Option<i64>,
    /// Whether the overlay stays while the pointer rests on the controls.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlay_keep_pointed: Option<bool>,
    /// Whether the overlay fades in and out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlay_fade: Option<bool>,
    /// Whether the overlay shows as a video loads.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlay_on_load: Option<bool>,
    /// Whether the overlay shows on key presses.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlay_on_keys: Option<bool>,
    /// Whether the active cell's border line stays.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlay_line: Option<bool>,
    /// Whether marks stay once the controls are gone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlay_marks: Option<bool>,
    /// Which marks those are.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlay_marks_shown: Option<Vec<OverlayMark>>,
    /// How much of the picture the overlay's boxes hide, in percent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlay_opacity: Option<i64>,
    /// Which parts the overlay shows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlay_parts: Option<Vec<OverlayPart>>,
    /// What closing with unsaved changes does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unsaved_changes: Option<UnsavedChangesMode>,
    /// Whether the window's placement is saved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub save_window: Option<bool>,
    /// Whether the playback position is saved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub save_position: Option<bool>,
    /// Whether the playback state is saved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub save_state: Option<bool>,
    /// Whether paths are saved relative to the playlist file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub save_paths_relative: Option<bool>,
    /// Whether every setting is captured in the file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub save_all_settings: Option<bool>,
    /// What a file dropped inside the grid does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drop_action_internal: Option<DropAction>,
    /// What a file dropped from outside does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drop_action_external: Option<DropAction>,
    /// How files added to the grid are given cells.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub add_mode: Option<AddMode>,
    /// Whether adding many cells warns first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warn_many_cells: Option<bool>,
    /// How a list is shown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list_view: Option<ListView>,
    /// Whether a list shows thumbnails.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list_thumbnails: Option<bool>,
    /// Whether a list's item info is fetched.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list_get_info: Option<bool>,
    /// How often a linked list is read again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list_update: Option<ListUpdate>,
    /// The playlist's own values for new videos.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_defaults: Option<PlaylistVideoDefaults>,
    /// Saved snapshots, kept as they are: indices to `{grid_state, videos}`.
    ///
    /// Snapshots are preserved, not interpreted (P1.2 keeps them in the format
    /// layer; the UI comes later), so their videos are not validated against
    /// the filesystem and unknown fields survive.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshots: Option<BTreeMap<i64, Value>>,
    /// Keys this build does not know, at the settings level.
    #[serde(flatten)]
    pub extra: Extra,
}

// ---------------------------------------------------------------------------
// Video
// ---------------------------------------------------------------------------

/// The `Video` fields whose defaults come from the global settings table, as
/// `(video field, session key)` — the literal `session_field("...")` strings in
/// upstream `models/video.py`, never derived by renaming.
///
/// SPEC §6.4 calls this the one explicit bridge table; `json.rs` fills each
/// absent field of a file's video from here before deserializing.
pub const VIDEO_FIELD_SESSION_KEYS: &[(&str, &str)] = &[
    ("color", "video_defaults/color"),
    ("end_action", "video_defaults/end_action"),
    ("picture_time_sec", "video_defaults/picture_time"),
    ("is_dir_recursive", "video_defaults/dir_recursive"),
    ("folder_kinds", "video_defaults/folder_kinds"),
    ("list_end_action", "video_defaults/list_end_action"),
    ("list_fail_action", "video_defaults/list_fail_action"),
    ("list_fail_wait_sec", "video_defaults/list_fail_wait"),
    ("is_start_random", "video_defaults/random_loop"),
    ("rate", "video_defaults/rate"),
    ("cell_view_mode", "video_defaults/cell_view_mode"),
    ("aspect_ratio", "video_defaults/aspect_ratio"),
    ("is_muted", "video_defaults/muted"),
    ("playback_state", "video_defaults/initial_state"),
    ("scale", "video_defaults/scale"),
    ("is_zoom_to_cursor", "video_defaults/zoom_to_cursor"),
    ("picture_scaling", "video_defaults/picture_scaling"),
    ("crop", "video_defaults/crop"),
    ("crop_ratio", "video_defaults/crop_ratio"),
    ("anchor", "video_defaults/anchor"),
    ("is_shift_past_edges", "video_defaults/shift_past_edges"),
    ("volume", "video_defaults/volume"),
    ("volume_max", "video_defaults/volume_max"),
    ("transform", "video_defaults/transform"),
    ("deinterlace", "video_defaults/deinterlace"),
    ("deinterlace_mode", "video_defaults/deinterlace_mode"),
    ("stream_quality", "video_defaults/stream_quality"),
    (
        "quality_adapt_delay_sec",
        "video_defaults/quality_adapt_delay",
    ),
    ("network_retry_mode", "video_defaults/network_retry_mode"),
    ("network_retry_times", "video_defaults/network_retry_times"),
    ("auto_reload_timer_min", "video_defaults/auto_reload_timer"),
    ("audio_channel_mode", "video_defaults/audio_mode"),
    ("audio_languages", "video_defaults/audio_languages"),
    (
        "is_external_audio_autodiscover",
        "video_defaults/external_audio_autodiscover",
    ),
    ("subtitle_size", "video_defaults/subtitle_size"),
    ("subtitle_margin", "video_defaults/subtitle_margin"),
    ("subtitle_color", "video_defaults/subtitle_color"),
    ("subtitle_font", "video_defaults/subtitle_font"),
    ("subtitle_bold", "video_defaults/subtitle_bold"),
    ("subtitle_outline", "video_defaults/subtitle_outline"),
    (
        "subtitle_outline_color",
        "video_defaults/subtitle_outline_color",
    ),
    ("subtitle_shadow", "video_defaults/subtitle_shadow"),
    (
        "subtitle_shadow_color",
        "video_defaults/subtitle_shadow_color",
    ),
    ("subtitle_background", "video_defaults/subtitle_background"),
    (
        "subtitle_background_color",
        "video_defaults/subtitle_background_color",
    ),
    ("subtitle_languages", "video_defaults/subtitle_languages"),
    ("subtitle_encoding", "video_defaults/subtitle_encoding"),
    (
        "is_external_subtitle_autodiscover",
        "video_defaults/external_subtitle_autodiscover",
    ),
];

/// Bounds a field validator enforces, from `params/static.py`.
pub mod bounds {
    /// Lowest playback rate.
    pub const MIN_RATE: f64 = 0.2;
    /// Highest playback rate.
    pub const MAX_RATE: f64 = 12.0;
    /// Lowest zoom scale.
    pub const MIN_SCALE: f64 = 1.0;
    /// Highest zoom scale.
    pub const MAX_SCALE: f64 = 10.0;
    /// Lowest audio delay, in milliseconds.
    pub const MIN_AUDIO_DELAY_MS: i64 = -60_000;
    /// Highest audio delay, in milliseconds.
    pub const MAX_AUDIO_DELAY_MS: i64 = 60_000;
    /// Lowest subtitle delay, in milliseconds.
    pub const MIN_SUBTITLE_DELAY_MS: i64 = -300_000;
    /// Highest subtitle delay, in milliseconds.
    pub const MAX_SUBTITLE_DELAY_MS: i64 = 300_000;
    /// The volume maximums the UI offers, in percent.
    pub const VOLUME_MAXIMUMS: [i64; 3] = [100, 150, 200];
    /// The smallest usable aspect ratio (`1 / MAX_ASPECT_RATIO`).
    pub const MIN_ASPECT_RATIO: f64 = 0.1;
    /// The largest usable aspect ratio.
    pub const MAX_ASPECT_RATIO: f64 = 10.0;
    /// `OWN_ASPECT_RATIO`: the video's own shape.
    pub const OWN_ASPECT_RATIO: &str = "own";
    /// `NO_CROP_RATIO`: no cut by shape.
    pub const NO_CROP_RATIO: &str = "none";
}

/// Parse a `"16:9"` / `"2.35:1"` shape into its width over height, or `None`
/// for anything that is no shape (upstream `utils/aspect_calc.py`
/// `parse_aspect_ratio`).
pub fn parse_aspect_ratio(text: &str) -> Option<f64> {
    let (width, height) = text.split_once(':')?;
    let width: f64 = width.trim().parse().ok()?;
    let height: f64 = height.trim().parse().ok()?;

    if height == 0.0 {
        return None;
    }

    let ratio = width / height;

    if (bounds::MIN_ASPECT_RATIO..=bounds::MAX_ASPECT_RATIO).contains(&ratio) {
        Some(ratio)
    } else {
        None
    }
}

/// `Video`: one cell's video, with all 71 fields upstream's model has.
///
/// Field names are upstream's exactly — `audio_delay_ms`, not `audio_delay`;
/// `is_external_audio_autodiscover`, not `external_audio_autodiscover`
/// (SPEC §6.3 lists why: a wrong name is silently ignored by GridPlayer and
/// is not a field of the format at all).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Video {
    /// The video's id: a UUID4 string.
    #[serde(default = "new_video_id")]
    pub id: Uuid,
    /// The file or link, resolved against the playlist.
    pub uri: String,
    /// What the cell shows for it, when the file's own name is not wanted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The colour the cell's title bar is drawn in.
    #[serde(default = "default_color")]
    pub color: Color,

    /// Where playback was left, in milliseconds.
    /// Written by every file, but a hand-edited one may leave it out.
    #[serde(default)]
    pub current_position: i64,
    /// The start of the loop, in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_start: Option<i64>,
    /// The end of the loop, in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_end: Option<i64>,
    /// Where seeks synced by the time put it, in milliseconds.
    /// Written by every file, but a hand-edited one may leave it out.
    #[serde(default)]
    pub sync_offset_ms: i64,

    /// What the video does when it ends.
    pub end_action: VideoEndAction,
    /// How long a still picture is shown before the end action, in seconds.
    pub picture_time_sec: i64,
    /// Whether folders under the video's own are stepped through too.
    pub is_dir_recursive: bool,
    /// Which files a folder action steps through.
    pub folder_kinds: FolderKinds,
    /// The folder the video started in, when subfolders were included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir_root: Option<String>,
    /// The list this cell plays from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list_id: Option<Uuid>,
    /// Where on that list the video playing is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list_index: Option<i64>,
    /// What is done once the list has been played through.
    pub list_end_action: ListEndAction,
    /// What is done when an item of the list will not play.
    pub list_fail_action: ListFailAction,
    /// How many seconds an item's error shows before the next one.
    pub list_fail_wait_sec: i64,
    /// Whether the cell waits for what `uri` is to be read, to play that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_as_list: Option<bool>,
    /// What a channel list says to fetch a channel with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_headers: Option<HttpHeaders>,
    /// Whether the first file played is picked at random.
    pub is_start_random: bool,
    /// Playback rate.
    pub rate: f64,

    /// How the video is fitted into its cell.
    pub cell_view_mode: VideoCellViewMode,
    /// The shape the picture is shown in, `"16:9"` or `""` for its own.
    pub aspect_ratio: String,
    /// Muted.
    pub is_muted: bool,
    /// How the video starts.
    pub playback_state: VideoInitialState,
    /// Zoom scale.
    pub scale: f64,
    /// Whether a zoom goes about the point under the pointer.
    pub is_zoom_to_cursor: bool,
    /// How a still picture is scaled up.
    pub picture_scaling: PictureScaling,
    /// Crop margins: left, top, right, bottom.
    pub crop: VideoCrop,
    /// The shape the picture is cut to, `""` for the crop's margins.
    pub crop_ratio: String,
    /// What a zoomed or cropped picture is anchored to.
    pub anchor: VideoAnchor,
    /// Where the picture is moved from the anchor, in video pixels.
    /// Written by every file, but a hand-edited one may leave it out.
    #[serde(default)]
    pub shift: VideoShift,
    /// Whether the picture may be shifted past the cell's edges.
    pub is_shift_past_edges: bool,
    /// Volume multiplier: 1.0 is 100%.
    pub volume: f64,
    /// How loud it may be set, in percent.
    pub volume_max: i64,
    /// A turn or mirror of the picture.
    pub transform: VideoTransform,
    /// Whether deinterlacing is used.
    pub deinterlace: VideoDeinterlace,
    /// Which deinterlacing filter.
    pub deinterlace_mode: VideoDeinterlaceMode,
    /// Brightness and the rest: the video's own, no default for new ones.
    /// Written by every file, but a hand-edited one may leave it out.
    #[serde(default)]
    pub picture: VideoPicture,

    /// Stream quality.
    pub stream_quality: String,
    /// How long quality adaptation waits, in seconds.
    pub quality_adapt_delay_sec: i64,
    /// How a dropped stream is retried.
    pub network_retry_mode: NetworkRetryMode,
    /// How many times a dropped stream is retried.
    pub network_retry_times: i64,
    /// How often a stream is reloaded, in minutes.
    pub auto_reload_timer_min: i64,

    /// Which of the video's own tracks plays, by id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_track_id: Option<i64>,
    /// What the video's sound was chosen to be.
    pub audio_selection: AudioSelection,
    /// Which speakers the sound goes to.
    pub audio_channel_mode: AudioChannelMode,
    /// How far the sound runs behind the picture, in milliseconds.
    /// Written by every file, but a hand-edited one may leave it out.
    #[serde(default)]
    pub audio_delay_ms: i64,
    /// Its volume evened out, night mode and the equalizer.
    pub audio_effects: AudioEffects,
    /// The languages to go by where nothing was picked by hand.
    pub audio_languages: String,
    /// The way out of the machine this video's sound is sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_device: Option<AudioDevice>,
    /// Audio files picked to play alongside this video.
    /// Written by every file, but a hand-edited one may leave it out.
    #[serde(default)]
    pub external_audio: Vec<String>,
    /// Whether external audio beside the video is found automatically.
    pub is_external_audio_autodiscover: bool,

    /// What the video's subtitles were chosen to be.
    pub subtitle_selection: SubtitleSelection,
    /// How far the subtitles run behind the picture, in milliseconds.
    /// Written by every file, but a hand-edited one may leave it out.
    #[serde(default)]
    pub subtitle_delay_ms: i64,
    /// Subtitle text size.
    pub subtitle_size: i64,
    /// Subtitle margin.
    pub subtitle_margin: i64,
    /// Subtitle text colour.
    pub subtitle_color: String,
    /// Subtitle font.
    pub subtitle_font: String,
    /// Bold subtitles.
    pub subtitle_bold: bool,
    /// How subtitle text is outlined.
    pub subtitle_outline: SubtitleOutline,
    /// The outline's colour.
    pub subtitle_outline_color: String,
    /// A shadow behind subtitle text.
    pub subtitle_shadow: bool,
    /// The shadow's colour.
    pub subtitle_shadow_color: String,
    /// A background box behind subtitle text.
    pub subtitle_background: bool,
    /// The background box's colour.
    pub subtitle_background_color: String,
    /// The subtitle languages to go by.
    pub subtitle_languages: String,
    /// What a text subtitle file is read as where it is not UTF-8.
    pub subtitle_encoding: String,
    /// Subtitle files picked for this video.
    /// Written by every file, but a hand-edited one may leave it out.
    #[serde(default)]
    pub external_subtitles: Vec<String>,
    /// Whether external subtitles beside the video are found automatically.
    pub is_external_subtitle_autodiscover: bool,

    /// Keys this build does not know (a newer GridPlayer's fields, streaming
    /// fields this build has no code for).
    #[serde(flatten)]
    pub extra: Extra,
}

/// A fresh UUID4 string for a video the file gives no id for.
fn new_video_id() -> Uuid {
    Uuid::new_v4()
}

/// Upstream's default cell colour (`video_defaults/color`, `#ffffff`).
fn default_color() -> Color {
    Color::WHITE
}

impl Video {
    /// Apply upstream's field and model validators that normalize a value, in
    /// upstream's order: the aspect and crop ratios, the volume maximum, then
    /// the crop-vs-ratio exclusivity (`Video._known_*` and `_crop_one_way`).
    ///
    /// Called right after deserializing a file entry.
    pub fn normalize(&mut self) {
        self.aspect_ratio = Self::known_aspect_ratio(&self.aspect_ratio);
        self.crop_ratio = Self::known_crop_ratio(&self.crop_ratio);
        self.volume_max = Self::known_volume_max(self.volume_max);

        // Cut to a shape or by margins, never both: the shape, if any.
        if !self.crop_ratio.is_empty() {
            self.crop = VideoCrop::default();
        }
    }

    /// `_known_aspect_ratio`: one that is no shape at all is the video's own.
    fn known_aspect_ratio(value: &str) -> String {
        if value == bounds::OWN_ASPECT_RATIO || parse_aspect_ratio(value).is_some() {
            return value.to_owned();
        }

        String::new()
    }

    /// `_known_crop_ratio`: one that is no shape at all is no cut.
    fn known_crop_ratio(value: &str) -> String {
        if value == bounds::NO_CROP_RATIO || parse_aspect_ratio(value).is_some() {
            return value.to_owned();
        }

        String::new()
    }

    /// `_known_volume_max`: one edited by hand to another takes the nearest
    /// offered maximum (ties go to the lower one, as Python's `min` does).
    fn known_volume_max(value: i64) -> i64 {
        bounds::VOLUME_MAXIMUMS
            .iter()
            .copied()
            .fold(bounds::VOLUME_MAXIMUMS[0], |best, known| {
                if (known - value).abs() < (best - value).abs() {
                    known
                } else {
                    best
                }
            })
    }

    /// The ranges upstream enforces with `Field(ge=…, le=…)` and the nested
    /// models' own bounds. A failure skips this entry only (upstream catches
    /// `ValidationError` per video).
    pub fn validate(&self) -> Result<(), String> {
        let bounded = |name: &str, value: f64, low: f64, high: f64| {
            if (low..=high).contains(&value) {
                Ok(())
            } else {
                Err(format!("{name} {value} is not between {low} and {high}"))
            }
        };
        let bounded_int = |name: &str, value: i64, low: i64, high: i64| {
            if (low..=high).contains(&value) {
                Ok(())
            } else {
                Err(format!("{name} {value} is not between {low} and {high}"))
            }
        };

        bounded("rate", self.rate, bounds::MIN_RATE, bounds::MAX_RATE)?;
        bounded("scale", self.scale, bounds::MIN_SCALE, bounds::MAX_SCALE)?;
        bounded_int(
            "audio_delay_ms",
            self.audio_delay_ms,
            bounds::MIN_AUDIO_DELAY_MS,
            bounds::MAX_AUDIO_DELAY_MS,
        )?;
        bounded_int(
            "subtitle_delay_ms",
            self.subtitle_delay_ms,
            bounds::MIN_SUBTITLE_DELAY_MS,
            bounds::MAX_SUBTITLE_DELAY_MS,
        )?;

        self.picture.validate()?;
        self.audio_effects.validate()
    }

    /// Whether this video's `uri` is a local file (the only kind NativePlayer
    /// can play).
    pub fn is_local_file(&self) -> bool {
        super::uri::is_local_path(&self.uri)
    }

    /// Whether this video is playable here: a local path that exists.
    pub fn is_playable_locally(&self) -> bool {
        match super::uri::local_path(&self.uri) {
            Some(path) => super::uri::is_existing_file(path),
            None => false,
        }
    }

    /// The value `Video.model_dump(mode="json", exclude_none=True)` would give:
    /// the file form plus the fields the save flags drop
    /// (`current_position`, `playback_state`) and the empty external-file
    /// lists, which `dumps()` removes per video.
    pub fn to_model_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

impl VideoPicture {
    /// The value ranges upstream enforces on a picture.
    pub fn validate(&self) -> Result<(), String> {
        for (name, value) in [
            ("brightness", self.brightness),
            ("contrast", self.contrast),
            ("saturation", self.saturation),
            ("hue", self.hue),
            ("gamma", self.gamma),
        ] {
            if !(-100..=100).contains(&value) {
                return Err(format!(
                    "picture.{name} {value} is not between -100 and 100"
                ));
            }
        }

        for (name, value) in [
            ("sepia_amount", self.sepia_amount),
            ("sharpen_amount", self.sharpen_amount),
            ("grain_amount", self.grain_amount),
        ] {
            if !(1..=100).contains(&value) {
                return Err(format!("picture.{name} {value} is not between 1 and 100"));
            }
        }

        if !(2..=16).contains(&self.posterize_levels) {
            return Err(format!(
                "picture.posterize_levels {} is not between 2 and 16",
                self.posterize_levels,
            ));
        }

        Ok(())
    }
}

/// The lowest equalizer band gain, in dB (`EQ_BAND_MIN`).
pub const EQ_BAND_MIN: f64 = -20.0;
/// The highest equalizer band gain, in dB (`EQ_BAND_MAX`).
pub const EQ_BAND_MAX: f64 = 20.0;
/// The lowest preamp, in dB (`EQ_PREAMP_MIN`).
pub const EQ_PREAMP_MIN: f64 = -20.0;
/// The highest preamp, in dB (`EQ_PREAMP_MAX`).
///
/// 8, not 20: VLC's own preamp runs to 20 dB, and GridPlayer keeps it plain,
/// 12 dB below that (`VLC_PREAMP_NONE`), so a maximum of 8 dB is the top.
pub const EQ_PREAMP_MAX: f64 = 8.0;

/// `EQ_OFF`: the equalizer turned off.
pub const EQ_OFF: &str = "off";
/// `EQ_CUSTOM`: the bands as the viewer set them, no preset's.
pub const EQ_CUSTOM: &str = "custom";

/// `EQ_PRESETS`: VLC's presets as GridPlayer keeps them — the preamp in plain
/// dB, then the ten bands, in dB. Generated from `_VLC_PRESETS` in
/// `models/audio_effects.py` (each preamp 12 dB below VLC's own).
pub const EQ_PRESETS: &[(&str, f64, [f64; EQ_BAND_COUNT])] = &[
    (
        "flat",
        0.0,
        [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    ),
    (
        "classical",
        0.0,
        [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -7.2, -7.2, -7.2, -9.6],
    ),
    (
        "club",
        -6.0,
        [0.0, 0.0, 8.0, 5.6, 5.6, 5.6, 3.2, 0.0, 0.0, 0.0],
    ),
    (
        "dance",
        -7.0,
        [9.6, 7.2, 2.4, 0.0, 0.0, -5.6, -7.2, -7.2, 0.0, 0.0],
    ),
    (
        "full_bass",
        -7.0,
        [-8.0, 9.6, 9.6, 5.6, 1.6, -4.0, -8.0, -10.4, -11.2, -11.2],
    ),
    (
        "full_bass_treble",
        -8.0,
        [7.2, 5.6, 0.0, -7.2, -4.8, 1.6, 8.0, 11.2, 12.0, 12.0],
    ),
    (
        "full_treble",
        -9.0,
        [-9.6, -9.6, -9.6, -4.0, 2.4, 11.2, 16.0, 16.0, 16.0, 16.8],
    ),
    (
        "headphones",
        -8.0,
        [4.8, 11.2, 5.6, -3.2, -2.4, 1.6, 4.8, 9.6, 12.8, 14.4],
    ),
    (
        "large_hall",
        -7.0,
        [10.4, 10.4, 5.6, 5.6, 0.0, -4.8, -4.8, -4.8, 0.0, 0.0],
    ),
    (
        "live",
        -5.0,
        [-4.8, 0.0, 4.0, 5.6, 5.6, 5.6, 4.0, 2.4, 2.4, 2.4],
    ),
    (
        "party",
        -6.0,
        [7.2, 7.2, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 7.2, 7.2],
    ),
    (
        "pop",
        -6.0,
        [-1.6, 4.8, 7.2, 8.0, 5.6, 0.0, -2.4, -2.4, -1.6, -1.6],
    ),
    (
        "reggae",
        -4.0,
        [0.0, 0.0, 0.0, -5.6, 0.0, 6.4, 6.4, 0.0, 0.0, 0.0],
    ),
    (
        "rock",
        -7.0,
        [8.0, 4.8, -5.6, -8.0, -3.2, 4.0, 8.8, 11.2, 11.2, 11.2],
    ),
    (
        "ska",
        -6.0,
        [-2.4, -4.8, -4.0, 0.0, 4.0, 5.6, 8.8, 9.6, 11.2, 9.6],
    ),
    (
        "soft",
        -7.0,
        [4.8, 1.6, 0.0, -2.4, 0.0, 4.0, 8.0, 9.6, 11.2, 12.0],
    ),
    (
        "soft_rock",
        -5.0,
        [4.0, 4.0, 2.4, 0.0, -4.0, -5.6, -3.2, 0.0, 2.4, 8.8],
    ),
    (
        "techno",
        -7.0,
        [8.0, 5.6, 0.0, -5.6, -4.8, 0.0, 8.0, 9.6, 9.6, 8.8],
    ),
];

impl AudioEffects {
    /// A video's effects as `Video`'s `new_video_effects()` builds them: the
    /// defaults for new videos, with the preset's own preamp and bands.
    ///
    /// Upstream `with_setting("eq_preset", value)` keeps only a preset it knows;
    /// anything else — including `custom`, which names no preset — comes out as
    /// `off`. Verified by running upstream with
    /// `Settings().set("video_defaults/equalizer", "rock")`, which gives a new
    /// video `eq_preamp: -7.0` and rock's bands.
    pub fn from_defaults(defaults: &Defaults) -> Self {
        let levelling = defaults
            .str("video_defaults/audio_levelling")
            .and_then(super::enums::Levelling::parse)
            .unwrap_or(Levelling::Off);

        let mut effects = Self {
            levelling,
            is_night_mode: defaults.bool("video_defaults/night_mode").unwrap_or(false),
            ..Self::default()
        };

        let preset = defaults.str("video_defaults/equalizer").unwrap_or(EQ_OFF);

        match EQ_PRESETS.iter().find(|(name, _, _)| *name == preset) {
            Some((name, preamp, bands)) => {
                effects.eq_preset = (*name).to_owned();
                effects.eq_preamp = *preamp;
                effects.eq_bands = bands.to_vec();
            }
            None => effects.eq_preset = EQ_OFF.to_owned(),
        }

        effects
    }

    /// The ranges upstream enforces on the equalizer, as `Field(ge=…, le=…)`:
    /// exactly ten bands, each between -20 and 20 dB, and a preamp between -20
    /// and 8 dB. A value outside them fails the video's validation, so the
    /// **entry** is skipped (verified by running upstream: a video with
    /// `eq_preamp: 10.0` is dropped, the rest of the playlist stays).
    pub fn validate(&self) -> Result<(), String> {
        if self.eq_bands.len() != EQ_BAND_COUNT {
            return Err(format!(
                "audio_effects.eq_bands holds {} bands, not {EQ_BAND_COUNT}",
                self.eq_bands.len(),
            ));
        }

        if !(EQ_PREAMP_MIN..=EQ_PREAMP_MAX).contains(&self.eq_preamp) {
            return Err(format!(
                "audio_effects.eq_preamp {} is not between {EQ_PREAMP_MIN} and {EQ_PREAMP_MAX}",
                self.eq_preamp,
            ));
        }

        for band in &self.eq_bands {
            if !(EQ_BAND_MIN..=EQ_BAND_MAX).contains(band) {
                return Err(format!(
                    "audio_effects band {band} is not between {EQ_BAND_MIN} and {EQ_BAND_MAX}",
                ));
            }
        }

        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Lists (`lists` in the file)
// ---------------------------------------------------------------------------

/// `ItemDetails`: what a site says of a video on a list it has.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemDetails {
    /// Who put it up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// How many have watched it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_count: Option<i64>,
    /// When it was put up, in seconds since the epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published: Option<i64>,
    /// Whether that time is to the second rather than as near as a list says.
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_published_exact: bool,
    /// A link to its picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<String>,
    /// Keys this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// `ItemShape`: the shape a channel list says to show a channel in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemShape {
    /// The shape to show it in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aspect_ratio: Option<String>,
    /// The shape to cut it to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_ratio: Option<String>,
    /// Keys this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// `ListItem`: one file or link on a list.
///
/// `key` is upstream's runtime item key: a file can be on a list twice and its
/// items move about as it is edited, so the app needs one. The field exists on
/// the model but has `exclude=True`, so a `key` in a file is read and **never
/// written** — hence `skip_serializing` rather than a flattened unknown key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListItem {
    /// The file or link, resolved against the playlist.
    pub uri: String,
    /// What the list calls it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// How long the list says it is, in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    /// The group a channel list puts it in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// What a channel list says to fetch it with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_headers: Option<HttpHeaders>,
    /// And to show it in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<ItemShape>,
    /// Put on the list by hand, rather than read from where the list was.
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_added: bool,
    /// Its title given by the viewer, rather than read with it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_renamed: bool,
    /// What the site it is on says of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<ItemDetails>,
    /// Upstream's runtime item key: read from a file, never written to one
    /// (`Field(exclude=True)`).
    #[serde(default, skip_serializing)]
    pub key: i64,
    /// Keys this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// `ListSource`: where a list's items were read from, to read them again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListSource {
    /// A folder, a list file or a link.
    pub kind: ListSourceKind,
    /// Where, resolved against the playlist.
    pub location: String,
    /// Whether a folder's subfolders were read as well.
    ///
    /// Written even when `false`: upstream's `_without_defaults` for a list
    /// names only `is_linked`, `is_reversed` and `removed_names`, so
    /// `is_recursive: false` stays in the file (verified by running it).
    #[serde(default)]
    pub is_recursive: bool,
    /// Keys this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// `MediaList`: a list of files and links for cells to play in turn.
///
/// Only the fields upstream writes are written: `is_linked: false`,
/// `is_reversed: false` and an empty `removed_names` are the usual, so the
/// file leaves them out (`_media_list_data`'s `_without_defaults`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaList {
    /// The list's id: a UUID4 string.
    #[serde(default = "new_video_id")]
    pub id: Uuid,
    /// What the list is called.
    ///
    /// Written even when empty: upstream's `_media_list_data` sets `items`
    /// unconditionally and drops only `is_linked`, `is_reversed` and
    /// `removed_names`, so an empty list is `{"id": …, "name": "", "items": []}`.
    #[serde(default)]
    pub name: String,
    /// The items, in order.
    #[serde(default)]
    pub items: Vec<ListItem>,
    /// Where they were read from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<ListSource>,
    /// What was taken off the list by hand of what its source has.
    #[serde(default, skip_serializing_if = "is_empty")]
    pub removed: Vec<String>,
    /// Whether it is read from its source again each time the playlist opens.
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_linked: bool,
    /// The order it was put in by what its items are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<ListSort>,
    /// Back to front.
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_reversed: bool,
    /// When it was last read from its source, in seconds since the epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_at: Option<i64>,
    /// How often a linked one is read again, its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update: Option<ListUpdate>,
    /// How old what was read may be before a `custom` update reads it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_every_s: Option<i64>,
    /// What the removed items were called, in their groups.
    #[serde(default, skip_serializing_if = "is_empty")]
    pub removed_names: Vec<String>,
    /// Keys this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

impl MediaList {
    /// The list as the playlist keeps it: for a linked list read from a
    /// source, only what the viewer did to it and the items its cells play
    /// (upstream `lists_as_saved` + `list_refresh.linked_items`).
    ///
    /// `playing` holds the URIs the cells play from this list; an item on it
    /// is kept with only what identifies it and what fetches it, because the
    /// rest comes back when the source is read again.
    pub fn as_saved(&self, playing: &[String]) -> Self {
        if !self.is_linked || self.source.is_none() {
            return self.clone();
        }

        let mut kept = Self {
            items: Vec::new(),
            ..self.clone()
        };

        for item in &self.items {
            if item.is_added {
                kept.items.push(item.clone());
                continue;
            }

            let is_played = playing.iter().any(|uri| uri_key(uri) == uri_key(&item.uri));

            if item.is_renamed || is_played {
                let mut trimmed = item.clone();
                trimmed.duration_ms = None;
                trimmed.details = None;
                kept.items.push(trimmed);
            }
        }

        kept
    }

    /// The list as the file writes it: the paths on it written the way the
    /// videos' are (upstream `_media_list_data`).
    pub fn to_file_value(&self, relative: bool, base_dir: Option<&std::path::Path>) -> Value {
        let mut value = serde_json::to_value(self).unwrap_or(Value::Null);

        if let Some(items) = value.get_mut("items").and_then(Value::as_array_mut) {
            for item in items {
                rewrite_uri(item, "uri", relative, base_dir);
            }
        }

        if let Some(removed) = value.get_mut("removed").and_then(Value::as_array_mut) {
            for uri in removed.iter_mut() {
                if let Some(text) = uri.as_str() {
                    *uri = Value::from(super::uri::dump_uri(text, relative, base_dir));
                }
            }
        }

        if let Some(source) = value.get_mut("source") {
            rewrite_uri(source, "location", relative, base_dir);
        }

        value
    }
}

/// Rewrite a `key` field of a JSON object through `dump_uri`, if present.
fn rewrite_uri(value: &mut Value, key: &str, relative: bool, base_dir: Option<&std::path::Path>) {
    let Some(uri) = value.get(key).and_then(Value::as_str) else {
        return;
    };

    let dumped = super::uri::dump_uri(uri, relative, base_dir);
    if let Some(map) = value.as_object_mut() {
        map.insert(key.to_owned(), Value::from(dumped));
    }
}

/// What an item is matched by: the same file or link is the same item.
///
/// Upstream case-folds on macOS, where the filesystem is case-insensitive.
pub fn uri_key(uri: &str) -> String {
    if super::uri::is_url(uri) {
        return uri.to_owned();
    }

    if cfg!(any(target_os = "macos", target_os = "windows")) {
        return uri.to_lowercase();
    }

    uri.to_owned()
}

// ---------------------------------------------------------------------------
// Playlist
// ---------------------------------------------------------------------------

/// The `Playlist` file model: `settings`, the videos and the top-level arrays.
///
/// This is the shape of the file, not the player's state. `Playlist::dumps`
/// writes it exactly as upstream's `Playlist.dumps` does (see `json.rs` for
/// the rules); `PlaylistDocument` wraps it with the load report and the
/// entries NativePlayer keeps so a save never loses them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Playlist {
    /// The playlist-scoped settings.
    pub settings: PlaylistSettings,
    /// The videos, in the order the file lists them.
    pub videos: Vec<Video>,
    /// The bookmarks the playlist keeps, per file.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bookmarks: Vec<FileBookmarks>,
    /// The lists cells play from.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lists: Vec<MediaList>,
}

impl Playlist {
    /// `_effective_flag`: the playlist's own value, else the global default.
    pub fn effective_flag(&self, flag: SaveFlag, defaults: &Defaults) -> bool {
        let (own, default_key) = match flag {
            SaveFlag::Position => (self.settings.save_position, "playlist/save_position"),
            SaveFlag::State => (self.settings.save_state, "playlist/save_state"),
            SaveFlag::Window => (self.settings.save_window, "playlist/save_window"),
            SaveFlag::PathsRelative => (
                self.settings.save_paths_relative,
                "playlist/save_paths_relative",
            ),
        };

        own.unwrap_or_else(|| defaults.bool(default_key).unwrap_or(false))
    }

    /// The overrides the playlist installs for the session: every setting the
    /// file actually stores, as `settings key → JSON value`.
    ///
    /// Upstream `overrides_from_playlist` + `grid_overrides_from_state`. These
    /// are what a *new* video added to this playlist gets (SPEC §6.4) — the
    /// videos already in the file were built from global defaults.
    pub fn playlist_overrides(&self) -> BTreeMap<String, Value> {
        let mut overrides = BTreeMap::new();

        if let Some(defaults) = &self.settings.video_defaults {
            for (key, value) in video_default_overrides(defaults) {
                overrides.insert(key, value);
            }
        }

        for (key, value) in playlist_overrides(&self.settings) {
            overrides.insert(key, value);
        }

        for (key, value) in self.settings.grid_state.overrides() {
            overrides.insert(key, value);
        }

        overrides
    }
}

/// Which save flag is being asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveFlag {
    /// `playlist/save_position` — whether `current_position` is written.
    Position,
    /// `playlist/save_state` — whether `playback_state` is written.
    State,
    /// `playlist/save_window` — whether `window_state` is written.
    Window,
    /// `playlist/save_paths_relative` — whether paths are relativized.
    PathsRelative,
}

/// `PLAYLIST_ATTRS`: the setting key each `Playlist` settings attribute fills.
///
/// Copied from `params/settings_bindings.py`; the string literals are the
/// format's, so they are never derived from Rust field names.
pub const PLAYLIST_ATTRS: &[(&str, &str)] = &[
    ("playlist/unsaved_changes", "unsaved_changes"),
    ("playlist/save_window", "save_window"),
    ("playlist/save_position", "save_position"),
    ("playlist/save_state", "save_state"),
    ("playlist/save_paths_relative", "save_paths_relative"),
    ("playlist/save_all_settings", "save_all_settings"),
    (
        "playlist/pause_background_videos",
        "pause_background_videos",
    ),
    ("playlist/single_mode_strip", "single_mode_strip"),
    ("playlist/single_mode_strip_side", "single_mode_strip_side"),
    ("playlist/single_mode_crop", "single_mode_crop"),
    ("playlist/pause_minimized", "pause_minimized"),
    ("playlist/bookmarks_shared", "bookmarks_shared"),
    ("playlist/seek_step_short", "seek_step_short"),
    ("playlist/seek_step_medium", "seek_step_medium"),
    ("playlist/seek_step_long", "seek_step_long"),
    ("playlist/zoom_step", "zoom_step"),
    ("playlist/zoom_proportional", "zoom_proportional"),
    ("playlist/folder_skip_hidden", "folder_skip_hidden"),
    ("playlist/folder_max_entries", "folder_max_entries"),
    ("playlist/shuffle_avoid_open", "shuffle_avoid_open"),
    ("playlist/seek_sync_mode", "seek_sync_mode"),
    ("playlist/view_sync", "view_sync"),
    ("playlist/pause_sync", "pause_sync"),
    ("playlist/rate_sync", "rate_sync"),
    (
        "playlist/disable_mouse_click_events",
        "disable_mouse_click_events",
    ),
    (
        "playlist/disable_mouse_wheel_events",
        "disable_mouse_wheel_events",
    ),
    ("playlist/show_overlay_border", "show_overlay_border"),
    ("playlist/show_grid_lines", "show_grid_lines"),
    ("playlist/grid_line_snap", "grid_line_snap"),
    ("playlist/tile_snaps", "tile_snaps"),
    ("playlist/tile_overlap", "tile_overlap"),
    ("playlist/tile_pull", "tile_pull"),
    ("playlist/tile_animate", "tile_animate"),
    ("playlist/tile_auto_lock", "tile_auto_lock"),
    ("playlist/tile_ask_arrange", "tile_ask_arrange"),
    ("playlist/background", "background"),
    ("playlist/background_color", "background_color"),
    (
        "playlist/background_title_bar_theme",
        "background_title_bar_theme",
    ),
    ("playlist/overlay_show", "overlay_show"),
    ("playlist/overlay_delayed", "overlay_delayed"),
    ("playlist/overlay_delay", "overlay_delay"),
    ("playlist/overlay_timeout", "overlay_timeout"),
    ("playlist/overlay_keep_pointed", "overlay_keep_pointed"),
    ("playlist/overlay_fade", "overlay_fade"),
    ("playlist/overlay_on_load", "overlay_on_load"),
    ("playlist/overlay_on_keys", "overlay_on_keys"),
    ("playlist/overlay_line", "overlay_line"),
    ("playlist/overlay_marks", "overlay_marks"),
    ("playlist/overlay_marks_shown", "overlay_marks_shown"),
    ("playlist/overlay_opacity", "overlay_opacity"),
    ("playlist/overlay_parts", "overlay_parts"),
    ("playlist/shuffle_on_load", "shuffle_on_load"),
    ("playlist/drop_action_internal", "drop_action_internal"),
    ("playlist/drop_action_external", "drop_action_external"),
    ("playlist/add_mode", "add_mode"),
    ("playlist/warn_many_cells", "warn_many_cells"),
    ("playlist/list_view", "list_view"),
    ("playlist/list_thumbnails", "list_thumbnails"),
    ("playlist/list_get_info", "list_get_info"),
    ("playlist/list_update", "list_update"),
];

/// The non-null `Playlist` settings as `(setting key, JSON value)`.
fn playlist_overrides(settings: &PlaylistSettings) -> Vec<(String, Value)> {
    let Ok(value) = serde_json::to_value(settings) else {
        return Vec::new();
    };

    let Some(map) = value.as_object() else {
        return Vec::new();
    };

    PLAYLIST_ATTRS
        .iter()
        .filter_map(|(key, attr)| {
            map.get(*attr)
                .map(|value| ((*key).to_owned(), value.clone()))
        })
        .collect()
}

/// `VIDEO_DEFAULT_ATTRS`: the setting key each `PlaylistVideoDefaults`
/// attribute fills, for the non-`Video`-named ones.
///
/// The `.gpls` `video_defaults` object uses `PlaylistVideoDefaults`' names
/// (`muted`, `picture_time`, `dir_recursive`, `audio_mode`, …), while the
/// setting keys are `Video`-scoped (`video_defaults/picture_time`). This table
/// is upstream's `VIDEO_DEFAULT_ATTRS`, copied verbatim — never derived.
pub const VIDEO_DEFAULT_ATTRS: &[(&str, &str)] = &[
    ("video_defaults/color", "color"),
    ("video_defaults/audio_track_mode", "audio_track_mode"),
    ("video_defaults/audio_languages", "audio_languages"),
    (
        "video_defaults/external_audio_autodiscover",
        "external_audio_autodiscover",
    ),
    ("video_defaults/audio_mode", "audio_mode"),
    ("video_defaults/volume", "volume"),
    ("video_defaults/volume_max", "volume_max"),
    ("video_defaults/audio_levelling", "audio_levelling"),
    ("video_defaults/night_mode", "night_mode"),
    ("video_defaults/equalizer", "equalizer"),
    ("video_defaults/muted", "muted"),
    ("video_defaults/subtitle_track_mode", "subtitle_track_mode"),
    ("video_defaults/subtitle_languages", "subtitle_languages"),
    ("video_defaults/subtitle_encoding", "subtitle_encoding"),
    (
        "video_defaults/external_subtitle_autodiscover",
        "external_subtitle_autodiscover",
    ),
    ("video_defaults/subtitle_font", "subtitle_font"),
    ("video_defaults/subtitle_size", "subtitle_size"),
    ("video_defaults/subtitle_color", "subtitle_color"),
    ("video_defaults/subtitle_bold", "subtitle_bold"),
    ("video_defaults/subtitle_margin", "subtitle_margin"),
    ("video_defaults/subtitle_outline", "subtitle_outline"),
    (
        "video_defaults/subtitle_outline_color",
        "subtitle_outline_color",
    ),
    ("video_defaults/subtitle_shadow", "subtitle_shadow"),
    (
        "video_defaults/subtitle_shadow_color",
        "subtitle_shadow_color",
    ),
    ("video_defaults/subtitle_background", "subtitle_background"),
    (
        "video_defaults/subtitle_background_color",
        "subtitle_background_color",
    ),
    ("video_defaults/scale", "scale"),
    ("video_defaults/zoom_to_cursor", "zoom_to_cursor"),
    ("video_defaults/picture_scaling", "picture_scaling"),
    ("video_defaults/cell_view_mode", "cell_view_mode"),
    ("video_defaults/aspect_ratio", "aspect_ratio"),
    ("video_defaults/crop", "crop"),
    ("video_defaults/crop_ratio", "crop_ratio"),
    ("video_defaults/anchor", "anchor"),
    ("video_defaults/shift_past_edges", "shift_past_edges"),
    ("video_defaults/transform", "transform"),
    ("video_defaults/deinterlace", "deinterlace"),
    ("video_defaults/deinterlace_mode", "deinterlace_mode"),
    ("video_defaults/end_action", "end_action"),
    ("video_defaults/picture_time", "picture_time"),
    ("video_defaults/dir_recursive", "dir_recursive"),
    ("video_defaults/folder_kinds", "folder_kinds"),
    ("video_defaults/list_end_action", "list_end_action"),
    ("video_defaults/list_fail_action", "list_fail_action"),
    ("video_defaults/list_fail_wait", "list_fail_wait"),
    ("video_defaults/random_loop", "random_loop"),
    ("video_defaults/initial_state", "initial_state"),
    ("video_defaults/rate", "rate"),
    ("video_defaults/stream_quality", "stream_quality"),
    ("video_defaults/quality_adapt_delay", "quality_adapt_delay"),
    ("video_defaults/network_retry_mode", "network_retry_mode"),
    ("video_defaults/network_retry_times", "network_retry_times"),
    ("video_defaults/auto_reload_timer", "auto_reload_timer"),
];

/// The non-null `PlaylistVideoDefaults` as `(setting key, JSON value)`.
fn video_default_overrides(defaults: &PlaylistVideoDefaults) -> Vec<(String, Value)> {
    let Ok(value) = serde_json::to_value(defaults) else {
        return Vec::new();
    };

    let Some(map) = value.as_object() else {
        return Vec::new();
    };

    VIDEO_DEFAULT_ATTRS
        .iter()
        .filter_map(|(key, attr)| {
            map.get(*attr)
                .map(|value| ((*key).to_owned(), value.clone()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_and_shift_and_window_state_are_arrays() {
        // Pydantic writes NamedTuples as arrays, never objects (SPEC §6.3).
        assert_eq!(
            serde_json::to_string(&VideoCrop([10, 20, 30, 40])).unwrap(),
            "[10,20,30,40]",
        );
        assert_eq!(
            serde_json::to_string(&VideoShift([15, -25])).unwrap(),
            "[15,-25]"
        );
        assert_eq!(
            serde_json::to_string(&WindowState(false, false, "AdQwAAA=".to_owned())).unwrap(),
            "[false,false,\"AdQwAAA=\"]",
        );
        let crop: VideoCrop = serde_json::from_str("[1,2,3,4]").unwrap();
        assert_eq!(crop, VideoCrop([1, 2, 3, 4]));
        assert!(serde_json::from_str::<VideoCrop>("[1,2,3]").is_err());
    }

    #[test]
    fn selections_are_tagged_objects() {
        assert_eq!(
            serde_json::to_string(&AudioSelection::Default).unwrap(),
            "{\"kind\":\"default\"}",
        );
        assert_eq!(
            serde_json::to_string(&SubtitleSelection::Preferred).unwrap(),
            "{\"kind\":\"preferred\"}",
        );
        assert_eq!(
            serde_json::to_string(&AudioSelection::External {
                file: "external/dub.mka".to_owned(),
                track: 2,
            })
            .unwrap(),
            "{\"kind\":\"external\",\"file\":\"external/dub.mka\",\"track\":2}",
        );
        assert_eq!(
            serde_json::to_string(&AudioSelection::Track { id: 3 }).unwrap(),
            "{\"kind\":\"track\",\"id\":3}",
        );
        let parsed: AudioSelection =
            serde_json::from_str("{\"kind\":\"external\",\"file\":\"a.mka\"}").unwrap();
        assert_eq!(
            parsed,
            AudioSelection::External {
                file: "a.mka".to_owned(),
                track: 0,
            },
            "track defaults to 0",
        );
    }

    #[test]
    fn selection_defaults_follow_the_track_mode() {
        assert_eq!(
            AudioSelection::from_track_mode("disabled"),
            AudioSelection::Disabled,
        );
        assert_eq!(
            AudioSelection::from_track_mode("preferred"),
            AudioSelection::Preferred,
        );
        assert_eq!(
            AudioSelection::from_track_mode("explicit"),
            AudioSelection::Default,
            "a mode that is no default falls back to the file's own track",
        );
        assert_eq!(
            SubtitleSelection::from_track_mode("default"),
            SubtitleSelection::Default,
        );
        assert_eq!(
            SubtitleSelection::from_track_mode("nonsense"),
            SubtitleSelection::Disabled,
            "subtitles are off until asked for",
        );
    }

    #[test]
    fn grid_state_writes_only_what_was_stored() {
        let state: GridState = serde_json::from_str(r#"{"mode":"fixed","rows":3,"cells":[]}"#)
            .expect("grid state parses");

        assert!(state.is_tiles_as_placed, "never written, true on load");
        assert_eq!(
            state.to_file_value(),
            Some(serde_json::json!({"mode": "fixed", "rows": 3})),
            "an empty cells array is dropped, like any empty collection",
        );
        assert_eq!(GridState::default().to_file_value(), None, "nothing stored");
    }

    #[test]
    fn grid_state_round_trips_unknown_keys() {
        let state: GridState =
            serde_json::from_str(r#"{"mode":"free","future_field":{"a":1}}"#).unwrap();
        let dumped = state.to_file_value().unwrap();
        assert_eq!(dumped["future_field"], serde_json::json!({"a": 1}));
    }

    #[test]
    fn grid_state_overrides_are_only_explicit_keys() {
        let state: GridState =
            serde_json::from_str(r#"{"mode":"fixed","is_linked":false}"#).unwrap();
        let overrides: BTreeMap<String, Value> = state.overrides().into_iter().collect();

        assert_eq!(
            overrides.get("playlist/grid_mode"),
            Some(&Value::from("fixed")),
        );
        assert_eq!(
            overrides.get("playlist/grid_link"),
            Some(&Value::from(false)),
            "an explicit false is an override",
        );
        assert!(
            !overrides.contains_key("playlist/grid_rows"),
            "rows were not stored, so they are not overridden",
        );
    }

    #[test]
    fn grid_state_resolves_inherited_values_from_defaults() {
        let state: GridState = serde_json::from_str(r#"{"mode":"fixed"}"#).unwrap();
        let resolved = state.resolved(Defaults::global());

        assert_eq!(resolved.mode, GridMode::Fixed);
        assert_eq!(resolved.rows, 3, "global default playlist/grid_rows");
        assert_eq!(resolved.cols, 3);
        assert!(resolved.is_fit, "global default playlist/grid_fit");
        assert_eq!(resolved.tile_resize, TileResize::Fit);
        assert_eq!(resolved.tile_crop, 20);
    }

    #[test]
    fn equalizer_bounds_are_upstreams() {
        // `EQ_PREAMP_MAX = 8.0` (not 20), bands -20..20, exactly ten of them.
        let mut effects = AudioEffects::default();
        assert!(effects.validate().is_ok());

        effects.eq_preamp = EQ_PREAMP_MAX;
        assert!(effects.validate().is_ok(), "8 dB is still allowed");
        effects.eq_preamp = 8.1;
        assert!(effects.validate().is_err(), "above 8 dB is not");
        effects.eq_preamp = EQ_PREAMP_MIN;
        assert!(effects.validate().is_ok(), "-20 dB is allowed");
        effects.eq_preamp = -20.1;
        assert!(effects.validate().is_err());

        effects.eq_preamp = 0.0;
        effects.eq_bands[3] = EQ_BAND_MAX;
        assert!(effects.validate().is_ok());
        effects.eq_bands[3] = 20.1;
        assert!(effects.validate().is_err());
        effects.eq_bands[3] = 0.0;

        effects.eq_bands.pop();
        assert!(effects.validate().is_err(), "eleven bands are not ten");
        effects.eq_bands.push(0.0);
        effects.eq_bands.push(0.0);
        assert!(effects.validate().is_err(), "eleven bands are not ten");
    }

    #[test]
    fn equalizer_defaults_take_the_preset_preamp_and_bands() {
        // `new_video_effects().with_setting("eq_preset", …)`: a known preset
        // brings its preamp and bands, anything else (`custom` included) is off.
        let mut overrides = BTreeMap::new();
        overrides.insert(
            "video_defaults/equalizer".to_owned(),
            serde_json::json!("rock"),
        );

        let defaults = Defaults::global().with_overrides(&overrides);
        let effects = AudioEffects::from_defaults(&defaults);

        assert_eq!(effects.eq_preset, "rock");
        assert_eq!(effects.eq_preamp, -7.0);
        assert_eq!(
            effects.eq_bands,
            vec![8.0, 4.8, -5.6, -8.0, -3.2, 4.0, 8.8, 11.2, 11.2, 11.2],
        );

        overrides.insert(
            "video_defaults/equalizer".to_owned(),
            serde_json::json!("custom"),
        );
        let effects = AudioEffects::from_defaults(&Defaults::global().with_overrides(&overrides));
        assert_eq!(effects.eq_preset, "off", "`custom` names no preset");
        assert_eq!(effects.eq_preamp, 0.0);
        assert_eq!(effects.eq_bands, vec![0.0; EQ_BAND_COUNT]);

        overrides.insert(
            "video_defaults/equalizer".to_owned(),
            serde_json::json!("nonsense"),
        );
        let effects = AudioEffects::from_defaults(&Defaults::global().with_overrides(&overrides));
        assert_eq!(effects.eq_preset, "off", "an unknown preset is off");
    }

    #[test]
    fn every_preset_in_the_table_is_within_the_bounds() {
        // The table is generated from upstream; if a bass band ever leaves the
        // allowed range, a video that takes that preset would fail validation.
        for (name, preamp, bands) in EQ_PRESETS {
            let effects = AudioEffects {
                eq_preset: (*name).to_owned(),
                eq_preamp: *preamp,
                eq_bands: bands.to_vec(),
                ..AudioEffects::default()
            };

            assert!(
                effects.validate().is_ok(),
                "preset {name} is out of bounds: {effects:?}",
            );
        }
        assert_eq!(EQ_PRESETS.len(), 18, "VLC's presets, all of them");
    }

    #[test]
    fn picture_and_effects_defaults_are_upstreams() {
        assert_eq!(
            serde_json::to_value(VideoPicture::default()).unwrap(),
            serde_json::json!({
                "brightness": 0, "contrast": 0, "saturation": 0, "hue": 0,
                "gamma": 0, "invert": false, "grayscale": false, "sepia": false,
                "posterize": false, "sharpen": false, "grain": false,
                "sepia_amount": 50, "posterize_levels": 6, "sharpen_amount": 50,
                "grain_amount": 50,
            }),
        );
        assert_eq!(
            serde_json::to_value(AudioEffects::default()).unwrap(),
            serde_json::json!({
                "levelling": "off", "is_night_mode": false, "eq_preset": "off",
                "eq_preamp": 0.0, "eq_bands": [0.0, 0.0, 0.0, 0.0, 0.0,
                                               0.0, 0.0, 0.0, 0.0, 0.0],
            }),
        );
    }

    #[test]
    fn video_picture_ranges_are_checked() {
        let mut picture = VideoPicture::default();
        assert!(picture.validate().is_ok());

        picture.brightness = 101;
        assert!(picture.validate().is_err());

        picture.brightness = 0;
        picture.posterize_levels = 17;
        assert!(picture.validate().is_err());

        picture.posterize_levels = 6;
        picture.grain_amount = 0;
        assert!(picture.validate().is_err());
    }

    #[test]
    fn volume_max_snaps_to_the_nearest_offered_maximum() {
        assert_eq!(Video::known_volume_max(100), 100);
        assert_eq!(Video::known_volume_max(140), 150);
        assert_eq!(Video::known_volume_max(160), 150);
        // 175 is 25 away from both 150 and 200: Python's `min` keeps the first.
        assert_eq!(Video::known_volume_max(175), 150);
        assert_eq!(Video::known_volume_max(0), 100);
        assert_eq!(
            Video::known_volume_max(125),
            100,
            "a tie goes to the lower maximum, as Python's min does",
        );
    }

    #[test]
    fn a_shape_that_is_no_shape_becomes_empty() {
        assert_eq!(Video::known_aspect_ratio("16:9"), "16:9");
        assert_eq!(Video::known_aspect_ratio("2.35:1"), "2.35:1");
        assert_eq!(Video::known_aspect_ratio("own"), "own");
        assert_eq!(Video::known_aspect_ratio("wide"), "");
        assert_eq!(Video::known_aspect_ratio("16:0"), "");
        assert_eq!(Video::known_aspect_ratio("100:1"), "");
        assert_eq!(Video::known_crop_ratio("none"), "none");
        assert_eq!(Video::known_crop_ratio("garbage"), "");
    }

    #[test]
    fn aspect_ratio_parsing_matches_upstream_bounds() {
        assert_eq!(parse_aspect_ratio("16:9"), Some(16.0 / 9.0));
        assert_eq!(parse_aspect_ratio("2.35:1"), Some(2.35));
        assert_eq!(parse_aspect_ratio("16"), None);
        assert_eq!(parse_aspect_ratio("a:b"), None);
        assert_eq!(parse_aspect_ratio("16:0"), None);
        assert_eq!(parse_aspect_ratio(""), None);
    }

    #[test]
    fn normalize_resets_crop_when_a_shape_is_cut() {
        let mut video = video_fixture();
        video.crop_ratio = "2.35:1".to_owned();
        video.crop = VideoCrop([1, 2, 3, 4]);
        video.normalize();

        assert_eq!(video.crop, VideoCrop::default());
        assert_eq!(video.crop_ratio, "2.35:1");

        let mut margins = video_fixture();
        margins.crop = VideoCrop([1, 2, 3, 4]);
        margins.normalize();
        assert_eq!(margins.crop, VideoCrop([1, 2, 3, 4]));
        assert_eq!(margins.crop_ratio, "");
    }

    #[test]
    fn bookmarks_are_sorted_and_one_to_a_place() {
        let bookmarks = vec![
            Bookmark {
                time_ms: 5000,
                name: None,
                color: None,
                extra: Extra::new(),
            },
            Bookmark {
                time_ms: 1000,
                name: Some("first".to_owned()),
                color: None,
                extra: Extra::new(),
            },
            Bookmark {
                time_ms: 5000,
                name: Some("second at 5s".to_owned()),
                color: None,
                extra: Extra::new(),
            },
        ];

        let sorted = FileBookmarks::sort_bookmarks(bookmarks);
        assert_eq!(sorted.len(), 2);
        assert_eq!(sorted[0].time_ms, 1000);
        assert_eq!(
            sorted[1].name.as_deref(),
            None,
            "the first of those at one place is kept, as upstream's in_order does",
        );
    }

    #[test]
    fn a_bookmark_is_read_the_way_upstream_reads_it() {
        // Verified against upstream `Playlist.parse`: a numeric string's
        // `time_ms` is read, a fractional or negative or missing one is not, and
        // a colour that is not exactly `#rrggbb` costs only the colour.
        let from = |value: serde_json::Value| Bookmark::from_value(&value);

        assert_eq!(
            from(serde_json::json!({"time_ms": 100, "color": "#00FF00"}))
                .expect("a plain bookmark")
                .color
                .as_deref(),
            Some("#00ff00"),
            "the colour is lowercased",
        );
        assert_eq!(
            from(serde_json::json!({"time_ms": 500, "color": "red"}))
                .expect("a named colour is still a bookmark")
                .color,
            None,
            "a colour that is no #rrggbb only costs the colour",
        );
        for bad_colour in ["#12345", "#1234567", "hsl(120, 50%, 50%)", "#12345678"] {
            assert_eq!(
                from(serde_json::json!({"time_ms": 1, "color": bad_colour}))
                    .unwrap_or_else(|| panic!("{bad_colour} keeps the bookmark"))
                    .color,
                None,
                "{bad_colour} is no #rrggbb",
            );
        }

        assert!(
            from(serde_json::json!({"time_ms": -5})).is_none(),
            "negative"
        );
        assert!(
            from(serde_json::json!({"name": "no time"})).is_none(),
            "missing"
        );
        assert!(
            from(serde_json::json!({"time_ms": 1000.5})).is_none(),
            "a fraction is no millisecond",
        );
        assert!(from(serde_json::json!({"time_ms": true})).is_none());
        assert!(from(serde_json::json!("not an object")).is_none());
        assert!(
            from(serde_json::json!({"time_ms": 0})).is_some(),
            "zero is a place"
        );
        assert_eq!(
            from(serde_json::json!({"time_ms": "1000"}))
                .expect("a numeric string is read")
                .time_ms,
            1000,
        );
        assert!(
            from(serde_json::json!({"time_ms": 1000, "name": 5})).is_none(),
            "a name that is no string is no bookmark",
        );
    }

    #[test]
    fn bookmarks_are_deduplicated_by_place_keeping_the_first() {
        // `in_order`: `{time_ms: b for b in reversed(bookmarks)}`, so the first
        // bookmark of the file at each time survives, sorted by time.
        let bookmark = |time_ms: i64, name: &str| Bookmark {
            time_ms,
            name: Some(name.to_owned()),
            color: None,
            extra: Extra::new(),
        };

        let sorted = FileBookmarks::normalize_bookmarks(vec![
            bookmark(500, "first at 500"),
            bookmark(100, "only at 100"),
            bookmark(500, "second at 500"),
            bookmark(1500, "only at 1500"),
        ]);

        assert_eq!(
            sorted
                .iter()
                .map(|bookmark| (bookmark.time_ms, bookmark.name.as_deref()))
                .collect::<Vec<_>>(),
            vec![
                (100, Some("only at 100")),
                (500, Some("first at 500")),
                (1500, Some("only at 1500")),
            ],
        );
    }

    #[test]
    fn bookmark_colour_is_validated_not_trusted() {
        assert_eq!(
            bookmark_color(Some(&Value::from("#00FF00"))),
            Some("#00ff00".to_owned()),
        );
        assert_eq!(bookmark_color(Some(&Value::from("red"))), None);
        assert_eq!(bookmark_color(Some(&Value::from("#00ff0"))), None);
        assert_eq!(bookmark_color(None), None);
    }

    #[test]
    fn media_list_leaves_out_what_is_usual() {
        let list = MediaList {
            id: Uuid::parse_str("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa").unwrap(),
            name: "Local List".to_owned(),
            items: vec![ListItem {
                uri: "/tmp/a.mp4".to_owned(),
                title: None,
                duration_ms: None,
                group: None,
                http_headers: None,
                shape: None,
                is_added: false,
                is_renamed: false,
                details: None,
                key: 0,
                extra: Extra::new(),
            }],
            source: None,
            removed: Vec::new(),
            is_linked: false,
            sort: None,
            is_reversed: false,
            read_at: None,
            update: None,
            update_every_s: None,
            removed_names: Vec::new(),
            extra: Extra::new(),
        };

        assert_eq!(
            list.to_file_value(false, None),
            serde_json::json!({
                "id": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
                "name": "Local List",
                "items": [{"uri": "/tmp/a.mp4"}],
            }),
            "an item that is neither added nor renamed is just its uri",
        );
    }

    #[test]
    fn an_empty_list_still_writes_its_name_and_items() {
        // Upstream `_media_list_data`: `items` is set unconditionally and only
        // `is_linked`, `is_reversed` and `removed_names` are dropped, so an
        // empty list is exactly `{"id": …, "name": "", "items": []}`
        // (verified by running upstream).
        let list = MediaList {
            id: Uuid::parse_str("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa").unwrap(),
            name: String::new(),
            items: Vec::new(),
            source: None,
            removed: Vec::new(),
            is_linked: false,
            sort: None,
            is_reversed: false,
            read_at: None,
            update: None,
            update_every_s: None,
            removed_names: Vec::new(),
            extra: Extra::new(),
        };

        assert_eq!(
            list.to_file_value(false, None),
            serde_json::json!({
                "id": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
                "name": "",
                "items": [],
            }),
        );
    }

    #[test]
    fn a_list_item_key_is_read_and_never_written() {
        // `ListItem.key` is `Field(exclude=True)` upstream: a file may carry one,
        // and the dump never has it (verified by running upstream).
        let item: ListItem =
            serde_json::from_value(serde_json::json!({"uri": "/tmp/a.mp4", "key": 77}))
                .expect("an item with a key reads");

        assert_eq!(item.key, 77, "the key is read");
        assert_eq!(
            item.extra.len(),
            0,
            "and is not mistaken for an unknown key"
        );
        assert_eq!(
            serde_json::to_value(&item).unwrap(),
            serde_json::json!({"uri": "/tmp/a.mp4"}),
            "and is never written",
        );
    }

    #[test]
    fn a_list_source_writes_is_recursive_even_when_false() {
        // `_without_defaults` for a list names only `is_linked`, `is_reversed`
        // and `removed_names`, so this stays in the file (verified).
        let source = ListSource {
            kind: crate::playlist::enums::ListSourceKind::Folder,
            location: "/videos".to_owned(),
            is_recursive: false,
            extra: Extra::new(),
        };

        assert_eq!(
            serde_json::to_value(&source).unwrap(),
            serde_json::json!({
                "kind": "folder",
                "location": "/videos",
                "is_recursive": false,
            }),
        );
    }

    #[test]
    fn media_list_rewrites_paths_like_the_videos_do() {
        let list = MediaList {
            id: Uuid::parse_str("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa").unwrap(),
            name: String::new(),
            items: vec![ListItem {
                uri: "/base/videos/a.mp4".to_owned(),
                title: None,
                duration_ms: None,
                group: None,
                http_headers: None,
                shape: None,
                is_added: true,
                is_renamed: false,
                details: None,
                key: 0,
                extra: Extra::new(),
            }],
            source: Some(ListSource {
                kind: ListSourceKind::Url,
                location: "https://example.com/list.m3u".to_owned(),
                is_recursive: false,
                extra: Extra::new(),
            }),
            removed: vec!["/base/videos/gone.mp4".to_owned()],
            is_linked: true,
            sort: None,
            is_reversed: false,
            read_at: None,
            update: None,
            update_every_s: None,
            removed_names: vec!["Gone".to_owned()],
            extra: Extra::new(),
        };

        let value = list.to_file_value(true, Some(std::path::Path::new("/base/media")));

        assert_eq!(
            value["items"][0]["uri"],
            serde_json::json!("../videos/a.mp4")
        );
        assert_eq!(value["removed"][0], serde_json::json!("../videos/gone.mp4"));
        assert_eq!(value["items"][0]["is_added"], serde_json::json!(true));
        assert_eq!(
            value["source"]["location"],
            serde_json::json!("https://example.com/list.m3u"),
            "a URL stays a URL",
        );
        assert_eq!(value["is_linked"], serde_json::json!(true));
    }

    #[test]
    fn a_linked_list_is_saved_with_only_what_was_done_to_it() {
        let item = |uri: &str, is_added: bool, is_renamed: bool| ListItem {
            uri: uri.to_owned(),
            title: None,
            duration_ms: Some(1000),
            group: None,
            http_headers: None,
            shape: None,
            is_added,
            is_renamed,
            details: None,
            key: 0,
            extra: Extra::new(),
        };

        let list = MediaList {
            id: Uuid::parse_str("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa").unwrap(),
            name: "Channel list".to_owned(),
            items: vec![
                item("/base/one.mp4", false, false),
                item("/base/two.mp4", true, false),
                item("/base/three.mp4", false, true),
            ],
            source: Some(ListSource {
                kind: ListSourceKind::Url,
                location: "https://example.com/list.m3u".to_owned(),
                is_recursive: false,
                extra: Extra::new(),
            }),
            removed: Vec::new(),
            is_linked: true,
            sort: None,
            is_reversed: false,
            read_at: None,
            update: None,
            update_every_s: None,
            removed_names: Vec::new(),
            extra: Extra::new(),
        };

        let saved = list.as_saved(&[]);
        assert_eq!(
            saved
                .items
                .iter()
                .map(|item| item.uri.as_str())
                .collect::<Vec<_>>(),
            vec!["/base/two.mp4", "/base/three.mp4"],
            "an item nobody touched and no cell plays is not kept",
        );
        assert!(
            saved
                .items
                .iter()
                .filter(|item| !item.is_added)
                .all(|item| item.duration_ms.is_none()),
            "what changes from one reading to the next is dropped from what a \
             linked list keeps of its source's items (an item added by hand is \
             kept whole: nowhere else to read it from)",
        );
        assert_eq!(
            saved.items[0].duration_ms,
            Some(1000),
            "an item added by hand keeps everything it has",
        );

        // A cell playing an untouched item keeps it, so the cell can go on.
        let saved = list.as_saved(&["/base/one.mp4".to_owned()]);
        assert_eq!(saved.items[0].uri, "/base/one.mp4");
    }

    #[test]
    fn uri_keys_are_case_folded_on_macos() {
        // The macOS filesystem is case-insensitive, as upstream's uri_key knows.
        #[cfg(target_os = "macos")]
        assert_eq!(uri_key("/a/B.mp4"), uri_key("/a/b.mp4"));
        assert_eq!(uri_key("https://a/B"), "https://a/B");
    }

    /// The oracle manifest: the exact `Video.model_fields` and
    /// `PlaylistVideoDefaults.model_fields` upstream has.
    const ORACLE_MANIFEST: &str = include_str!("../../../../tests/fixtures/gpls/manifest.json");

    fn shape_probe(name: &str) -> Vec<String> {
        let manifest: Value = serde_json::from_str(ORACLE_MANIFEST).expect("manifest JSON");
        manifest["shape_probes"][name]
            .as_array()
            .unwrap_or_else(|| panic!("{name} is a shape probe"))
            .iter()
            .map(|field| field.as_str().expect("field names are strings").to_owned())
            .collect()
    }

    #[test]
    fn every_video_field_is_either_session_defaulted_or_explicitly_listed() {
        // Upstream's 71 fields, from the oracle. Each is either filled from a
        // `session_field("…")` default (the bridge table) or has a hardcoded
        // default this list names — so adding a field cannot silently skip the
        // defaults question (SPEC §6.4).
        const HARDCODED: &[&str] = &[
            "id",
            "uri",
            "title",
            "current_position",
            "loop_start",
            "loop_end",
            "sync_offset_ms",
            "dir_root",
            "list_id",
            "list_index",
            "read_as_list",
            "http_headers",
            "shift",
            "picture",
            "video_track_id",
            "audio_delay_ms",
            "audio_device",
            "external_audio",
            "subtitle_delay_ms",
            "external_subtitles",
            "audio_selection",
            "subtitle_selection",
            "audio_effects",
        ];

        let upstream = shape_probe("Video_fields");
        let mut ours: Vec<&str> = VIDEO_FIELD_SESSION_KEYS
            .iter()
            .map(|(field, _)| *field)
            .chain(HARDCODED.iter().copied())
            .collect();
        ours.sort_unstable();

        let mut expected: Vec<&str> = upstream.iter().map(String::as_str).collect();
        expected.sort_unstable();

        assert_eq!(
            ours, expected,
            "the codec covers every Video field exactly once",
        );

        for (field, key) in VIDEO_FIELD_SESSION_KEYS {
            assert!(
                Defaults::global().get(key).is_some(),
                "{field}'s default {key} is missing from the settings table",
            );
        }
    }

    #[test]
    fn the_video_defaults_bridge_table_covers_every_field() {
        let upstream = shape_probe("PlaylistVideoDefaults_fields");

        let mut ours: Vec<&str> = VIDEO_DEFAULT_ATTRS.iter().map(|(_, attr)| *attr).collect();
        ours.sort_unstable();

        let mut expected: Vec<&str> = upstream.iter().map(String::as_str).collect();
        expected.sort_unstable();

        assert_eq!(
            ours, expected,
            "every PlaylistVideoDefaults attribute maps to one setting key",
        );

        for (key, attr) in VIDEO_DEFAULT_ATTRS {
            assert!(
                Defaults::global().get(key).is_some(),
                "{attr}'s setting key {key} is missing from the settings table",
            );
        }
    }

    #[test]
    fn the_playlist_attrs_bridge_table_covers_every_setting() {
        // Upstream's PLAYLIST_ATTRS, from the oracle's own bindings map.
        const BINDINGS: &str =
            include_str!("../../../../tests/fixtures/parity/settings_bindings_maps.json");

        let bindings: Value = serde_json::from_str(BINDINGS).expect("bindings JSON");
        let upstream = bindings["PLAYLIST_ATTRS_key_to_playlist_attr"]
            .as_object()
            .expect("PLAYLIST_ATTRS is a map");

        for (key, attr) in upstream {
            let ours = PLAYLIST_ATTRS
                .iter()
                .find(|(our_key, _)| our_key == key)
                .unwrap_or_else(|| panic!("{key} is missing from PLAYLIST_ATTRS"));
            assert_eq!(
                ours.1,
                attr.as_str().unwrap(),
                "{key} maps to a different attr"
            );
        }
        assert_eq!(PLAYLIST_ATTRS.len(), upstream.len());
    }

    /// A video with every field at its upstream default, for focused tests.
    pub(crate) fn video_fixture() -> Video {
        let value = r##"{
            "uri": "/tmp/np-a.mp4",
            "color": "white",
            "end_action": "loop_file",
            "picture_time_sec": 5,
            "is_dir_recursive": false,
            "folder_kinds": "same",
            "list_end_action": "start_over",
            "list_fail_action": "play_next",
            "list_fail_wait_sec": 2,
            "is_start_random": false,
            "rate": 1.0,
            "cell_view_mode": "fill",
            "aspect_ratio": "",
            "is_muted": true,
            "playback_state": "playing",
            "scale": 1.0,
            "is_zoom_to_cursor": false,
            "picture_scaling": "smooth",
            "crop": [0, 0, 0, 0],
            "crop_ratio": "",
            "anchor": "center",
            "shift": [0, 0],
            "is_shift_past_edges": false,
            "volume": 1.0,
            "volume_max": 100,
            "transform": "none",
            "deinterlace": "auto",
            "deinterlace_mode": "auto",
            "stream_quality": "best",
            "quality_adapt_delay_sec": 15,
            "network_retry_mode": "times",
            "network_retry_times": 3,
            "auto_reload_timer_min": 0,
            "audio_selection": {"kind": "default"},
            "audio_channel_mode": "unset",
            "audio_delay_ms": 0,
            "audio_languages": "",
            "external_audio": [],
            "is_external_audio_autodiscover": false,
            "subtitle_selection": {"kind": "disabled"},
            "subtitle_delay_ms": 0,
            "subtitle_size": 100,
            "subtitle_margin": 0,
            "subtitle_color": "#ffffff",
            "subtitle_font": "",
            "subtitle_bold": false,
            "subtitle_outline": "normal",
            "subtitle_outline_color": "#000000",
            "subtitle_shadow": true,
            "subtitle_shadow_color": "#000000",
            "subtitle_background": false,
            "subtitle_background_color": "#000000",
            "subtitle_languages": "",
            "subtitle_encoding": "",
            "external_subtitles": [],
            "is_external_subtitle_autodiscover": false
        }"##;

        let mut value: Value = serde_json::from_str(value).expect("fixture JSON parses");

        // The remaining required fields with no default in the fixture.
        let object = value.as_object_mut().unwrap();
        object.insert("current_position".to_owned(), serde_json::json!(0));
        object.insert("sync_offset_ms".to_owned(), serde_json::json!(0));
        object.insert(
            "picture".to_owned(),
            serde_json::to_value(VideoPicture::default()).unwrap(),
        );
        object.insert(
            "audio_effects".to_owned(),
            serde_json::to_value(AudioEffects::default()).unwrap(),
        );

        serde_json::from_value(value).expect("the fixture video parses")
    }
}
