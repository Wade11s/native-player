//! `ViewPlaybackParams`: the nshm module the Parameters View & Playback tabs
//! call (P2.3, issue #18).
//!
//! Shape (the same as `AudioSubParams` and `GridEngine`): handles to
//! Rust-owned state in module scope, JSON in and JSON out, and an
//! `{ok:false, error}` answer rather than a thrown error across the bridge.
//! TSX owns the signals; this owns the parameters value, the validation, the
//! one `vf` chain and the exact command list.
//!
//! # What goes where (ADR `0014`)
//!
//! - **mpv** gets the `vf` chain (deinterlacing's entry, then the picture's
//!   adjust `lavfi`, then the turn, then the flip — upstream
//!   `player.py:1719-1735`, the order #11's
//!   [`FilterChain`](crate::geometry::filters::FilterChain) already has),
//!   `deinterlace`, and the playback/loop/end-action calls the session's own
//!   typed methods make.
//! - **The renderer** gets the `view` object (mode, shape, crop, crop ratio,
//!   anchor, shift, scale, zoom-to-cursor, transform, picture scaling) through
//!   the report's `view` field: placement is #11's and #4's, never an mpv
//!   option (ADR `0004`, ADR `0006`).
//! - **Neither** gets the list/folder rules: they are `.gpls` state that
//!   #9's navigation and #16's engine read.
//!
//! # Why the software path's filters
//!
//! NativePlayer renders through libmpv's software renderer into wgpu textures
//! (ADR `0006`), so the picture's adjustments and effects are the `vf`
//! `lavfi` chain, exactly as upstream's `_is_software` branch
//! (`player.py:692-728, 1520-1536, 1719-1722`). The GPU shader/property paths
//! are ported for parity ([`super::picture`]) but not sent.
//!
//! The `vf` chain is sent only when it changed: ten identical slider updates
//! emit nothing, one real change emits exactly one `vf set`.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use nsh_core::prelude::*;
use serde_json::{Map, Value, json};

use crate::engine::engine_handle;
use crate::geometry::filters::{FilterChain, turn_flip_for};
use crate::library::extensions::{SUPPORTED_AUDIO_EXT, SUPPORTED_IMAGE_EXT, SUPPORTED_VIDEO_EXT};
use crate::library::navigation::scan_kinds;
use crate::playlist::enums::{
    FolderKinds, ListEndAction, ListFailAction, PictureScaling, VideoAnchor, VideoCellViewMode,
    VideoDeinterlace, VideoDeinterlaceMode, VideoEndAction, VideoInitialState, VideoTransform,
};
use crate::playlist::model::{VideoCrop, VideoPicture, VideoShift};

use super::copy_groups::{self, GROUPS};
use super::crop;
use super::deinterlace;
use super::picture;
use super::playback;
use super::playback::SeekPrecision;
use super::state::ViewPlaybackState;
use super::view;

/// One cell's parameters and what the caller told us about the player and the
/// picture.
struct Entry {
    state: ViewPlaybackState,
    config: Config,
    /// The `vf` chain last sent, so an unchanged picture emits nothing.
    last_vf: Option<String>,
    /// The `deinterlace` property last sent.
    last_deinterlace: Option<String>,
}

/// What the shell knows about the session's media and this libmpv.
#[derive(Debug, Clone)]
struct Config {
    /// The frame's size in video pixels, when known.
    frame_size: Option<(i64, i64)>,
    /// The file's own orientation, when the track list says one.
    file_orientation: Option<VideoTransform>,
    /// The filters this libmpv has; `None` until probed (assume all, as
    /// upstream `_adjust_filter` does before `abilities.known()` answers).
    filters: Option<Vec<String>>,
    /// Whether mpv's own `auto` deinterlacer is offered.
    has_auto_deinterlace: bool,
    /// Whether the frame is interlaced (what `auto` goes by).
    is_interlaced: bool,
    /// Whether mpv's own deinterlacer is at work; `None` until mpv says.
    own_deinterlace_active: Option<bool>,
    /// The file's length in milliseconds, when known.
    length_ms: Option<i64>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            frame_size: None,
            file_orientation: None,
            filters: None,
            has_auto_deinterlace: false,
            is_interlaced: false,
            own_deinterlace_active: None,
            length_ms: None,
        }
    }
}

impl Config {
    /// The plain function pointer form the pure helpers take.
    fn filter_fn(&self) -> impl Fn(&[&str]) -> bool + '_ {
        move |names: &[&str]| match &self.filters {
            None => true,
            Some(filters) => names.iter().all(|name| filters.iter().any(|at| at == name)),
        }
    }
}

struct Entries {
    next: u64,
    by_handle: BTreeMap<String, Entry>,
}

fn entries() -> &'static Mutex<Entries> {
    static ENTRIES: OnceLock<Mutex<Entries>> = OnceLock::new();
    ENTRIES.get_or_init(|| {
        Mutex::new(Entries {
            next: 1,
            by_handle: BTreeMap::new(),
        })
    })
}

fn failure(message: impl Into<String>) -> String {
    json!({"ok": false, "error": message.into()}).to_string()
}

/// One mpv/session call the controller runs through `execute`.
#[derive(Debug, Clone, PartialEq)]
pub enum ViewCommand {
    /// `PlayerSession::set_av_property`.
    SetProperty {
        /// The mpv property name.
        name: String,
        /// The value, as mpv's CLI takes it.
        value: String,
    },
    /// `PlayerSession::run_av_command`.
    RunCommand(Vec<String>),
    /// `PlayerSession::set_rate`.
    Rate(f64),
    /// `PlayerSession::play` / `pause` / `stop`.
    Transport(&'static str),
    /// `PlayerSession::set_end_action`.
    EndAction(VideoEndAction),
    /// `PlayerSession::set_loop_range`.
    Loop {
        /// The loop's start, `None` for the video's own.
        start_ms: Option<i64>,
        /// The loop's end, `None` for the video's own.
        end_ms: Option<i64>,
    },
    /// `PlayerSession::clear_loop`.
    ClearLoop,
}

impl ViewCommand {
    /// The wire shape the bridge hands TSX and takes back.
    pub fn to_json(&self) -> Value {
        match self {
            Self::SetProperty { name, value } => {
                json!({"op": "set", "name": name, "value": value})
            }
            Self::RunCommand(args) => json!({"op": "command", "args": args}),
            Self::Rate(rate) => json!({"op": "rate", "rate": rate}),
            Self::Transport(what) => json!({"op": "transport", "what": what}),
            Self::EndAction(action) => json!({"op": "end_action", "value": action.as_str()}),
            Self::Loop { start_ms, end_ms } => {
                json!({"op": "loop", "startMs": start_ms, "endMs": end_ms})
            }
            Self::ClearLoop => json!({"op": "clear_loop"}),
        }
    }

