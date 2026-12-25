//! The Audio & Subtitles parameters model (P2.2, issue #17).
//!
//! One structured value per cell, built from the `.gpls` `Video` model and
//! patched back into it, so every control's state lives in exactly one place
//! (SPEC §5.4) and every setting survives a save/reload. The pure model never
//! touches libmpv: [`super::filters`], [`super::subtitles`],
//! [`super::tracks`] and [`super::session_params`] turn it into the commands
//! the engine sends.
//!
//! Field names, ranges and defaults are upstream's: the `Video` model already
//! stores `audio_selection`, `audio_effects`, `subtitle_*` and the external
//! path lists exactly as GridPlayer writes them (`src/playlist/model.rs`), so
//! this type carries them rather than redefining the file format.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::playlist::enums::{AudioChannelMode, Levelling, SubtitleOutline};
use crate::playlist::{AudioEffects, AudioSelection, SubtitleSelection, Video};

/// `MIN_AUDIO_DELAY_MS` (upstream `params/static.py:39`).
pub const MIN_AUDIO_DELAY_MS: i64 = -60_000;
/// `MAX_AUDIO_DELAY_MS` (upstream `params/static.py:40`).
pub const MAX_AUDIO_DELAY_MS: i64 = 60_000;
/// `AUDIO_DELAY_STEP_MS` (upstream `params/static.py:45`): the spin box's step
/// and the menu's delay shortcut.
pub const AUDIO_DELAY_STEP_MS: i64 = 50;
/// `MIN_SUBTITLE_DELAY_MS` (upstream `params/static.py:51`).
pub const MIN_SUBTITLE_DELAY_MS: i64 = -300_000;
/// `MAX_SUBTITLE_DELAY_MS` (upstream `params/static.py:52`).
pub const MAX_SUBTITLE_DELAY_MS: i64 = 300_000;
/// `SUBTITLE_DELAY_STEP_MS` (upstream `params/static.py:53`): the spin box's
/// step and the menu's shortcut. The tab also offers ±500 ms quick steps (the
/// issue's wording), both applied through the same clamped setter.
pub const SUBTITLE_DELAY_STEP_MS: i64 = 100;

/// Subtitle size bounds (`models/subtitle_style.py:20-23`).
pub const SUBTITLE_SIZE_MIN: i64 = 10;
/// Subtitle size bounds.
pub const SUBTITLE_SIZE_MAX: i64 = 500;
/// Subtitle raise bounds.
pub const SUBTITLE_MARGIN_MIN: i64 = 0;
/// Subtitle raise bounds.
pub const SUBTITLE_MARGIN_MAX: i64 = 500;

/// A subtitle style, field for field upstream's `SubtitleStyle`
/// (`models/subtitle_style.py:37-58`). The `.gpls` model flattens it into
/// `Video.subtitle_*`, which is why this is a value type here, not a second
/// file type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubtitleStyle {
    /// Percent of the usual text size, 10..=500.
    pub size: i64,
    /// Raised from the bottom, in the picture's pixels, 0..=500.
    pub margin: i64,
    /// `#rrggbb`.
    pub color: String,
    /// A font family, `""` for the player's own.
    pub font: String,
    /// Bold text.
    pub bold: bool,
    /// How the text is outlined.
    pub outline: SubtitleOutline,
    /// The outline's `#rrggbb`.
    pub outline_color: String,
    /// A shadow behind the text.
    pub shadow: bool,
    /// The shadow's `#rrggbb`.
    pub shadow_color: String,
    /// An opaque box behind the text.
    pub background: bool,
    /// The box's `#rrggbb`.
    pub background_color: String,
}

impl Default for SubtitleStyle {
    fn default() -> Self {
        Self {
            size: 100,
            margin: 0,
            color: "#ffffff".to_owned(),
            font: String::new(),
            bold: false,
            outline: SubtitleOutline::Normal,
            outline_color: "#000000".to_owned(),
            shadow: true,
            shadow_color: "#000000".to_owned(),
            background: false,
            background_color: "#000000".to_owned(),
        }
    }
}

