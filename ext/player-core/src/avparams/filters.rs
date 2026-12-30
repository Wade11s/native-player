//! The audio effects plan: upstream's `mpv_player/audio_effects.py` and
//! `mpv_player/player.py::audio_chain`, ported verbatim.
//!
//! The port is a string-for-string copy of the filter templates, because the
//! `af` graph is what libmpv plays: a guessed filter name is a broken sound.
//! `cargo test` checks every line against the golden oracle
//! (`tests/fixtures/audio_sub/audio_effects_cases.json`, 138 cases + 11
//! transitions + 18 presets), so the strings below cannot drift.
//!
//! Citations:
//! - preamp: `@gp-preamp:lavfi=[volume=volume={preamp:.1f}dB]`
//!   (`audio_effects.py:82-85`).
//! - equalizer: `@gp-eq:lavfi=[firequalizer=gain_entry='…':scale=loglog]`,
//!   entries `entry({hz},{band:.1f})` joined by `;` (`audio_effects.py:63-67`).
//! - levelling: `dynaudnorm=f=500:g=31:r=0.1:m=4` / `…f=150:g=15…`
//!   (`audio_effects.py:29-32`).
//! - night: `acompressor=threshold=-30dB:ratio=6:knee=6:attack=20:release=250:makeup=4`
//!   (`audio_effects.py:33`).
//! - channel pans and the headphone room filter (`player.py:220-240`).

use serde::{Deserialize, Serialize};

use crate::playlist::enums::{AudioChannelMode, Levelling};
use crate::playlist::AudioEffects;

use super::model::{Capabilities, is_eq_on, round_1};

/// The equalizer's band middles in Hz (`models/audio_effects.py:25`).
pub const EQ_BANDS_HZ: [i64; 10] = [60, 170, 310, 600, 1000, 3000, 6000, 12000, 14000, 16000];
/// The band labels shown under the sliders (`eq_presets.json` `band_labels`).
pub const EQ_BAND_LABELS: [&str; 10] =
    ["60", "170", "310", "600", "1K", "3K", "6K", "12K", "14K", "16K"];
/// `EQ_BAND_MIN` / `EQ_BAND_MAX` (`models/audio_effects.py:27-28`).
pub const EQ_BAND_MIN: f64 = -20.0;
/// `EQ_BAND_MIN` / `EQ_BAND_MAX`.
pub const EQ_BAND_MAX: f64 = 20.0;
/// `EQ_PREAMP_MIN` / `EQ_PREAMP_MAX` (`models/audio_effects.py:30-31`).
pub const EQ_PREAMP_MIN: f64 = -20.0;
/// `EQ_PREAMP_MIN` / `EQ_PREAMP_MAX`.
pub const EQ_PREAMP_MAX: f64 = 8.0;
/// `EQ_OFF` (`models/audio_effects.py`): the equalizer does nothing.
pub const EQ_OFF: &str = "off";
/// `EQ_CUSTOM`: the bands are the video's own.
pub const EQ_CUSTOM: &str = "custom";

/// `PREAMP_LABEL` (`audio_effects.py:36`).
pub const PREAMP_LABEL: &str = "gp-preamp";
/// `EQ_LABEL` (`audio_effects.py:37`).
pub const EQ_LABEL: &str = "gp-eq";
/// The volume filter's target name (`audio_effects.py:38`).
pub const PREAMP_TARGET: &str = "Parsed_volume_0";
/// The firequalizer's target name (`audio_effects.py:39`).
pub const EQ_TARGET: &str = "Parsed_firequalizer_0";

/// `_ROOM_FILE` (`player.py:238`).
pub const ROOM_FILE_NAME: &str = "hrtfs/dodeca_and_7channel_3DSL_HRTF.sofa";
/// `_ROOM_FILTER` (`player.py:239`).
const ROOM_FILTER: &str = "lavfi=[sofalizer=sofa={}:gain=8.1:lfegain=3]";
/// `_ONE_CHANNEL_UP` (`player.py:250`).
const ONE_CHANNEL_UP: &str = "rematrix_volume=1.41421356";
/// `_FROM_STEREO` (`player.py:221`).
const FROM_STEREO: &str = "format=channels=stereo,lavfi=[pan=stereo|{}]";