    /// A short description for the diagnostics line.
    pub fn describe(&self) -> String {
        match self {
            Self::SetProperty { name, value } => format!("set {name} {value}"),
            Self::RunCommand(args) => args.join(" "),
            Self::Rate(rate) => format!("speed {rate}"),
            Self::Transport(what) => (*what).to_owned(),
            Self::EndAction(action) => format!("end {action}"),
            Self::Loop { start_ms, end_ms } => {
                format!("loop {} {}", loop_point(*start_ms), loop_point(*end_ms))
            }
            Self::ClearLoop => "loop off".to_owned(),
        }
    }

    /// Read one wire command back.
    pub fn from_json(value: &Value) -> Result<Self, String> {
        let object = value
            .as_object()
            .ok_or_else(|| "a command is not an object".to_owned())?;
        let op = object
            .get("op")
            .and_then(Value::as_str)
            .ok_or_else(|| "a command has no op".to_owned())?;
        match op {
            "set" => Ok(Self::SetProperty {
                name: string_field(object, "name")?,
                value: string_field(object, "value")?,
            }),
            "command" => {
                let args = object
                    .get("args")
                    .and_then(Value::as_array)
                    .ok_or_else(|| "a command has no args".to_owned())?
                    .iter()
                    .map(|arg| arg.as_str().unwrap_or_default().to_owned())
                    .collect();
                Ok(Self::RunCommand(args))
            }
            "rate" => {
                let rate = object
                    .get("rate")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| "a rate command has no rate".to_owned())?;
                Ok(Self::Rate(rate))
            }
            "transport" => match string_field(object, "what")?.as_str() {
                "play" => Ok(Self::Transport("play")),
                "pause" => Ok(Self::Transport("pause")),
                "stop" => Ok(Self::Transport("stop")),
                what => Err(format!("unknown transport: {what}")),
            },
            "end_action" => {
                let value = string_field(object, "value")?;
                let action = VideoEndAction::parse(&value)
                    .ok_or_else(|| format!("unknown end action: {value}"))?;
                Ok(Self::EndAction(action))
            }
            "loop" => Ok(Self::Loop {
                start_ms: object.get("startMs").and_then(Value::as_i64),
                end_ms: object.get("endMs").and_then(Value::as_i64),
            }),
            "clear_loop" => Ok(Self::ClearLoop),
            other => Err(format!("unknown command op: {other}")),
        }
    }
}

fn loop_point(ms: Option<i64>) -> String {
    match ms {
        Some(ms) => ms.to_string(),
        None => "-".to_owned(),
    }
}

fn string_field(object: &Map<String, Value>, key: &str) -> Result<String, String> {
    object
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("a command has no {key}"))
}

/// What one action answers: the new state, the calls, the renderer's view.
struct Report {
    commands: Vec<ViewCommand>,
    view: Option<Value>,
    note: Option<String>,
}

/// The `vf` chain the current state needs (ADR `0014`'s order).
fn chain_for(state: &ViewPlaybackState, config: &Config) -> String {
    let options = deinterlace::deinterlace_options(
        state.deinterlace.deinterlace,
        state.deinterlace.deinterlace_mode,
        state.deinterlace.has_auto,
        state.deinterlace.is_interlaced,
    );
    let has_filters = config.filter_fn();
    let adjust = picture::lavfi_filter(&state.picture, &has_filters);

    let chain = FilterChain {
        deinterlace: options.vf,
        adjust,
        ..FilterChain::default()
    }
    .with_turn_flip(turn_flip_for(config.file_orientation, Some(state.view.transform)));

    chain.to_vf()
}

/// Re-plan the `vf` chain and the `deinterlace` property after a change.
fn replan_filters(entry: &mut Entry, commands: &mut Vec<ViewCommand>) {
    let options = deinterlace::deinterlace_options(
        entry.state.deinterlace.deinterlace,
        entry.state.deinterlace.deinterlace_mode,
        entry.state.deinterlace.has_auto,
        entry.state.deinterlace.is_interlaced,
    );
    let deinterlace_value = options.deinterlace.to_owned();
    if entry.last_deinterlace.as_deref() != Some(deinterlace_value.as_str()) {
        entry.last_deinterlace = Some(deinterlace_value.clone());
        commands.push(ViewCommand::SetProperty {
            name: "deinterlace".to_owned(),
            value: deinterlace_value,
        });
    }

    let chain = chain_for(&entry.state, &entry.config);
    if entry.last_vf.as_deref() != Some(chain.as_str()) {
        entry.last_vf = Some(chain.clone());
        commands.push(ViewCommand::RunCommand(vec!["vf".to_owned(), "set".to_owned(), chain]));
    }
}

fn view_json(state: &ViewPlaybackState) -> Value {
    serde_json::to_value(&state.view).unwrap_or(Value::Null)
}

fn bool_field(object: &Map<String, Value>, key: &str) -> Result<bool, String> {
    object
        .get(key)
        .and_then(Value::as_bool)
        .ok_or_else(|| format!("{key} is not a boolean"))
}

fn number_field(object: &Map<String, Value>, key: &str) -> Result<f64, String> {
    object
        .get(key)
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("{key} is not a number"))
}

/// Parse an enum-valued action field, answering which one failed.
fn enum_field<T>(
    object: &Map<String, Value>,
    key: &str,
    parse: impl Fn(&str) -> Option<T>,
) -> Result<T, String> {
    let value = string_field(object, key)?;
    parse(&value).ok_or_else(|| format!("unknown {key}: {value}"))
}