/// `hex_digits` (`params/subtitle_style.py:62-69`): six hex digits, no `#`.
pub fn hex_digits(color: &str) -> Option<&str> {
    let digits = color.strip_prefix('#').unwrap_or(color);
    let is_hex = digits.len() == 6 && digits.chars().all(|c| c.is_ascii_hexdigit());
    is_hex.then_some(digits)
}

impl SubtitleStyle {
    /// A style from a video's flattened `subtitle_*` fields.
    pub fn from_video(video: &Video) -> Self {
        Self {
            size: video.subtitle_size.clamp(SUBTITLE_SIZE_MIN, SUBTITLE_SIZE_MAX),
            margin: video
                .subtitle_margin
                .clamp(SUBTITLE_MARGIN_MIN, SUBTITLE_MARGIN_MAX),
            color: known_color(&video.subtitle_color, "#ffffff"),
            font: video.subtitle_font.clone(),
            bold: video.subtitle_bold,
            outline: video.subtitle_outline,
            outline_color: known_color(&video.subtitle_outline_color, "#000000"),
            shadow: video.subtitle_shadow,
            shadow_color: known_color(&video.subtitle_shadow_color, "#000000"),
            background: video.subtitle_background,
            background_color: known_color(&video.subtitle_background_color, "#000000"),
        }
    }

    /// Write the style into a video's `subtitle_*` fields.
    pub fn patch_video(&self, video: &mut Video) {
        video.subtitle_size = self.size;
        video.subtitle_margin = self.margin;
        video.subtitle_color.clone_from(&self.color);
        video.subtitle_font.clone_from(&self.font);
        video.subtitle_bold = self.bold;
        video.subtitle_outline = self.outline;
        video.subtitle_outline_color.clone_from(&self.outline_color);
        video.subtitle_shadow = self.shadow;
        video.subtitle_shadow_color.clone_from(&self.shadow_color);
        video.subtitle_background = self.background;
        video.subtitle_background_color.clone_from(&self.background_color);
    }

    /// Upstream's before-validators (`models/subtitle_style.py:60-83`) over a
    /// JSON object: a number is held to its range, a colour that is none goes
    /// back to that field's default. Keys this build does not know are ignored.
    pub fn from_fields(fields: &serde_json::Map<String, Value>) -> Self {
        let mut style = Self::default();
        if let Some(value) = fields.get("size").and_then(Value::as_i64)
            && !is_bool(fields.get("size"))
        {
            style.size = value.clamp(SUBTITLE_SIZE_MIN, SUBTITLE_SIZE_MAX);
        }
        if let Some(value) = fields.get("margin").and_then(Value::as_i64)
            && !is_bool(fields.get("margin"))
        {
            style.margin = value.clamp(SUBTITLE_MARGIN_MIN, SUBTITLE_MARGIN_MAX);
        }
        for (key, fallback) in [
            ("color", "#ffffff"),
            ("outline_color", "#000000"),
            ("shadow_color", "#000000"),
            ("background_color", "#000000"),
        ] {
            if let Some(value) = fields.get(key) {
                let text = value.as_str().unwrap_or("");
                let color = if value.is_string() {
                    hex_digits(text)
                        .map(|digits| format!("#{}", digits.to_ascii_lowercase()))
                        .unwrap_or_else(|| fallback.to_owned())
                } else {
                    fallback.to_owned()
                };
                match key {
                    "color" => style.color = color,
                    "outline_color" => style.outline_color = color,
                    "shadow_color" => style.shadow_color = color,
                    _ => style.background_color = color,
                }
            }
        }
        if let Some(value) = fields.get("font").and_then(Value::as_str) {
            style.font = value.to_owned();
        }
        for key in ["bold", "shadow", "background"] {
            if let Some(value) = fields.get(key).and_then(Value::as_bool) {
                match key {
                    "bold" => style.bold = value,
                    "shadow" => style.shadow = value,
                    _ => style.background = value,
                }
            }
        }
        if let Some(value) = fields.get("outline").and_then(Value::as_str)
            && let Some(outline) = SubtitleOutline::parse(value)
        {
            style.outline = outline;
        }
        style
    }