/// One of VLC's equalizer presets, its preamp already in plain dB.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EqPreset {
    /// The key the file and the UI use.
    pub key: &'static str,
    /// The label the menu shows (upstream's `preset_labels`).
    pub label: &'static str,
    /// VLC's preamp minus `VLC_PREAMP_NONE` (12 dB).
    pub preamp: f64,
    /// The ten band gains in dB.
    pub bands: [f64; 10],
}

/// Every preset upstream ships, in its order (`models/audio_effects.py`
/// `EQ_PRESETS`; values from the oracle's `eq_presets.json`).
pub const EQ_PRESETS: [EqPreset; 18] = [
    EqPreset { key: "flat", label: "Flat", preamp: 0.0, bands: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0] },
    EqPreset { key: "classical", label: "Classical", preamp: 0.0, bands: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -7.2, -7.2, -7.2, -9.6] },
    EqPreset { key: "club", label: "Club", preamp: -6.0, bands: [0.0, 0.0, 8.0, 5.6, 5.6, 5.6, 3.2, 0.0, 0.0, 0.0] },
    EqPreset { key: "dance", label: "Dance", preamp: -7.0, bands: [9.6, 7.2, 2.4, 0.0, 0.0, -5.6, -7.2, -7.2, 0.0, 0.0] },
    EqPreset { key: "full_bass", label: "Full bass", preamp: -7.0, bands: [-8.0, 9.6, 9.6, 5.6, 1.6, -4.0, -8.0, -10.4, -11.2, -11.2] },
    EqPreset { key: "full_bass_treble", label: "Full bass and treble", preamp: -8.0, bands: [7.2, 5.6, 0.0, -7.2, -4.8, 1.6, 8.0, 11.2, 12.0, 12.0] },
    EqPreset { key: "full_treble", label: "Full treble", preamp: -9.0, bands: [-9.6, -9.6, -9.6, -4.0, 2.4, 11.2, 16.0, 16.0, 16.0, 16.8] },
    EqPreset { key: "headphones", label: "Headphones", preamp: -8.0, bands: [4.8, 11.2, 5.6, -3.2, -2.4, 1.6, 4.8, 9.6, 12.8, 14.4] },
    EqPreset { key: "large_hall", label: "Large hall", preamp: -7.0, bands: [10.4, 10.4, 5.6, 5.6, 0.0, -4.8, -4.8, -4.8, 0.0, 0.0] },
    EqPreset { key: "live", label: "Live", preamp: -5.0, bands: [-4.8, 0.0, 4.0, 5.6, 5.6, 5.6, 4.0, 2.4, 2.4, 2.4] },
    EqPreset { key: "party", label: "Party", preamp: -6.0, bands: [7.2, 7.2, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 7.2, 7.2] },
    EqPreset { key: "pop", label: "Pop", preamp: -6.0, bands: [-1.6, 4.8, 7.2, 8.0, 5.6, 0.0, -2.4, -2.4, -1.6, -1.6] },
    EqPreset { key: "reggae", label: "Reggae", preamp: -4.0, bands: [0.0, 0.0, 0.0, -5.6, 0.0, 6.4, 6.4, 0.0, 0.0, 0.0] },
    EqPreset { key: "rock", label: "Rock", preamp: -7.0, bands: [8.0, 4.8, -5.6, -8.0, -3.2, 4.0, 8.8, 11.2, 11.2, 11.2] },
    EqPreset { key: "ska", label: "Ska", preamp: -6.0, bands: [-2.4, -4.8, -4.0, 0.0, 4.0, 5.6, 8.8, 9.6, 11.2, 9.6] },
    EqPreset { key: "soft", label: "Soft", preamp: -7.0, bands: [4.8, 1.6, 0.0, -2.4, 0.0, 4.0, 8.0, 9.6, 11.2, 12.0] },
    EqPreset { key: "soft_rock", label: "Soft rock", preamp: -5.0, bands: [4.0, 4.0, 2.4, 0.0, -4.0, -5.6, -3.2, 0.0, 2.4, 8.8] },
    EqPreset { key: "techno", label: "Techno", preamp: -7.0, bands: [8.0, 5.6, 0.0, -5.6, -4.8, 0.0, 8.0, 9.6, 9.6, 8.8] },
];