/// Apply one picture-field change, clamped to its range.
fn set_picture_field(picture: &mut VideoPicture, field: &str, value: &Value) -> Result<(), String> {
    let number = |value: &Value| value.as_i64().or_else(|| value.as_f64().map(|n| n as i64));

    match field {
        "brightness" | "contrast" | "saturation" | "hue" | "gamma" => {
            let raw = number(value).ok_or_else(|| format!("{field} is not a number"))?;
            let clamped = picture::clamp_adjust(raw);
            match field {
                "brightness" => picture.brightness = clamped,
                "contrast" => picture.contrast = clamped,
                "saturation" => picture.saturation = clamped,
                _ if field == "hue" => picture.hue = clamped,
                _ => picture.gamma = clamped,
            }
        }
        "invert" | "grayscale" | "sepia" | "posterize" | "sharpen" | "grain" => {
            let on = value
                .as_bool()
                .ok_or_else(|| format!("{field} is not a boolean"))?;
            match field {
                "invert" => picture.invert = on,
                "grayscale" => picture.grayscale = on,
                "sepia" => picture.sepia = on,
                "posterize" => picture.posterize = on,
                "sharpen" => picture.sharpen = on,
                _ => picture.grain = on,
            }
        }
        "sepia_amount" => {
            picture.sepia_amount = picture::clamp_amount(
                number(value).ok_or_else(|| "sepia_amount is not a number".to_owned())?,
            );
        }
        "posterize_levels" => {
            picture.posterize_levels = picture::clamp_levels(
                number(value).ok_or_else(|| "posterize_levels is not a number".to_owned())?,
            );
        }
        "sharpen_amount" => {
            picture.sharpen_amount = picture::clamp_amount(
                number(value).ok_or_else(|| "sharpen_amount is not a number".to_owned())?,
            );
        }
        "grain_amount" => {
            picture.grain_amount = picture::clamp_amount(
                number(value).ok_or_else(|| "grain_amount is not a number".to_owned())?,
            );
        }
        other => return Err(format!("unknown picture field: {other}")),
    }

    Ok(())
}

/// The picture's own defaults, as the Reset buttons put them back (upstream
/// `PICTURE_CARDS`).
fn reset_picture_fields(picture: &mut VideoPicture, fields: &[&str]) {
    let defaults = VideoPicture::default();
    for field in fields {
        match *field {
            "brightness" => picture.brightness = defaults.brightness,
            "contrast" => picture.contrast = defaults.contrast,
            "saturation" => picture.saturation = defaults.saturation,
            "hue" => picture.hue = defaults.hue,
            "gamma" => picture.gamma = defaults.gamma,
            "invert" => picture.invert = defaults.invert,
            "grayscale" => picture.grayscale = defaults.grayscale,
            "sepia" => picture.sepia = defaults.sepia,
            "posterize" => picture.posterize = defaults.posterize,
            "sharpen" => picture.sharpen = defaults.sharpen,
            "grain" => picture.grain = defaults.grain,
            "sepia_amount" => picture.sepia_amount = defaults.sepia_amount,
            "posterize_levels" => picture.posterize_levels = defaults.posterize_levels,
            "sharpen_amount" => picture.sharpen_amount = defaults.sharpen_amount,
            _ => picture.grain_amount = defaults.grain_amount,
        }
    }
}

/// The loop state after a change, and whether it may be set at all: upstream
/// `set_loop` ignores a range that would end before it starts.
fn plan_loop(
    start_ms: Option<i64>,
    end_ms: Option<i64>,
    length_ms: Option<i64>,
) -> Option<ViewCommand> {
    let start = start_ms.map(|ms| playback::clamp_loop_time(ms, length_ms));
    let end = end_ms.map(|ms| playback::clamp_loop_time(ms, length_ms));
    if !playback::is_loop_range_valid(start, end) {
        return None;
    }
    if start.is_none() && end.is_none() {
        return Some(ViewCommand::ClearLoop);
    }
    Some(ViewCommand::Loop { start_ms: start, end_ms: end })
}