    /// The style as a JSON object, keys and values as the upstream model dump.
    pub fn to_json(&self) -> Value {
        json!({
            "size": self.size,
            "margin": self.margin,
            "color": self.color,
            "font": self.font,
            "bold": self.bold,
            "outline": self.outline.as_str(),
            "outline_color": self.outline_color,
            "shadow": self.shadow,
            "shadow_color": self.shadow_color,
            "background": self.background,
            "background_color": self.background_color,
        })
    }
}

/// A colour held to `#rrggbb` lower case, or `fallback` (`hex_digits`).
fn known_color(value: &str, fallback: &str) -> String {
    hex_digits(value)
        .map(|digits| format!("#{}", digits.to_ascii_lowercase()))
        .unwrap_or_else(|| fallback.to_owned())
}

/// Whether a JSON value is a boolean (Python's `isinstance(value, int)` is
/// false for a bool, and the style's range validator says so too).
fn is_bool(value: Option<&Value>) -> bool {
    matches!(value, Some(Value::Bool(_)))
}

/// Why an effects value was rejected, in Pydantic's terms so the oracle's
/// `validation_probes` can be checked field for field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationError {
    /// Pydantic's error type (`greater_than_equal`, `too_short`, …).
    pub kind: String,
    /// The location, as a JSON pointer-like list (`["eq_bands", 0]`).
    pub loc: Vec<Value>,
    /// The message, worded as the oracle records it.
    pub msg: String,
}

impl ValidationError {
    fn new(kind: &str, loc: Vec<Value>, msg: String) -> Self {
        Self {
            kind: kind.to_owned(),
            loc,
            msg,
        }
    }
}

/// What this libmpv can do: `abilities.known()` plus the VLC room file.
///
/// `unknown` is the conservative state before the filters are probed: nothing
/// is left out, exactly as upstream's `abilities.known()` returning `None`
/// (`mpv_player/audio_effects.py:49-60`). The UI shows a capability note only
/// once a probe has answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    /// A `dynaudnorm` filter exists.
    pub dynaudnorm: bool,
    /// An `acompressor` filter exists.
    pub acompressor: bool,
    /// A `firequalizer` filter exists.
    pub firequalizer: bool,
    /// A `volume` filter exists.
    pub volume: bool,
    /// A `sofalizer` filter exists (Homebrew's libmpv has none).
    pub sofalizer: bool,
    /// VLC's HRTF file is present (its path, when it is).
    #[serde(default)]
    pub room_file: Option<String>,
}

impl Default for Capabilities {
    fn default() -> Self {
        Self::unknown()
    }
}

impl Capabilities {
    /// Nothing probed yet: every effect is assumed available, so nothing is
    /// greyed out before the first answer.
    pub fn unknown() -> Self {
        Self {
            dynaudnorm: true,
            acompressor: true,
            firequalizer: true,
            volume: true,
            sofalizer: true,
            room_file: None,
        }
    }

    /// A libmpv with none of the optional filters (the Mac package's, roughly).
    pub fn none() -> Self {
        Self {
            dynaudnorm: false,
            acompressor: false,
            firequalizer: false,
            volume: false,
            sofalizer: false,
            room_file: None,
        }
    }

    /// The filter set from the oracle's `abilities` names, for tests and for
    /// the capability probe's answer. Unknown names leave everything present.
    pub fn from_ability_name(name: &str) -> Self {
        let mut caps = Self::unknown();
        match name {
            "all_present" | "unknown" => {}
            "missing_dynaudnorm" => caps.dynaudnorm = false,
            "missing_acompressor" => caps.acompressor = false,
            "missing_eq_filters" => {
                caps.firequalizer = false;
                caps.volume = false;
            }
            "missing_none_present" => caps = Self::none(),
            _ => {}
        }
        caps
    }

    /// Whether every filter `effect_filters` needs is present.
    pub fn has_filters(&self, needed: &[&str]) -> bool {
        needed.iter().all(|name| match *name {
            "dynaudnorm" => self.dynaudnorm,
            "acompressor" => self.acompressor,
            "firequalizer" => self.firequalizer,
            "volume" => self.volume,
            "sofalizer" => self.sofalizer,
            _ => true,
        })
    }
}