/// The levelling modes and their labels.
pub const LEVELLING_NAMES: [(Levelling, &str); 3] = [
    (Levelling::Off, "Off"),
    (Levelling::Light, "Light"),
    (Levelling::Strong, "Strong"),
];

/// A preset by key, `off`/`custom` excluded (they carry no bands).
pub fn preset(key: &str) -> Option<&'static EqPreset> {
    EQ_PRESETS.iter().find(|preset| preset.key == key)
}

/// The effect filters in VLC's order (`audio_effects.py:74-94`): the equalizer
/// (preamp then firequalizer), levelling, night mode — each only when the
/// effect is on and this libmpv has the filters it needs.
pub fn effect_filters(effects: &AudioEffects, capabilities: &Capabilities) -> Vec<String> {
    let mut chain = Vec::new();
    if is_eq_on(effects) && capabilities.has_filters(&["firequalizer", "volume"]) {
        chain.push(format!(
            "@{PREAMP_LABEL}:lavfi=[volume=volume={}dB]",
            preamp_number_text(effects)
        ));
        chain.push(format!(
            "@{EQ_LABEL}:lavfi=[firequalizer=gain_entry='{}':scale=loglog]",
            gain_entry_text(effects)
        ));
    }
    if capabilities.has_filters(&["dynaudnorm"]) {
        match effects.levelling {
            Levelling::Light => chain.push("lavfi=[dynaudnorm=f=500:g=31:r=0.1:m=4]".to_owned()),
            Levelling::Strong => chain.push("lavfi=[dynaudnorm=f=150:g=15:r=0.1:m=10]".to_owned()),
            Levelling::Off => {}
        }
    }
    if effects.is_night_mode && capabilities.has_filters(&["acompressor"]) {
        chain.push(
            "lavfi=[acompressor=threshold=-30dB:ratio=6:knee=6:attack=20:release=250:makeup=4]"
                .to_owned(),
        );
    }
    chain
}

/// The effects this build leaves out for a capability set, by their names in
/// `AudioEffects` (`unavailable_effects`, `audio_effects.py:49-60`), for the
/// UI's greyed-out rows.
pub fn unavailable_effects(capabilities: &Capabilities) -> Vec<&'static str> {
    let mut missing = Vec::new();
    if !capabilities.has_filters(&["dynaudnorm"]) {
        missing.push("levelling");
    }
    if !capabilities.has_filters(&["acompressor"]) {
        missing.push("is_night_mode");
    }
    if !capabilities.has_filters(&["firequalizer", "volume"]) {
        missing.push("eq_preset");
    }
    missing
}

/// `_gain_entry` (`audio_effects.py:63-67`).
pub fn gain_entry_text(effects: &AudioEffects) -> String {
    EQ_BANDS_HZ
        .iter()
        .zip(effects.eq_bands.iter())
        .map(|(hz, band)| format!("entry({hz},{band:.1})"))
        .collect::<Vec<_>>()
        .join(";")
}

/// `_preamp`'s number, without the `dB` the filter template adds
/// (`audio_effects.py:70-71`).
pub fn preamp_number_text(effects: &AudioEffects) -> String {
    format!("{:.1}", effects.eq_preamp)
}

/// `_preamp` as the `af-command` value takes it: `"-2.0dB"`.
pub fn preamp_text(effects: &AudioEffects) -> String {
    format!("{:.1}dB", effects.eq_preamp)
}

/// `eq_commands` (`audio_effects.py:97-119`): the `af-command`s that move the
/// equalizer where nothing but its bands or preamp changed, or `None` when the
/// whole chain has to be set again.
pub fn eq_commands(was: &AudioEffects, now: &AudioEffects) -> Option<Vec<Vec<String>>> {
    if !(is_eq_on(was) && is_eq_on(now)) {
        return None;
    }
    if was.levelling != now.levelling || was.is_night_mode != now.is_night_mode {
        return None;
    }
    let mut commands = Vec::new();
    if now.eq_preamp != was.eq_preamp {
        commands.push(command(
            PREAMP_LABEL,
            "volume",
            &preamp_text(now),
            PREAMP_TARGET,
        ));
    }
    if now.eq_bands != was.eq_bands {
        commands.push(command(
            EQ_LABEL,
            "gain_entry",
            &gain_entry_text(now),
            EQ_TARGET,
        ));
    }
    Some(commands)
}