/// Apply one action to the entry, answering the report.
fn apply_action(
    entry: &mut Entry,
    action: &Value,
    now_ms: Option<i64>,
) -> Result<Report, String> {
    let object = action
        .as_object()
        .ok_or_else(|| "an action is not an object".to_owned())?;
    let kind = string_field(object, "type")?;
    let mut commands: Vec<ViewCommand> = Vec::new();
    let mut view_changed = false;
    let mut filters_changed = false;
    let mut note: Option<String> = None;

    match kind.as_str() {
        // -- view: placement only, the renderer's ---------------------------
        "setViewMode" => {
            entry.state.view.cell_view_mode =
                enum_field(object, "value", VideoCellViewMode::parse)?;
            view_changed = true;
        }
        "setAspectRatio" => {
            let value = string_field(object, "value")?;
            if !view::is_known_aspect_ratio(&value) {
                return Err(format!("not an aspect ratio: {value}"));
            }
            entry.state.view.aspect_ratio = value;
            view_changed = true;
        }
        "setPictureScaling" => {
            entry.state.view.picture_scaling =
                enum_field(object, "value", PictureScaling::parse)?;
            view_changed = true;
        }
        "setCropMargins" => {
            let margins = object
                .get("margins")
                .and_then(Value::as_array)
                .ok_or_else(|| "margins are not a list".to_owned())?;
            if margins.len() != 4 {
                return Err("crop margins are four values".to_owned());
            }
            let mut values = [0i64; 4];
            for (index, value) in margins.iter().enumerate() {
                values[index] = value
                    .as_i64()
                    .ok_or_else(|| "a crop margin is not a number".to_owned())?;
            }
            entry.state.view.crop =
                view::clamp_crop(entry.config.frame_size, VideoCrop(values));
            // cut by margins: no shape
            entry.state.view.crop_ratio.clear();
            view_changed = true;
        }
        "setCropRatio" => {
            let value = string_field(object, "value")?;
            if !view::is_known_crop_ratio(&value) {
                return Err(format!("not a crop ratio: {value}"));
            }
            entry.state.view.crop_ratio = value;
            // cut to a shape: the margins are the shape's, worked out at draw
            entry.state.view.crop = VideoCrop::default();
            view_changed = true;
        }
        "clearCrop" => {
            let (margins, ratio) = crop::cleared();
            entry.state.view.crop = margins;
            entry.state.view.crop_ratio = ratio;
            view_changed = true;
        }
        "setAnchor" => {
            entry.state.view.anchor = enum_field(object, "value", VideoAnchor::parse)?;
            view_changed = true;
        }
        "setShift" => {
            let x = object.get("x").and_then(Value::as_i64).unwrap_or(0);
            let y = object.get("y").and_then(Value::as_i64).unwrap_or(0);
            entry.state.view.shift = view::clamp_shift(VideoShift([x, y]));
            view_changed = true;
        }
        "stepShift" => {
            let dx = object.get("dx").and_then(Value::as_i64).unwrap_or(0);
            let dy = object.get("dy").and_then(Value::as_i64).unwrap_or(0);
            entry.state.view.shift = view::clamp_shift(VideoShift([
                entry.state.view.shift.0[0] + dx,
                entry.state.view.shift.0[1] + dy,
            ]));
            view_changed = true;
        }
        "setShiftPastEdges" => {
            entry.state.view.is_shift_past_edges = bool_field(object, "value")?;
            view_changed = true;
        }
        "setScale" => {
            entry.state.view.scale = number_field(object, "value")?
                .clamp(playback::MIN_SCALE, playback::MAX_SCALE);
            view_changed = true;
        }
        "stepZoom" => {
            let direction = object.get("direction").and_then(Value::as_i64).unwrap_or(0);
            entry.state.view.scale = playback::zoom_stepped(
                entry.state.view.scale,
                direction,
                entry.state.settings.zoom_step,
                entry.state.settings.zoom_proportional,
            );
            view_changed = true;
        }
        "setZoomToCursor" => {
            entry.state.view.is_zoom_to_cursor = bool_field(object, "value")?;
            view_changed = true;
        }
        "setTransform" => {
            entry.state.view.transform = enum_field(object, "value", VideoTransform::parse)?;
            view_changed = true;
            filters_changed = true;
        }
        "turn" => {
            let turn = object.get("turn").and_then(Value::as_i64).unwrap_or(0);
            entry.state.view.transform = view::turned(entry.state.view.transform, turn);
            view_changed = true;
            filters_changed = true;
        }
        "flip" => {
            let flip = string_field(object, "flip")?;
            entry.state.view.transform = view::flipped(entry.state.view.transform, &flip);
            view_changed = true;
            filters_changed = true;
        }
        "resetView" => {
            let defaults = view::default_view();
            entry.state.view.cell_view_mode = defaults.cell_view_mode;
            entry.state.view.aspect_ratio = defaults.aspect_ratio;
            entry.state.view.transform = defaults.transform;
            entry.state.view.crop = defaults.crop;
            entry.state.view.crop_ratio = defaults.crop_ratio;
            view_changed = true;
            filters_changed = true;
        }
        "resetZoom" => {
            let defaults = view::default_view();
            entry.state.view.scale = defaults.scale;
            entry.state.view.anchor = defaults.anchor;
            entry.state.view.shift = defaults.shift;
            entry.state.view.is_shift_past_edges = defaults.is_shift_past_edges;
            entry.state.view.is_zoom_to_cursor = defaults.is_zoom_to_cursor;
            view_changed = true;
        }

        // -- picture -------------------------------------------------------
        "setPictureField" => {
            let field = string_field(object, "field")?;
            let value = object
                .get("value")
                .ok_or_else(|| "a picture change has no value".to_owned())?;
            set_picture_field(&mut entry.state.picture, &field, value)?;
            filters_changed = true;
        }
        "resetPicture" => {
            reset_picture_fields(&mut entry.state.picture, &picture::ADJUST_FIELDS);
            let effects: Vec<&str> = picture::EFFECT_FIELDS
                .iter()
                .copied()
                .chain([
                    "sepia_amount",
                    "posterize_levels",
                    "sharpen_amount",
                    "grain_amount",
                ])
                .collect();
            reset_picture_fields(&mut entry.state.picture, &effects);
            filters_changed = true;
        }
        "resetAdjust" => {
            reset_picture_fields(&mut entry.state.picture, &picture::ADJUST_FIELDS);
            filters_changed = true;
        }

        // -- deinterlacing -------------------------------------------------
        "setDeinterlace" => {
            if let Some(value) = object.get("deinterlace") {
                let text = value
                    .as_str()
                    .ok_or_else(|| "deinterlace is not a string".to_owned())?;
                entry.state.deinterlace.deinterlace = VideoDeinterlace::parse(text)
                    .ok_or_else(|| format!("unknown deinterlace: {text}"))?;
            }
            if let Some(value) = object.get("mode") {
                let text = value
                    .as_str()
                    .ok_or_else(|| "mode is not a string".to_owned())?;
                entry.state.deinterlace.deinterlace_mode = VideoDeinterlaceMode::parse(text)
                    .ok_or_else(|| format!("unknown deinterlace mode: {text}"))?;
            }
            filters_changed = true;
        }

        // -- playback ------------------------------------------------------
        "setRate" => {
            let rate = playback::clamp_rate(number_field(object, "value")?);
            entry.state.playback.rate = rate;
            commands.push(ViewCommand::Rate(rate));
        }
        "setPlaybackState" => {
            let value = enum_field(object, "value", VideoInitialState::parse)?;
            entry.state.playback.playback_state = value;
            commands.push(ViewCommand::Transport(match value {
                VideoInitialState::Playing => "play",
                VideoInitialState::Paused => "pause",
                VideoInitialState::Stopped => "stop",
            }));
        }
        "setEndAction" => {
            let value = enum_field(object, "value", VideoEndAction::parse)?;
            entry.state.playback.end_action = value;
            commands.push(ViewCommand::EndAction(value));
        }
        "setLoopEnabled" => {
            let on = bool_field(object, "value")?;
            let (start, end) = if on {
                (entry.state.playback.loop_start.or(Some(0)), entry.state.playback.loop_end)
            } else {
                (None, None)
            };
            match plan_loop(start, end, entry.config.length_ms) {
                Some(command) => {
                    // Only a valid range is committed: a switch that could not
                    // be honoured must not leave the state saying it was.
                    entry.state.playback.loop_start = match &command {
                        ViewCommand::Loop { start_ms, .. } => *start_ms,
                        _ => None,
                    };
                    entry.state.playback.loop_end = match &command {
                        ViewCommand::Loop { end_ms, .. } => *end_ms,
                        _ => None,
                    };
                    commands.push(command);
                }
                None => note = Some("the loop would end before it starts".to_owned()),
            }
        }
        "setLoopPoint" => {
            let which = string_field(object, "which")?;
            let ms = object
                .get("ms")
                .and_then(Value::as_i64)
                .ok_or_else(|| "a loop point has no ms".to_owned())?;
            let (start, end) = match which.as_str() {
                "start" => (Some(ms), entry.state.playback.loop_end),
                "end" => (entry.state.playback.loop_start, Some(ms)),
                other => return Err(format!("unknown loop point: {other}")),
            };
            match plan_loop(start, end, entry.config.length_ms) {
                Some(command) => {
                    entry.state.playback.loop_start = start.map(|value| {
                        playback::clamp_loop_time(value, entry.config.length_ms)
                    });
                    entry.state.playback.loop_end =
                        end.map(|value| playback::clamp_loop_time(value, entry.config.length_ms));
                    commands.push(command);
                }
                None => note = Some("the loop would end before it starts".to_owned()),
            }
        }
        "setLoopNow" => {
            let which = string_field(object, "which")?;
            let position = now_ms
                .or_else(|| object.get("positionMs").and_then(Value::as_i64))
                .ok_or_else(|| "the current position is unknown".to_owned())?;
            let (start, end) = match which.as_str() {
                "start" => (Some(position), entry.state.playback.loop_end),
                "end" => (entry.state.playback.loop_start, Some(position)),
                other => return Err(format!("unknown loop point: {other}")),
            };
            match plan_loop(start, end, entry.config.length_ms) {
                Some(command) => {
                    entry.state.playback.loop_start = start.map(|value| {
                        playback::clamp_loop_time(value, entry.config.length_ms)
                    });
                    entry.state.playback.loop_end =
                        end.map(|value| playback::clamp_loop_time(value, entry.config.length_ms));
                    commands.push(command);
                }
                None => note = Some("the loop would end before it starts".to_owned()),
            }
        }
        "clearLoop" => {
            entry.state.playback.loop_start = None;
            entry.state.playback.loop_end = None;
            commands.push(ViewCommand::ClearLoop);
        }
        "setStartRandom" => {
            entry.state.playback.is_start_random = bool_field(object, "value")?;
        }
        "setDirRecursive" => {
            entry.state.playback.is_dir_recursive = bool_field(object, "value")?;
        }
        "setFolderKinds" => {
            entry.state.playback.folder_kinds = enum_field(object, "value", FolderKinds::parse)?;
        }
        "setListEndAction" => {
            entry.state.playback.list_end_action =
                enum_field(object, "value", ListEndAction::parse)?;
        }
        "setListFailAction" => {
            entry.state.playback.list_fail_action =
                enum_field(object, "value", ListFailAction::parse)?;
        }
        "setListFailWait" => {
            entry.state.playback.list_fail_wait_sec =
                playback::clamp_list_fail_wait(number_field(object, "value")? as i64);
        }

        // -- settings ------------------------------------------------------
        "setSeekPrecision" => {
            entry.state.settings.seek_precision =
                enum_field(object, "value", SeekPrecision::parse)?;
        }
        "setZoomStep" => {
            entry.state.settings.zoom_step = number_field(object, "value")?.clamp(1.0, 100.0);
        }
        "setZoomProportional" => {
            entry.state.settings.zoom_proportional = bool_field(object, "value")?;
        }

        other => return Err(format!("unknown action: {other}")),
    }

    entry.state.normalize();
    if filters_changed {
        replan_filters(entry, &mut commands);
    }

    Ok(Report {
        commands,
        view: if view_changed { Some(view_json(&entry.state)) } else { None },
        note,
    })
}