/// Whether the equalizer is on (`AudioEffects.is_eq_on` upstream: any preset
/// but `off`).
pub fn is_eq_on(effects: &AudioEffects) -> bool {
    // Upstream `AudioEffects.is_eq_on` (`models/audio_effects.py:99-101`): any
    // preset but `off`, including a stray string a hand-edited file carries.
    effects.eq_preset != "off"
}

/// Whether any effect is on (`AudioEffects.is_on` upstream).
pub fn is_effects_on(effects: &AudioEffects) -> bool {
    is_eq_on(effects) || effects.levelling != Levelling::Off || effects.is_night_mode
}

/// `with_band`/`with_preamp`'s rounding: `round(min(max(v, lo), hi), 1)`
/// (`models/audio_effects.py:145-147`), reproduced with the formatter so the
/// tie cases (`7.25` → `7.2`) follow Python's half-to-even rounding.
pub fn round_1(value: f64, low: f64, high: f64) -> f64 {
    let clamped = value.clamp(low, high);
    format!("{clamped:.1}")
        .parse::<f64>()
        .unwrap_or(clamped)
}

/// Pydantic-compatible coercion of one band value: a number, a bool (1/0) or a
/// numeric string is taken; anything else is rejected.
fn band_value(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        Value::Bool(flag) => Some(if *flag { 1.0 } else { 0.0 }),
        Value::String(text) => text.trim().parse::<f64>().ok(),
        _ => None,
    }
}

/// Validate and build `AudioEffects` the way upstream's model does, returning
/// Pydantic's errors when a value is out of range or the band tuple is the
/// wrong length (`tests/fixtures/audio_sub/audio_effects_cases.json`
/// `validation_probes`).
pub fn effects_from_fields(
    fields: &serde_json::Map<String, Value>,
) -> Result<AudioEffects, Vec<ValidationError>> {
    let mut errors = Vec::new();
    let mut effects = AudioEffects::default();

    if let Some(value) = fields.get("levelling").and_then(Value::as_str) {
        match Levelling::parse(value) {
            Some(levelling) => effects.levelling = levelling,
            None => errors.push(ValidationError::new(
                "enum",
                vec![json!("levelling")],
                format!("Input should be 'off', 'light' or 'strong'"),
            )),
        }
    }

    if let Some(value) = fields.get("is_night_mode").and_then(Value::as_bool) {
        effects.is_night_mode = value;
    }

    if let Some(value) = fields.get("eq_preset").and_then(Value::as_str) {
        effects.eq_preset = value.to_owned();
    }

    if let Some(value) = fields.get("eq_preamp") {
        match value.as_f64() {
            Some(preamp) if (-20.0..=8.0).contains(&preamp) => effects.eq_preamp = preamp,
            Some(preamp) if preamp < -20.0 => errors.push(ValidationError::new(
                "greater_than_equal",
                vec![json!("eq_preamp")],
                "Input should be greater than or equal to -20".to_owned(),
            )),
            Some(preamp) if preamp > 8.0 => errors.push(ValidationError::new(
                "less_than_equal",
                vec![json!("eq_preamp")],
                "Input should be less than or equal to 8".to_owned(),
            )),
            _ => errors.push(ValidationError::new(
                "float_parsing",
                vec![json!("eq_preamp")],
                "Input should be a valid number".to_owned(),
            )),
        }
    }

    if let Some(value) = fields.get("eq_bands") {
        let values: Vec<Value> = match value {
            Value::Array(items) => items.clone(),
            _ => Vec::new(),
        };
        let mut bands = Vec::with_capacity(values.len());
        for (index, item) in values.iter().enumerate() {
            let Some(band) = band_value(item) else {
                errors.push(ValidationError::new(
                    "float_parsing",
                    vec![json!("eq_bands"), json!(index)],
                    "Input should be a valid number".to_owned(),
                ));
                continue;
            };
            if band > 20.0 {
                errors.push(ValidationError::new(
                    "less_than_equal",
                    vec![json!("eq_bands"), json!(index)],
                    "Input should be less than or equal to 20".to_owned(),
                ));
            } else if band < -20.0 {
                errors.push(ValidationError::new(
                    "greater_than_equal",
                    vec![json!("eq_bands"), json!(index)],
                    "Input should be greater than or equal to -20".to_owned(),
                ));
            } else {
                bands.push(band);
            }
        }
        if bands.len() < 10 {
            errors.push(ValidationError::new(
                "too_short",
                vec![json!("eq_bands")],
                format!(
                    "Tuple should have at least 10 items after validation, not {}",
                    bands.len()
                ),
            ));
        } else if bands.len() > 10 {
            errors.push(ValidationError::new(
                "too_long",
                vec![json!("eq_bands")],
                format!(
                    "Tuple should have at most 10 items after validation, not {}",
                    bands.len()
                ),
            ));
        } else {
            effects.eq_bands = bands;
        }
    }

    if errors.is_empty() {
        Ok(effects)
    } else {
        Err(errors)
    }
}