fn command(label: &str, property: &str, value: &str, target: &str) -> Vec<String> {
    vec![
        "af-command".to_owned(),
        label.to_owned(),
        property.to_owned(),
        value.to_owned(),
        target.to_owned(),
    ]
}

/// The three options upstream sets for a channel mode and its effects
/// (`player.py:420-451`): `audio-swresample-o`, `af`, `audio-channels`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioChain {
    /// `audio-swresample-o` (empty when the track is not one channel).
    pub audio_swresample_o: String,
    /// The `af` graph (empty when nothing is applied).
    pub af: String,
    /// `audio-channels`: `auto-safe` when mpv mixes, else `stereo`.
    pub audio_channels: String,
    /// Headphones was picked, a surround track was there, and the room filter
    /// could not be used: the UI says so (upstream just plays the plain mix).
    pub headphones_degraded: bool,
    /// Why it is degraded, for the tooltip.
    pub headphones_note: Option<String>,
}

impl AudioChain {
    /// The options in upstream's dict order, as `(name, value)` because mpv is
    /// told them one `set` each.
    pub fn options(&self) -> Vec<(String, String)> {
        vec![
            ("audio-swresample-o".to_owned(), self.audio_swresample_o.clone()),
            ("af".to_owned(), self.af.clone()),
            ("audio-channels".to_owned(), self.audio_channels.clone()),
        ]
    }
}

/// `audio_chain` (`player.py:420-451`) with the capability/room-file inputs
/// injected, so the sofalizer fallback is proved without VLC installed.
pub fn audio_chain(
    mode: AudioChannelMode,
    track_channels: i64,
    effects: Option<&AudioEffects>,
    capabilities: &Capabilities,
    room_file: Option<&str>,
) -> AudioChain {
    let mut audio_filter = String::new();
    let mut degraded = false;
    let mut note = None;

    let pan = match mode {
        AudioChannelMode::Rstereo => Some("c0=c1|c1=c0"),
        AudioChannelMode::Left => Some("c0=c0|c1=c0"),
        AudioChannelMode::Right => Some("c0=c1|c1=c1"),
        AudioChannelMode::Mono => Some("c0=0.5*c0+0.5*c1|c1=0.5*c0+0.5*c1"),
        _ => None,
    };
    if let Some(pan) = pan {
        audio_filter = FROM_STEREO.replace("{}", pan);
    } else if mode == AudioChannelMode::Headphones && track_channels > 2 {
        match room_file {
            Some(path) if capabilities.sofalizer => match escape_lavfi_option_value(path) {
                Some(escaped) => {
                    audio_filter = ROOM_FILTER.replace("{}", &escaped);
                }
                None => {
                    degraded = true;
                    note = Some(
                        "VLC's headphone room file path contains invalid characters; playing the plain stereo mix."
                            .to_owned(),
                    );
                }
            },
            _ => {
                // Upstream's fallback: the plain mix, never silence.
                degraded = true;
                note = Some(if capabilities.sofalizer {
                    "VLC's headphone room file is not available; playing the plain stereo mix."
                        .to_owned()
                } else {
                    "This libmpv has no sofalizer filter; playing the plain stereo mix."
                        .to_owned()
                });
            }
        }
    }

    let is_one_channel = track_channels == 1;
    let is_left_to_mpv = mode == AudioChannelMode::Unset && !is_one_channel;

    let filter = match effects {
        Some(effects) => {
            let mut chain: Vec<String> = Vec::new();
            if !audio_filter.is_empty() {
                chain.push(audio_filter);
            }
            chain.extend(effect_filters(effects, capabilities));
            chain.join(",")
        }
        None => audio_filter,
    };

    AudioChain {
        audio_swresample_o: if is_one_channel {
            ONE_CHANNEL_UP.to_owned()
        } else {
            String::new()
        },
        af: filter,
        audio_channels: if is_left_to_mpv { "auto-safe" } else { "stereo" }.to_owned(),
        headphones_degraded: degraded,
        headphones_note: note,
    }
}