/// The state plus what this libmpv cannot do, as one JSON object.
fn state_json(entry: &Entry) -> Value {
    let mut value = entry.state.to_json();
    let has_filters = entry.config.filter_fn();
    let unavailable_modes = deinterlace::unavailable_modes(if entry.config.filters.is_none() {
        None
    } else {
        Some(&has_filters as &dyn Fn(&[&str]) -> bool)
    });
    let unavailable_picture = picture::unavailable_fields(&has_filters);
    let options = deinterlace::deinterlace_options(
        entry.state.deinterlace.deinterlace,
        entry.state.deinterlace.deinterlace_mode,
        entry.state.deinterlace.has_auto,
        entry.state.deinterlace.is_interlaced,
    );
    let field_pictures = deinterlace::makes_field_pictures(&options, entry.state.deinterlace.own_active);

    if let Some(object) = value.as_object_mut() {
        object.insert(
            "unavailable".to_owned(),
            json!({
                "deinterlace_modes": unavailable_modes.iter().map(|mode| mode.as_str()).collect::<Vec<_>>(),
                "picture_fields": unavailable_picture,
            }),
        );
        object.insert(
            "deinterlace_options".to_owned(),
            json!({
                "deinterlace": options.deinterlace,
                "vf": options.vf,
                "makes_field_pictures": field_pictures,
            }),
        );
        object.insert("vf_chain".to_owned(), json!(chain_for(&entry.state, &entry.config)));
        object.insert(
            "is_loop_enabled".to_owned(),
            json!(entry.state.playback.loop_start.is_some() || entry.state.playback.loop_end.is_some()),
        );
    }

    value
}