/// The per-cell Audio & Subtitles parameters: one value, one source of truth.
#[derive(Debug, Clone, PartialEq)]
pub struct AvParams {
    /// Which of the video's audio tracks plays.
    pub audio_selection: AudioSelection,
    /// Which of its subtitle tracks shows.
    pub subtitle_selection: SubtitleSelection,
    /// Sound against picture, in milliseconds (`audio-delay` in seconds).
    pub audio_delay_ms: i64,
    /// Subtitles against picture, in milliseconds (`sub-delay` in seconds).
    pub subtitle_delay_ms: i64,
    /// Which speakers the sound goes to.
    pub audio_channel_mode: AudioChannelMode,
    /// Levelling, night mode and the equalizer.
    pub audio_effects: AudioEffects,
    /// How the subtitles look.
    pub subtitle_style: SubtitleStyle,
    /// The codepage a text subtitle file is read as (`""` = leave it alone).
    pub subtitle_encoding: String,
    /// External audio files picked for this video.
    pub external_audio: Vec<String>,
    /// External subtitle files picked for this video.
    pub external_subtitles: Vec<String>,
    /// The language preference list (ISO tags, as typed).
    pub audio_languages: String,
    /// The subtitle language preference list.
    pub subtitle_languages: String,
    /// Whether files beside the video are discovered automatically.
    pub discover_audio: bool,
    /// Whether subtitle files beside the video are discovered automatically.
    pub discover_subtitles: bool,
    /// The requested volume multiplier (`1.0` = 100 %).
    pub volume: f64,
    /// The volume cap in percent (100/150/200).
    pub volume_max: u16,
    /// Muted.
    pub is_muted: bool,
}

impl Default for AvParams {
    fn default() -> Self {
        Self {
            audio_selection: AudioSelection::Default,
            subtitle_selection: SubtitleSelection::Disabled,
            audio_delay_ms: 0,
            subtitle_delay_ms: 0,
            audio_channel_mode: AudioChannelMode::Unset,
            audio_effects: AudioEffects::default(),
            subtitle_style: SubtitleStyle::default(),
            subtitle_encoding: String::new(),
            external_audio: Vec::new(),
            external_subtitles: Vec::new(),
            audio_languages: String::new(),
            subtitle_languages: String::new(),
            discover_audio: true,
            discover_subtitles: true,
            volume: 1.0,
            volume_max: 100,
            is_muted: false,
        }
    }
}

impl AvParams {
    /// Everything a video's entry carries, including the flattened style.
    pub fn from_video(video: &Video) -> Self {
        Self {
            audio_selection: video.audio_selection.clone(),
            subtitle_selection: video.subtitle_selection.clone(),
            audio_delay_ms: clamp_audio_delay(video.audio_delay_ms),
            subtitle_delay_ms: clamp_subtitle_delay(video.subtitle_delay_ms),
            audio_channel_mode: video.audio_channel_mode,
            audio_effects: sanitized_effects(&video.audio_effects),
            subtitle_style: SubtitleStyle::from_video(video),
            subtitle_encoding: video.subtitle_encoding.clone(),
            external_audio: video.external_audio.clone(),
            external_subtitles: video.external_subtitles.clone(),
            audio_languages: video.audio_languages.clone(),
            subtitle_languages: video.subtitle_languages.clone(),
            discover_audio: video.is_external_audio_autodiscover,
            discover_subtitles: video.is_external_subtitle_autodiscover,
            volume: video.volume,
            volume_max: u16::try_from(video.volume_max).unwrap_or(100).clamp(100, 200),
            is_muted: video.is_muted,
        }
    }