/// The effect state with a preset applied (`AudioEffects.with_preset`,
/// `models/audio_effects.py`): a known preset carries its own preamp and bands;
/// `off` turns the equalizer off but keeps the bands; anything else becomes
/// `custom` with the bands as they are.
pub fn with_preset(effects: &AudioEffects, key: &str) -> AudioEffects {
    let mut next = effects.clone();
    next.eq_preset = key.to_owned();
    if let Some(preset) = preset(key) {
        next.eq_preamp = preset.preamp;
        next.eq_bands = preset.bands.to_vec();
    }
    next
}

/// `with_setting("eq_preset", …)` (`models/audio_effects.py:126-131`): a key
/// that is no preset at all becomes `off`, so a hand-edited playlist cannot
/// turn a stray string into a live equalizer curve.
pub fn with_setting_eq_preset(effects: &AudioEffects, key: &str) -> AudioEffects {
    with_preset(effects, if preset(key).is_some() { key } else { EQ_OFF })
}

/// `with_band` (`models/audio_effects.py`): one band, rounded to 0.1 dB and
/// bound; the preset becomes `custom`.
pub fn with_band(effects: &AudioEffects, index: usize, value: f64) -> AudioEffects {
    let mut next = effects.clone();
    if let Some(band) = next.eq_bands.get_mut(index) {
        *band = round_1(value, EQ_BAND_MIN, EQ_BAND_MAX);
        next.eq_preset = EQ_CUSTOM.to_owned();
    }
    next
}

/// `with_preamp`: one preamp, rounded and bound; the preset becomes `custom`.
pub fn with_preamp(effects: &AudioEffects, value: f64) -> AudioEffects {
    let mut next = effects.clone();
    next.eq_preamp = round_1(value, EQ_PREAMP_MIN, EQ_PREAMP_MAX);
    next.eq_preset = EQ_CUSTOM.to_owned();
    next
}

/// `with_setting` (upstream sets one model field): a `levelling` or
/// `is_night_mode` value, kept as given.
pub fn with_levelling(effects: &AudioEffects, levelling: Levelling) -> AudioEffects {
    let mut next = effects.clone();
    next.levelling = levelling;
    next
}

/// Escapes FFmpeg `lavfi` filter-graph metacharacters in a file path.
/// Returns `None` if the path contains control characters or newlines.
pub fn escape_lavfi_option_value(path: &str) -> Option<String> {
    if path.chars().any(|c| c.is_control()) {
        return None;
    }
    let mut out = String::with_capacity(path.len());
    for ch in path.chars() {
        if matches!(ch, '\\' | '\'' | ':' | ',' | '[' | ']' | ';') {
            out.push('\\');
        }
        out.push(ch);
    }
    Some(out)
}

/// `with_setting` for night mode.
pub fn with_night_mode(effects: &AudioEffects, is_night_mode: bool) -> AudioEffects {
    let mut next = effects.clone();
    next.is_night_mode = is_night_mode;
    next
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_file_metacharacters_are_escaped_and_control_chars_degrade() {
        let escaped = escape_lavfi_option_value(r"/tmp/a:b'c,d[e]f;g\h.sofa").expect("safe");
        assert_eq!(escaped, r"/tmp/a\:b\'c\,d\[e\]f\;g\\h.sofa");
        assert!(escape_lavfi_option_value("/tmp/bad\nfile.sofa").is_none());
        assert!(escape_lavfi_option_value("/tmp/bad\0file.sofa").is_none());

        let caps = Capabilities {
            sofalizer: true,
            ..Capabilities::unknown()
        };
        let chain = audio_chain(
            AudioChannelMode::Headphones,
            6,
            None,
            &caps,
            Some("/tmp/bad\n:gain=99.sofa"),
        );
        assert!(chain.headphones_degraded);
        assert!(!chain.af.contains("gain=99"));
    }
}