/// The catalogue the tabs render: constants, presets, enum labels and the
/// folder kinds' extension sets.
fn catalog() -> Value {
    let names = |pairs: Vec<(&str, &str)>| {
        pairs
            .into_iter()
            .map(|(value, label)| json!({"value": value, "label": label}))
            .collect::<Vec<_>>()
    };

    let folder_kinds = FolderKinds::ALL
        .iter()
        .map(|kind| {
            let extensions: Vec<&str> = scan_kinds(*kind)
                .iter()
                .flat_map(|media| match media {
                    crate::library::extensions::MediaKind::Video => SUPPORTED_VIDEO_EXT,
                    crate::library::extensions::MediaKind::Audio => SUPPORTED_AUDIO_EXT,
                    crate::library::extensions::MediaKind::Picture => SUPPORTED_IMAGE_EXT,
                })
                .copied()
                .collect();
            json!({
                "value": kind.as_str(),
                "label": folder_kind_label(*kind),
                "extensions": extensions,
            })
        })
        .collect::<Vec<_>>();

    json!({
        "constants": {
            "min_rate": playback::MIN_RATE,
            "max_rate": playback::MAX_RATE,
            "min_scale": playback::MIN_SCALE,
            "max_scale": playback::MAX_SCALE,
            "shift_step": playback::SHIFT_STEP,
            "max_list_fail_wait_sec": playback::MAX_LIST_FAIL_WAIT_SEC,
            "own_aspect_ratio": crate::playlist::model::bounds::OWN_ASPECT_RATIO,
            "no_crop_ratio": crate::playlist::model::bounds::NO_CROP_RATIO,
        },
        "aspect_presets": playback::ASPECT_RATIO_PRESETS,
        "crop_presets": playback::CROP_RATIO_PRESETS,
        "rate_presets": playback::RATE_PRESETS,
        "view_modes": names(vec![("fit", "Fit"), ("fill", "Fill"), ("stretch", "Stretch")]),
        "anchors": names(vec![
            ("center", "Center"), ("top", "Top"), ("bottom", "Bottom"), ("left", "Left"),
            ("right", "Right"), ("top_left", "Top Left"), ("top_right", "Top Right"),
            ("bottom_left", "Bottom Left"), ("bottom_right", "Bottom Right"),
        ]),
        "transforms": names(vec![
            ("rotate_90", "Rotate 90"), ("rotate_180", "Rotate 180"),
            ("rotate_270", "Rotate 270"), ("hflip", "Flip Horizontally"),
            ("vflip", "Flip Vertically"), ("transpose", "Transpose"),
            ("antitranspose", "Anti-transpose"), ("none", "No Transform"),
        ]),
        "picture_scalings": names(vec![("smooth", "Smooth"), ("pixelated", "Pixelated")]),
        "end_actions": names(vec![
            ("loop_file", "Loop this file"), ("next_file", "Play next file"),
            ("previous_file", "Play previous file"), ("shuffle_file", "Play random file"),
            ("pause", "Pause at start"), ("stop", "Stop"), ("close", "Close"),
        ]),
        "list_end_actions": names(vec![
            ("start_over", "Start over"), ("pause", "Pause at start"),
            ("stop", "Stop"), ("close", "Close"),
        ]),
        "list_fail_actions": names(vec![("show_error", "Show error"), ("play_next", "Play next")]),
        "initial_states": names(vec![
            ("playing", "Playing"), ("paused", "Paused"), ("stopped", "Stopped"),
        ]),
        "deinterlace_states": names(vec![
            ("auto", "Automatic"), ("on", "On"), ("off", "Off"),
        ]),
        "deinterlace_modes": names(vec![
            ("auto", "Automatic"), ("discard", "Discard"), ("blend", "Blend"),
            ("mean", "Mean"), ("bob", "Bob"), ("linear", "Linear"), ("x", "X"),
            ("yadif", "Yadif"), ("yadif2x", "Yadif 2x"), ("phosphor", "Phosphor"),
            ("ivtc", "IVTC"),
        ]),
        "seek_precisions": names(vec![
            ("exact", "Exact"), ("exact_marks", "Exact for bookmarks and chapters"),
            ("fast", "Fast"),
        ]),
        "folder_kinds": folder_kinds,
        "copy_groups": GROUPS
            .iter()
            .map(|group| json!({
                "key": group,
                "label": copy_group_label(group),
                "default": copy_groups::default_groups().contains(group),
                "fields": copy_groups::fields_for(group).unwrap_or(&[]),
            }))
            .collect::<Vec<_>>(),
        "picture_fields": picture_field_catalog(),
        "picture_property_names": [
            "is_adjusted", "has_effects", "is_changed", "saturation_shown",
            "is_adjust_shown", "contrast_factor", "brightness_shift", "gamma_power",
            "hue_turn", "saturation_factor", "sharpen_strength",
        ],
        "deinterlace_mode_filters": deinterlace::MODE_FILTERS
            .iter()
            .map(|(mode, chain)| (mode.as_str().to_owned(), json!(chain)))
            .collect::<Map<String, Value>>(),
    })
}

/// The English names of the copy groups (upstream `copy_group_names`).
fn copy_group_label(group: &str) -> &'static str {
    match group {
        "adjust" => "Adjustments",
        "effects" => "Effects",
        "view_mode" => "View mode",
        "aspect" => "Aspect ratio",
        "turn" => "Rotation and flips",
        "crop" => "Crop",
        "zoom" => "Zoom",
        "deinterlace" => "Deinterlace",
        "speed" => "Speed",
        "finished" => "When finished",
        "random_start" => "Random start",
        _ => "List",
    }
}

/// The folder kinds' names (upstream `choices.folder_kinds`).
fn folder_kind_label(kind: FolderKinds) -> &'static str {
    match kind {
        FolderKinds::Same => "Same kind",
        FolderKinds::Videos => "Videos",
        FolderKinds::Music => "Music",
        FolderKinds::Pictures => "Pictures",
        FolderKinds::VideosMusic => "Videos and music",
        FolderKinds::VideosPictures => "Videos and pictures",
        FolderKinds::MusicPictures => "Music and pictures",
        FolderKinds::Everything => "Everything",
    }
}