    /// Write every parameter back into the video entry, which is what
    /// `crate::playlist::serialize_playlist` saves.
    pub fn patch_video(&self, video: &mut Video) {
        video.audio_selection = self.audio_selection.clone();
        video.subtitle_selection = self.subtitle_selection.clone();
        video.audio_delay_ms = self.audio_delay_ms;
        video.subtitle_delay_ms = self.subtitle_delay_ms;
        video.audio_channel_mode = self.audio_channel_mode;
        video.audio_effects = self.audio_effects.clone();
        self.subtitle_style.patch_video(video);
        video.subtitle_encoding.clone_from(&self.subtitle_encoding);
        video.external_audio = self.external_audio.clone();
        video.external_subtitles = self.external_subtitles.clone();
        video.audio_languages.clone_from(&self.audio_languages);
        video.subtitle_languages.clone_from(&self.subtitle_languages);
        video.is_external_audio_autodiscover = self.discover_audio;
        video.is_external_subtitle_autodiscover = self.discover_subtitles;
        video.volume = self.volume;
        video.volume_max = i64::from(self.volume_max);
        video.is_muted = self.is_muted;
    }

    /// Add or keep one external audio file, without duplicating it.
    pub fn attach_external_audio(&mut self, file: &str) -> bool {
        push_unique(&mut self.external_audio, file)
    }

    /// Add or keep one external subtitle file, without duplicating it.
    pub fn attach_external_subtitle(&mut self, file: &str) -> bool {
        push_unique(&mut self.external_subtitles, file)
    }

    /// Remove an external audio file; whether it was there.
    pub fn remove_external_audio(&mut self, file: &str) -> bool {
        remove_value(&mut self.external_audio, file)
    }

    /// Remove an external subtitle file; whether it was there.
    pub fn remove_external_subtitle(&mut self, file: &str) -> bool {
        remove_value(&mut self.external_subtitles, file)
    }

    /// The parameters as a JSON object (the bridge's wire shape).
    pub fn to_json(&self) -> Value {
        json!({
            "audioSelection": serde_json::to_value(&self.audio_selection).unwrap_or(Value::Null),
            "subtitleSelection": serde_json::to_value(&self.subtitle_selection).unwrap_or(Value::Null),
            "audioDelayMs": self.audio_delay_ms,
            "subtitleDelayMs": self.subtitle_delay_ms,
            "audioChannelMode": self.audio_channel_mode.as_str(),
            "audioEffects": serde_json::to_value(&self.audio_effects).unwrap_or(Value::Null),
            "subtitleStyle": self.subtitle_style.to_json(),
            "subtitleEncoding": self.subtitle_encoding,
            "externalAudio": self.external_audio,
            "externalSubtitles": self.external_subtitles,
            "audioLanguages": self.audio_languages,
            "subtitleLanguages": self.subtitle_languages,
            "discoverAudio": self.discover_audio,
            "discoverSubtitles": self.discover_subtitles,
            "volume": self.volume,
            "volumeMax": self.volume_max,
            "isMuted": self.is_muted,
        })
    }

    /// Read a parameters object back (the inverse of [`AvParams::to_json`]).
    /// Unknown keys are ignored and a bad value falls back to the default, so
    /// a stale UI snapshot can never wedge the engine.
    pub fn from_json(value: &Value) -> Self {
        let mut params = Self::default();
        let Some(object) = value.as_object() else {
            return params;
        };
        if let Some(selection) = object.get("audioSelection")
            && let Ok(parsed) = serde_json::from_value::<AudioSelection>(selection.clone())
        {
            params.audio_selection = parsed;
        }
        if let Some(selection) = object.get("subtitleSelection")
            && let Ok(parsed) = serde_json::from_value::<SubtitleSelection>(selection.clone())
        {
            params.subtitle_selection = parsed;
        }
        if let Some(delay) = object.get("audioDelayMs").and_then(Value::as_i64) {
            params.audio_delay_ms = clamp_audio_delay(delay);
        }
        if let Some(delay) = object.get("subtitleDelayMs").and_then(Value::as_i64) {
            params.subtitle_delay_ms = clamp_subtitle_delay(delay);
        }
        if let Some(mode) = object.get("audioChannelMode").and_then(Value::as_str)
            && let Some(parsed) = AudioChannelMode::parse(mode)
        {
            params.audio_channel_mode = parsed;
        }
        if let Some(effects) = object.get("audioEffects").and_then(Value::as_object) {
            params.audio_effects =
                effects_from_fields(effects).unwrap_or_else(|_| AudioEffects::default());
        }
        if let Some(style) = object.get("subtitleStyle").and_then(Value::as_object) {
            params.subtitle_style = SubtitleStyle::from_fields(style);
        }
        if let Some(encoding) = object.get("subtitleEncoding").and_then(Value::as_str) {
            params.subtitle_encoding = encoding.to_owned();
        }
        if let Some(files) = object.get("externalAudio").and_then(Value::as_array) {
            params.external_audio = strings(files);
        }
        if let Some(files) = object.get("externalSubtitles").and_then(Value::as_array) {
            params.external_subtitles = strings(files);
        }
        if let Some(languages) = object.get("audioLanguages").and_then(Value::as_str) {
            params.audio_languages = languages.to_owned();
        }
        if let Some(languages) = object.get("subtitleLanguages").and_then(Value::as_str) {
            params.subtitle_languages = languages.to_owned();
        }
        if let Some(flag) = object.get("discoverAudio").and_then(Value::as_bool) {
            params.discover_audio = flag;
        }
        if let Some(flag) = object.get("discoverSubtitles").and_then(Value::as_bool) {
            params.discover_subtitles = flag;
        }
        if let Some(volume) = object.get("volume").and_then(Value::as_f64) {
            params.volume = volume;
        }
        if let Some(maximum) = object.get("volumeMax").and_then(Value::as_u64) {
            params.volume_max = u16::try_from(maximum).unwrap_or(100).clamp(100, 200);
        }
        if let Some(flag) = object.get("isMuted").and_then(Value::as_bool) {
            params.is_muted = flag;
        }
        params
    }
}

impl AvParams {
    /// Tolerant reader for the shell: a `.gpls` `Video` object (snake_case,
    /// the file's own names) or the bridge's wire shape (`to_json`), with
    /// every missing key left at its default. Only the parameters this panel
    /// owns are read; the rest of the video record is ignored.
    pub fn from_fields(value: &Value) -> Self {
        let mut params = Self::from_json(value);
        let Some(object) = value.as_object() else {
            return params;
        };
        if let Some(selection) = object.get("audio_selection")
            && let Ok(parsed) = serde_json::from_value::<AudioSelection>(selection.clone())
        {
            params.audio_selection = parsed;
        }
        if let Some(selection) = object.get("subtitle_selection")
            && let Ok(parsed) = serde_json::from_value::<SubtitleSelection>(selection.clone())
        {
            params.subtitle_selection = parsed;
        }
        if let Some(delay) = object.get("audio_delay_ms").and_then(Value::as_i64) {
            params.audio_delay_ms = clamp_audio_delay(delay);
        }
        if let Some(delay) = object.get("subtitle_delay_ms").and_then(Value::as_i64) {
            params.subtitle_delay_ms = clamp_subtitle_delay(delay);
        }
        if let Some(mode) = object.get("audio_channel_mode").and_then(Value::as_str)
            && let Some(parsed) = AudioChannelMode::parse(mode)
        {
            params.audio_channel_mode = parsed;
        }
        if let Some(effects) = object.get("audio_effects").and_then(Value::as_object) {
            params.audio_effects = effects_from_fields(effects)
                .map(|effects| sanitized_effects(&effects))
                .unwrap_or_else(|_| AudioEffects::default());
        }
        if let Some(encoding) = object.get("subtitle_encoding").and_then(Value::as_str) {
            params.subtitle_encoding = encoding.to_owned();
        }
        if let Some(files) = object.get("external_audio").and_then(Value::as_array) {
            params.external_audio = strings(files);
        }
        if let Some(files) = object.get("external_subtitles").and_then(Value::as_array) {
            params.external_subtitles = strings(files);
        }
        if let Some(languages) = object.get("audio_languages").and_then(Value::as_str) {
            params.audio_languages = languages.to_owned();
        }
        if let Some(languages) = object.get("subtitle_languages").and_then(Value::as_str) {
            params.subtitle_languages = languages.to_owned();
        }
        if let Some(flag) = object
            .get("is_external_audio_autodiscover")
            .and_then(Value::as_bool)
        {
            params.discover_audio = flag;
        }
        if let Some(flag) = object
            .get("is_external_subtitle_autodiscover")
            .and_then(Value::as_bool)
        {
            params.discover_subtitles = flag;
        }
        if let Some(volume) = object.get("volume").and_then(Value::as_f64) {
            params.volume = volume;
        }
        if let Some(maximum) = object.get("volume_max").and_then(Value::as_i64) {
            params.volume_max = u16::try_from(maximum).unwrap_or(100).clamp(100, 200);
        }
        if let Some(flag) = object.get("is_muted").and_then(Value::as_bool) {
            params.is_muted = flag;
        }
        let mut style_fields = serde_json::Map::new();
        for (source, target) in [
            ("subtitle_size", "size"),
            ("subtitle_margin", "margin"),
            ("subtitle_color", "color"),
            ("subtitle_font", "font"),
            ("subtitle_bold", "bold"),
            ("subtitle_outline", "outline"),
            ("subtitle_outline_color", "outline_color"),
            ("subtitle_shadow", "shadow"),
            ("subtitle_shadow_color", "shadow_color"),
            ("subtitle_background", "background"),
            ("subtitle_background_color", "background_color"),
        ] {
            if let Some(field) = object.get(source) {
                style_fields.insert(target.to_owned(), field.clone());
            }
        }
        if !style_fields.is_empty() {
            params.subtitle_style = SubtitleStyle::from_fields(&style_fields);
        }
        params
    }
}