/// The picture sliders' fields, labels and bounds (upstream
/// `video_block_picture.picture_field_name` + the model's `Field` bounds).
fn picture_field_catalog() -> Vec<Value> {
    let defaults = VideoPicture::default();
    let mut rows: Vec<Value> = Vec::new();
    let mut push = |field: &str, label: &str, kind: &str, min: i64, max: i64, default: Value| {
        rows.push(json!({
            "field": field, "label": label, "kind": kind,
            "min": min, "max": max, "default": default,
        }));
    };

    for (field, label) in [
        ("brightness", "Brightness"),
        ("contrast", "Contrast"),
        ("saturation", "Saturation"),
        ("hue", "Hue"),
        ("gamma", "Gamma"),
    ] {
        let default = match field {
            "brightness" => defaults.brightness,
            "contrast" => defaults.contrast,
            "saturation" => defaults.saturation,
            "hue" => defaults.hue,
            _ => defaults.gamma,
        };
        push(field, label, "adjust", picture::PICTURE_MIN, picture::PICTURE_MAX, json!(default));
    }
    for (field, label) in [
        ("invert", "Invert"),
        ("grayscale", "Grayscale"),
        ("sepia", "Sepia"),
        ("posterize", "Posterize"),
        ("sharpen", "Sharpen"),
        ("grain", "Grain"),
    ] {
        push(field, label, "effect", 0, 1, json!(false));
    }
    push("sepia_amount", "Sepia strength", "amount", picture::AMOUNT_MIN, picture::AMOUNT_MAX, json!(defaults.sepia_amount));
    push("posterize_levels", "Posterize levels", "amount", picture::LEVELS_MIN, picture::LEVELS_MAX, json!(defaults.posterize_levels));
    push("sharpen_amount", "Sharpen strength", "amount", picture::AMOUNT_MIN, picture::AMOUNT_MAX, json!(defaults.sharpen_amount));
    push("grain_amount", "Grain strength", "amount", picture::AMOUNT_MIN, picture::AMOUNT_MAX, json!(defaults.grain_amount));

    rows
}

/// The View & Playback parameters module.
#[module]
pub struct ViewPlaybackParams;

#[module]
impl ViewPlaybackParams {
    /// Create a cell's parameters from a `.gpls` `Video` object or the wire
    /// state, and return the handle.
    pub fn create(params_json: String) -> String {
        let state = match serde_json::from_str::<Value>(&params_json) {
            Ok(Value::Object(fields)) => ViewPlaybackState::from_fields(&Value::Object(fields)),
            _ => ViewPlaybackState::default(),
        };
        let mut guard = entries().lock().unwrap_or_else(|error| error.into_inner());
        let handle = format!("vp-{}", guard.next);
        guard.next += 1;
        guard.by_handle.insert(
            handle.clone(),
            Entry {
                state,
                config: Config::default(),
                last_vf: None,
                last_deinterlace: None,
            },
        );
        handle
    }

    /// Drop a cell's parameters (its cell closed).
    pub fn destroy(handle: String) {
        let mut guard = entries().lock().unwrap_or_else(|error| error.into_inner());
        guard.by_handle.remove(&handle);
    }

    /// The parameters as JSON, with what this libmpv cannot do.
    pub fn state(handle: String) -> String {
        let guard = entries().lock().unwrap_or_else(|error| error.into_inner());
        match guard.by_handle.get(&handle) {
            Some(entry) => state_json(entry).to_string(),
            None => failure("unknown parameters handle"),
        }
    }

    /// One UI change: `{ok, state, commands, view?, note?}`.
    pub fn action(handle: String, action_json: String) -> String {
        let action: Value = match serde_json::from_str(&action_json) {
            Ok(action) => action,
            Err(error) => return failure(format!("an action is not JSON: {error}")),
        };
        let mut guard = entries().lock().unwrap_or_else(|error| error.into_inner());
        let Some(entry) = guard.by_handle.get_mut(&handle) else {
            return failure("unknown parameters handle");
        };
        match apply_action(entry, &action, None) {
            Ok(report) => {
                let state = state_json(entry);
                json!({
                    "ok": true,
                    "state": state,
                    "commands": report.commands.iter().map(ViewCommand::to_json).collect::<Vec<_>>(),
                    "view": report.view,
                    "note": report.note,
                })
                .to_string()
            }
            Err(error) => failure(error),
        }
    }

    /// Tell the planner what the player and the picture can do and are.
    pub fn configure(handle: String, config_json: String) -> String {
        let config: Value = match serde_json::from_str(&config_json) {
            Ok(config) => config,
            Err(error) => return failure(format!("the config is not JSON: {error}")),
        };
        let mut guard = entries().lock().unwrap_or_else(|error| error.into_inner());
        let Some(entry) = guard.by_handle.get_mut(&handle) else {
            return failure("unknown parameters handle");
        };

        let object = config.as_object().cloned().unwrap_or_default();
        let mut next = entry.config.clone();
        if let Some(size) = object.get("frame_size").and_then(Value::as_array) {
            if size.len() == 2 {
                if let (Some(width), Some(height)) = (size[0].as_i64(), size[1].as_i64()) {
                    next.frame_size = Some((width, height));
                }
            }
        }
        if let Some(orientation) = object.get("file_orientation") {
            next.file_orientation =
                orientation.as_str().and_then(VideoTransform::parse);
        }
        if let Some(filters) = object.get("has_filters") {
            next.filters = filters.as_array().map(|filters| {
                filters
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            });
        }
        if let Some(value) = object.get("has_auto_deinterlace").and_then(Value::as_bool) {
            next.has_auto_deinterlace = value;
        }
        if let Some(value) = object.get("is_interlaced").and_then(Value::as_bool) {
            next.is_interlaced = value;
        }
        if let Some(value) = object.get("length_ms").and_then(Value::as_i64) {
            next.length_ms = Some(value);
        }
        if let Some(value) = object.get("own_deinterlace_active") {
            next.own_deinterlace_active = value.as_bool();
        }
        entry.config = next;

        entry.state.deinterlace.has_auto = entry.config.has_auto_deinterlace;
        entry.state.deinterlace.is_interlaced = entry.config.is_interlaced;
        entry.state.deinterlace.own_active = entry.config.own_deinterlace_active;
        entry.state.normalize();

        // A probe can invalidate a mode: re-plan, and say which are gone.
        let mut commands: Vec<ViewCommand> = Vec::new();
        replan_filters(entry, &mut commands);

        json!({
            "ok": true,
            "state": state_json(entry),
            "commands": commands.iter().map(ViewCommand::to_json).collect::<Vec<_>>(),
            "view": Value::Null,
        })
        .to_string()
    }

    /// Run the planner's calls through the real `PlayerSession`s.
    pub fn execute(session_id: String, commands_json: String) -> String {
        let commands: Vec<Value> = match serde_json::from_str(&commands_json) {
            Ok(commands) => commands,
            Err(error) => return failure(format!("commands are not JSON: {error}")),
        };
        let parsed: Result<Vec<ViewCommand>, String> = commands
            .iter()
            .map(ViewCommand::from_json)
            .collect();
        let parsed = match parsed {
            Ok(parsed) => parsed,
            Err(error) => return failure(error),
        };
        let session = match engine_handle().session(&session_id) {
            Ok(session) => session,
            Err(_) => return failure("unknown session"),
        };
        match super::session::apply_to_session(&session, &parsed) {
            Ok(ran) => json!({"ok": true, "executed": ran}).to_string(),
            Err(error) => failure(error),
        }
    }