/// The subtitle style's field name in the model and on the wire, for the
/// bridge's one-field updates (`STYLE_FIELDS`, `models/subtitle_style.py:87`).
pub const STYLE_FIELDS: [(&str, &str); 11] = [
    ("size", "subtitle_size"),
    ("margin", "subtitle_margin"),
    ("color", "subtitle_color"),
    ("font", "subtitle_font"),
    ("bold", "subtitle_bold"),
    ("outline", "subtitle_outline"),
    ("outline_color", "subtitle_outline_color"),
    ("shadow", "subtitle_shadow"),
    ("shadow_color", "subtitle_shadow_color"),
    ("background", "subtitle_background"),
    ("background_color", "subtitle_background_color"),
];

fn strings(values: &[Value]) -> Vec<String> {
    values
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn push_unique(list: &mut Vec<String>, file: &str) -> bool {
    if list.iter().any(|existing| existing == file) {
        return false;
    }
    list.push(file.to_owned());
    true
}

fn remove_value(list: &mut Vec<String>, file: &str) -> bool {
    let Some(index) = list.iter().position(|existing| existing == file) else {
        return false;
    };
    list.remove(index);
    true
}

/// Clamp an audio delay to upstream's bounds.
pub fn clamp_audio_delay(delay_ms: i64) -> i64 {
    delay_ms.clamp(MIN_AUDIO_DELAY_MS, MAX_AUDIO_DELAY_MS)
}

/// Clamp a subtitle delay to upstream's bounds.
pub fn clamp_subtitle_delay(delay_ms: i64) -> i64 {
    delay_ms.clamp(MIN_SUBTITLE_DELAY_MS, MAX_SUBTITLE_DELAY_MS)
}

/// A hand-edited file's effects held to the model's own rules: bands are ten
/// values in range, the preamp is in range, and the preset string is kept as
/// written (upstream keeps a bogus preset string as `off` behaviour, since
/// `is_eq_on` only excludes `off`).
pub fn sanitized_effects(effects: &AudioEffects) -> AudioEffects {
    let mut cleaned = effects.clone();
    cleaned.eq_preamp = effects.eq_preamp.clamp(-20.0, 8.0);
    if cleaned.eq_bands.len() != 10 {
        cleaned.eq_bands = vec![0.0; 10];
    } else {
        cleaned.eq_bands = effects
            .eq_bands
            .iter()
            .map(|band| band.clamp(-20.0, 20.0))
            .collect();
    }
    cleaned
}