    /// The fixed lists the tabs render.
    pub fn catalog() -> String {
        catalog().to_string()
    }

    /// Copy the chosen groups' values from a cell's state.
    pub fn copy_state(handle: String, groups_json: String) -> String {
        let groups: Vec<String> = match serde_json::from_str(&groups_json) {
            Ok(groups) => groups,
            Err(error) => return failure(format!("groups are not JSON: {error}")),
        };
        let guard = entries().lock().unwrap_or_else(|error| error.into_inner());
        match guard.by_handle.get(&handle) {
            Some(entry) => {
                json!({"ok": true, "payload": copy_groups::copy_payload(&entry.state, &groups)})
                    .to_string()
            }
            None => failure("unknown parameters handle"),
        }
    }

    /// Paste a copied payload into a cell's state, only for the chosen groups.
    pub fn paste_state(handle: String, payload_json: String, groups_json: String) -> String {
        let payload: Value = match serde_json::from_str(&payload_json) {
            Ok(payload) => payload,
            Err(error) => return failure(format!("the payload is not JSON: {error}")),
        };
        let groups: Vec<String> = match serde_json::from_str(&groups_json) {
            Ok(groups) => groups,
            Err(error) => return failure(format!("groups are not JSON: {error}")),
        };
        let mut guard = entries().lock().unwrap_or_else(|error| error.into_inner());
        let Some(entry) = guard.by_handle.get_mut(&handle) else {
            return failure("unknown parameters handle");
        };
        match copy_groups::paste_payload(&mut entry.state, &payload, &groups) {
            Ok(changed) => {
                let mut commands: Vec<ViewCommand> = Vec::new();
                if changed.iter().any(|field| {
                    matches!(
                        copy_groups::section_of(field),
                        Some("picture" | "deinterlace")
                    ) || field == "transform"
                }) {
                    replan_filters(entry, &mut commands);
                }
                // The playback groups that a session holds are sent too, as
                // upstream's `put_play` applies them (`set_rate`,
                // `set_end_action`).
                if changed.iter().any(|field| field == "rate") {
                    commands.push(ViewCommand::Rate(entry.state.playback.rate));
                }
                if changed.iter().any(|field| field == "end_action") {
                    commands.push(ViewCommand::EndAction(entry.state.playback.end_action));
                }
                let view = if changed.iter().any(|field| {
                    crate::view_playback::copy_groups::section_of(field) == Some("view")
                }) {
                    Some(view_json(&entry.state))
                } else {
                    None
                };
                let state = state_json(entry);
                json!({
                    "ok": true,
                    "state": state,
                    "changed": changed,
                    "commands": commands.iter().map(ViewCommand::to_json).collect::<Vec<_>>(),
                    "view": view,
                })
                .to_string()
            }
            Err(error) => failure(error),
        }
    }

    /// The zoom ladder, for the preview line: one press in or out.
    pub fn zoom_stepped(scale: f64, direction: i64, percent: f64, proportional: bool) -> f64 {
        playback::zoom_stepped(scale, direction, percent, proportional)
    }

    /// A seek step in milliseconds, to its label (`5s`, `1m 30s`).
    pub fn seek_text(step_ms: i64) -> String {
        playback::seek_step_txt(step_ms)
    }

    /// A seek step stored in settings seconds, to milliseconds.
    pub fn seek_step_ms(seconds: f64) -> i64 {
        playback::seek_step_ms(seconds)
    }

    /// Where a Go to text sends the video: `["percent", f]`, `["time", ms]`
    /// or `null`.
    pub fn go_to(text: String) -> String {
        match playback::go_to_of(&text) {
            Some(go_to) => go_to.to_json().to_string(),
            None => "null".to_owned(),
        }
    }

    /// A loop time as its box shows it (`1:05.5`, `""` for the video's own).
    pub fn loop_text(time_ms_json: String) -> String {
        let time_ms: Option<i64> = serde_json::from_str(&time_ms_json).unwrap_or(None);
        playback::loop_time_txt(time_ms)
    }

    /// A typed time in milliseconds, or `null`.
    pub fn parse_time(text: String) -> String {
        match playback::parse_time_txt(&text) {
            Some(ms) => json!(ms).to_string(),
            None => "null".to_owned(),
        }
    }

    /// The margins the Crop Ratio dialog would show for a ratio, in frame
    /// pixels per side: `{crop: [l, t, r, b], crop_ratio}`.
    pub fn crop_margins(
        ratio: String,
        frame_width: i64,
        frame_height: i64,
        transform: String,
    ) -> String {
        let transform = VideoTransform::parse(&transform);
        let result = crop::margins_for_ratio(
            Some((frame_width, frame_height)),
            transform.unwrap_or(VideoTransform::None),
            &ratio,
        );
        json!({
            "crop": result.crop.0,
            "crop_ratio": result.crop_ratio,
        })
        .to_string()
    }

    /// A picture slider's label (upstream `picture_field_name`).
    pub fn picture_label(field: String) -> String {
        picture_label_of(&field).to_owned()
    }

    /// A value with its sign, as the picture rows read it (upstream `signed`).
    pub fn signed(value: i64) -> String {
        if value == 0 {
            "0".to_owned()
        } else {
            format!("{value:+}")
        }
    }
}

/// The English name of a picture field (upstream `picture_field_name`).
fn picture_label_of(field: &str) -> &'static str {
    match field {
        "brightness" => "Brightness",
        "contrast" => "Contrast",
        "saturation" => "Saturation",
        "hue" => "Hue",
        "gamma" => "Gamma",
        "invert" => "Invert",
        "grayscale" => "Grayscale",
        "sepia" => "Sepia",
        "posterize" => "Posterize",
        "sharpen" => "Sharpen",
        "grain" => "Grain",
        "sepia_amount" => "Sepia strength",
        "posterize_levels" => "Posterize levels",
        "sharpen_amount" => "Sharpen strength",
        "grain_amount" => "Grain strength",
        _ => "Picture",
    }
}
