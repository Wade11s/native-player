//! The marks a cell keeps with its controls gone (P1.6, issue #12), ported
//! from upstream `widgets/video_overlay.py:1242-1300` (`_status_marks`) and
//! `1324-1337` (`_is_spinner_wanted`).
//!
//! Each mark has one documented trigger, cited per kind in
//! [`active_marks`], and only the kinds the playlist turns on
//! (`overlay_marks_shown`) are offered. They come back in upstream's display
//! order, from the left.
//!
//! [`has_trace`] answers the other half of the question: whether anything is
//! left to show once the controls go — the position line, a mark, the active
//! cell's border, or the buffering spinner. Upstream asks exactly this before
//! putting an overlay away (`video_block.py:984-1005`, `1324-1337`), so a
//! cell with none of them is hidden completely rather than left as an empty
//! transparent layer.

use serde::{Deserialize, Serialize};

use super::rules::{OverlayMark, OverlayRules};
use crate::geometry::arith::round_i64;

/// What the cell under the overlay shows, which says what it offers
/// (`video_overlay.py:153-171`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayMode {
    /// A video: play, the bar, the time and the sound.
    Video,
    /// Stopped: a way to play it.
    Stopped,
    /// Still loading: a way to stop it (and the spinner).
    Loading,
    /// Another on its way, the last picture kept a moment.
    Held,
    /// Failed: try again, more about why, and on to the next.
    Error,
}

impl OverlayMode {
    /// The string the shell and the bridge use.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Stopped => "stopped",
            Self::Loading => "loading",
            Self::Held => "held",
            Self::Error => "error",
        }
    }

    /// The mode a string names.
    pub fn parse(text: &str) -> Option<Self> {
        for mode in [Self::Video, Self::Stopped, Self::Loading, Self::Held, Self::Error] {
            if mode.as_str() == text {
                return Some(mode);
            }
        }
        None
    }
}

/// One mark to draw: which kind, and the text that goes with it (empty for
/// the kinds upstream draws as an icon alone).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusMark {
    /// The kind (also the settings key it is turned on by).
    pub kind: OverlayMark,
    /// What it reads, e.g. `"1.5x"`, `"Zoom 2x"`, `"120%"`, `"Live"`.
    pub text: String,
}

/// Everything about the cell's video the marks are read from — the fields of
/// upstream's `OverlayBlock` that `_status_marks` touches, as plain values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CellMarkState {
    /// What the cell shows ([`OverlayMode`]); marks only exist over a video.
    pub mode: OverlayMode,
    /// Playing (`not play_pause_button.is_off`).
    pub is_playing: bool,
    /// The play/pause button applies (a still image is still pausable).
    pub is_pausable: bool,
    /// Audible and not muted (`_volume_button_wanted and not volume_button.is_off`).
    pub is_heard: bool,
    /// The volume multiplier (`1.0` is 100 %, `volume_max` may allow more).
    pub volume: f64,
    /// A live stream.
    pub is_live: bool,
    /// The playback rate (`1.0` is normal).
    pub rate: f64,
    /// The picture's zoom (`1.0` is the fit).
    pub zoom: f64,
    /// The audio or subtitle offset as it reads (`"+0:03"`), empty for none.
    pub sync_offset: String,
    /// The A-B loop's start, in percent.
    pub loop_start: f64,
    /// The A-B loop's end, in percent (100 is the end of the video).
    pub loop_end: f64,
    /// Audio effects on (evened out, night mode, the equalizer).
    pub has_effects: bool,
    /// Where in its list the cell is (`"3/12"`), when the button is wanted.
    pub list_place: Option<String>,
}

impl Default for CellMarkState {
    fn default() -> Self {
        Self {
            mode: OverlayMode::Video,
            is_playing: true,
            is_pausable: true,
            is_heard: false,
            volume: 1.0,
            is_live: false,
            rate: 1.0,
            zoom: 1.0,
            sync_offset: String::new(),
            loop_start: 0.0,
            loop_end: 100.0,
            has_effects: false,
            list_place: None,
        }
    }
}

/// The marks this cell shows with its controls gone, in display order
/// (upstream `_status_marks`, `video_overlay.py:1242-1300`).
///
/// Empty when the playlist leaves marks off (`overlay_marks`, asked first at
/// `video_overlay.py:1305`) or when the cell is not showing a video
/// (`1245-1246`).
pub fn active_marks(state: &CellMarkState, rules: &OverlayRules) -> Vec<StatusMark> {
    if !rules.is_marks || state.mode != OverlayMode::Video {
        return Vec::new();
    }

    let mut marks = Vec::new();

    // Paused: a pausable video whose play/pause button is off (not playing).
    if rules.has_mark(OverlayMark::Paused) && state.is_pausable && !state.is_playing {
        marks.push(StatusMark {
            kind: OverlayMark::Paused,
            text: String::new(),
        });
    }

    // Loud replaces sound on above 100 %, where it is heard (upstream asks
    // `round(self._volume, 2) > 1`, `video_overlay.py:1261-1263`).
    let is_loud = state.is_heard && round_to_places(state.volume, 2) > 1.0;
    if is_loud && rules.has_mark(OverlayMark::Loud) {
        marks.push(StatusMark {
            kind: OverlayMark::Loud,
            text: format!("{}%", round_i64(state.volume * 100.0)),
        });
    } else if state.is_heard && rules.has_mark(OverlayMark::SoundOn) {
        marks.push(StatusMark {
            kind: OverlayMark::SoundOn,
            text: String::new(),
        });
    }

    if state.is_live && rules.has_mark(OverlayMark::Live) {
        marks.push(StatusMark {
            kind: OverlayMark::Live,
            text: "Live".to_owned(),
        });
    }

    // A live stream has no speed of its own to show.
    if state.rate != 1.0 && !state.is_live && rules.has_mark(OverlayMark::Speed) {
        marks.push(StatusMark {
            kind: OverlayMark::Speed,
            text: format!("{}x", format_g(state.rate)),
        });
    }

    let zoom = round_to_places(state.zoom, 2);
    if zoom != 1.0 && rules.has_mark(OverlayMark::Zoomed) {
        marks.push(StatusMark {
            kind: OverlayMark::Zoomed,
            text: format!("Zoom {}x", format_g(zoom)),
        });
    }

    if !state.sync_offset.is_empty() && rules.has_mark(OverlayMark::SyncOffset) {
        marks.push(StatusMark {
            kind: OverlayMark::SyncOffset,
            text: state.sync_offset.clone(),
        });
    }

    let is_looped = state.loop_start > 0.0 || state.loop_end < 100.0;
    if is_looped && rules.has_mark(OverlayMark::Loop) {
        marks.push(StatusMark {
            kind: OverlayMark::Loop,
            text: "Loop".to_owned(),
        });
    }

    if state.has_effects && rules.has_mark(OverlayMark::Effects) {
        marks.push(StatusMark {
            kind: OverlayMark::Effects,
            text: String::new(),
        });
    }

    if let Some(place) = &state.list_place {
        if rules.has_mark(OverlayMark::ListPlace) {
            marks.push(StatusMark {
                kind: OverlayMark::ListPlace,
                text: place.clone(),
            });
        }
    }

    marks
}

/// What decides whether anything stays of an overlay with its controls gone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TraceState {
    /// What the cell shows ([`OverlayMode`]). `_is_line_shown_alone` draws the
    /// line only over a video (`video_overlay.py:1228-1237`).
    pub mode: OverlayMode,
    /// The cell is the active one (`_is_border_wanted`, `1239-1241`).
    pub is_active: bool,
    /// Where the video is, in milliseconds (`_is_line_shown_alone` needs a
    /// length and no still text).
    pub position_ms: i64,
    /// How long the video is, in milliseconds (`0`: none yet, e.g. a stop).
    pub length_ms: i64,
    /// A still image's text, or another overlay caption over the picture.
    pub still_text: Option<String>,
    /// The buffering spinner is wanted (time standing still while playing).
    pub is_waiting: bool,
}

impl Default for TraceState {
    fn default() -> Self {
        Self {
            mode: OverlayMode::Video,
            is_active: false,
            position_ms: 0,
            length_ms: 0,
            still_text: None,
            is_waiting: false,
        }
    }
}

/// Whether the position line is wanted on its own
/// (`_is_line_shown_alone`, `video_overlay.py:1228-1237`): only over a video,
/// with a length and no still text. A stopped, held or failed cell that still
/// reports a stale length shows no line, exactly as upstream's
/// `self._mode is OverlayMode.VIDEO` has it. `has_trace` reads this function,
/// so the mode gate reaches it the way upstream's `has_trace` reads its own
/// `_is_line_shown_alone` (`video_overlay.py:1301-1322`).
pub fn is_line_shown_alone(rules: &OverlayRules, trace: &TraceState) -> bool {
    rules.is_line
        && trace.mode == OverlayMode::Video
        && trace.length_ms > 0
        && trace.still_text.is_none()
}

/// Whether the active cell's border is wanted
/// (`_is_border_wanted`, `video_overlay.py:1276-1278`).
pub fn is_border_wanted(rules: &OverlayRules, trace: &TraceState) -> bool {
    rules.is_border && trace.is_active
}

/// Anything left to show with the controls gone
/// (`video_overlay.py:1314-1317`): the line, a mark, the border, or the
/// spinner. When false the cell's overlay is hidden completely.
pub fn has_trace(rules: &OverlayRules, trace: &TraceState, marks: &[StatusMark]) -> bool {
    is_line_shown_alone(rules, trace)
        || !marks.is_empty()
        || is_border_wanted(rules, trace)
        || trace.is_waiting
}

/// Python's `round(value, places)` for a value it is used on (upstream
/// `round(self._zoom, 2)`).
fn round_to_places(value: f64, places: i32) -> f64 {
    let factor = 10f64.powi(places);
    round_i64(value * factor) as f64 / factor
}

/// Python's `f"{value:g}"` for the range rates and zooms live in: the nearest
/// six significant digits with trailing zeros taken off (`2.0` → `"2"`,
/// `1.5` → `"1.5"`, `0.25` → `"0.25"`).
pub fn format_g(value: f64) -> String {
    if value == value.trunc() && value.abs() < 1e6 {
        return format!("{}", value as i64);
    }

    let mut text = format!("{value:.6}");
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }

    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::rules::OverlaySettings;

    fn rules_with_marks() -> OverlayRules {
        OverlayRules::from_settings(&OverlaySettings {
            overlay_marks: true,
            overlay_marks_shown: OverlayMark::ALL.to_vec(),
            ..OverlaySettings::default()
        })
    }

    #[test]
    fn marks_are_off_by_default() {
        let state = CellMarkState {
            is_playing: false,
            ..CellMarkState::default()
        };

        assert!(active_marks(&state, &OverlayRules::default()).is_empty());
    }

    #[test]
    fn a_paused_video_is_marked_paused() {
        let rules = rules_with_marks();
        let state = CellMarkState {
            is_playing: false,
            ..CellMarkState::default()
        };

        assert_eq!(
            active_marks(&state, &rules),
            vec![StatusMark {
                kind: OverlayMark::Paused,
                text: String::new()
            }]
        );
    }

    #[test]
    fn a_picture_that_is_not_pausable_is_not_marked_paused() {
        let rules = rules_with_marks();
        let state = CellMarkState {
            is_playing: false,
            is_pausable: false,
            ..CellMarkState::default()
        };

        assert!(active_marks(&state, &rules).is_empty());
    }

    #[test]
    fn loud_replaces_sound_on_above_one_hundred_percent() {
        let rules = rules_with_marks();
        let heard = CellMarkState {
            is_heard: true,
            ..CellMarkState::default()
        };
        assert_eq!(
            active_marks(&heard, &rules)[0],
            StatusMark {
                kind: OverlayMark::SoundOn,
                text: String::new()
            }
        );

        for (volume, text) in [(1.5, "150%"), (2.0, "200%"), (1.204, "120%")] {
            let loud = CellMarkState {
                volume,
                ..heard.clone()
            };
            let marks = active_marks(&loud, &rules);
            assert_eq!(marks.len(), 1, "volume {volume}");
            assert_eq!(marks[0].kind, OverlayMark::Loud);
            assert_eq!(marks[0].text, text);
        }

        // Exactly 100 % is not loud: sound on, as upstream's `round(v, 2) > 1`.
        let full = CellMarkState {
            volume: 1.0,
            ..heard.clone()
        };
        assert_eq!(active_marks(&full, &rules)[0].kind, OverlayMark::SoundOn);

        // Muted is neither.
        let muted = CellMarkState {
            is_heard: false,
            volume: 1.5,
            ..CellMarkState::default()
        };
        assert!(active_marks(&muted, &rules).is_empty());
    }

    #[test]
    fn speed_zoom_loop_effects_and_place_are_marked() {
        let rules = rules_with_marks();
        let state = CellMarkState {
            rate: 1.5,
            zoom: 2.0,
            loop_start: 10.0,
            loop_end: 90.0,
            has_effects: true,
            list_place: Some("3/12".to_owned()),
            ..CellMarkState::default()
        };

        let marks: Vec<String> = active_marks(&state, &rules)
            .into_iter()
            .map(|mark| format!("{}:{}", mark.kind, mark.text))
            .collect();

        assert_eq!(
            marks,
            vec![
                "speed:1.5x".to_owned(),
                "zoomed:Zoom 2x".to_owned(),
                "loop:Loop".to_owned(),
                "effects:".to_owned(),
                "list_place:3/12".to_owned()
            ]
        );
    }

    #[test]
    fn a_live_stream_marks_live_and_never_a_speed() {
        let rules = rules_with_marks();
        let state = CellMarkState {
            is_live: true,
            rate: 2.0,
            ..CellMarkState::default()
        };

        assert_eq!(
            active_marks(&state, &rules),
            vec![StatusMark {
                kind: OverlayMark::Live,
                text: "Live".to_owned()
            }]
        );
    }

    #[test]
    fn a_sync_offset_is_marked_with_its_text() {
        let rules = rules_with_marks();
        let state = CellMarkState {
            sync_offset: "+0:03".to_owned(),
            ..CellMarkState::default()
        };

        assert_eq!(active_marks(&state, &rules)[0].text, "+0:03");
    }

    #[test]
    fn a_cell_not_over_a_video_has_no_marks() {
        let rules = rules_with_marks();
        let state = CellMarkState {
            mode: OverlayMode::Error,
            is_playing: false,
            ..CellMarkState::default()
        };

        assert!(active_marks(&state, &rules).is_empty());
    }

    #[test]
    fn marks_follow_the_playlists_order_not_the_settings_order() {
        let rules = OverlayRules::from_settings(&OverlaySettings {
            overlay_marks: true,
            overlay_marks_shown: vec![OverlayMark::ListPlace, OverlayMark::Paused],
            ..OverlaySettings::default()
        });
        let state = CellMarkState {
            is_playing: false,
            list_place: Some("1/2".to_owned()),
            ..CellMarkState::default()
        };

        let kinds: Vec<OverlayMark> = active_marks(&state, &rules)
            .into_iter()
            .map(|mark| mark.kind)
            .collect();

        assert_eq!(kinds, vec![OverlayMark::Paused, OverlayMark::ListPlace]);
    }

    #[test]
    fn a_trace_survives_only_while_something_is_left_to_show() {
        let rules = OverlayRules::from_settings(&OverlaySettings {
            overlay_marks: true,
            overlay_line: true,
            show_overlay_border: true,
            ..OverlaySettings::default()
        });
        let trace = TraceState {
            length_ms: 60_000,
            position_ms: 1_000,
            ..TraceState::default()
        };

        // The line alone keeps it: `is_line` and a length.
        assert!(has_trace(&rules, &trace, &[]));
        // No length (a stopped cell): no line.
        assert!(!has_trace(&rules, &TraceState::default(), &[]));
        // A still text replaces the line.
        let still = TraceState {
            still_text: Some("A picture".to_owned()),
            ..trace.clone()
        };
        assert!(!has_trace(&rules, &still, &[]));
        // A mark keeps it, whoever the cell is.
        let marks = vec![StatusMark {
            kind: OverlayMark::Paused,
            text: String::new(),
        }];
        let none = OverlayRules::from_settings(&OverlaySettings::default());
        assert!(has_trace(&none, &TraceState::default(), &marks));
        // The spinner keeps it.
        let waiting = TraceState {
            is_waiting: true,
            ..TraceState::default()
        };
        assert!(has_trace(&none, &waiting, &[]));
        // And the active border, when the playlist shows it.
        let active = TraceState {
            is_active: true,
            ..TraceState::default()
        };
        assert!(has_trace(&rules, &active, &[]));
    }

    #[test]
    fn the_line_shows_alone_only_over_a_video() {
        // `_is_line_shown_alone` (`video_overlay.py:1228-1237`): the line is
        // `overlay_line` and a length and no still text **and** the cell is a
        // video; a stopped, held or failed cell with a stale length shows none.
        let rules = OverlayRules::from_settings(&OverlaySettings {
            overlay_line: true,
            ..OverlaySettings::default()
        });

        for mode in [
            OverlayMode::Stopped,
            OverlayMode::Loading,
            OverlayMode::Held,
            OverlayMode::Error,
        ] {
            let trace = TraceState {
                mode,
                position_ms: 1_000,
                length_ms: 60_000,
                ..TraceState::default()
            };
            assert!(!is_line_shown_alone(&rules, &trace), "{mode:?}");
            // And the trace does not keep the cell on the strength of a line
            // upstream would not draw either.
            assert!(!has_trace(&rules, &trace, &[]), "{mode:?}");
        }

        let video = TraceState {
            mode: OverlayMode::Video,
            position_ms: 1_000,
            length_ms: 60_000,
            ..TraceState::default()
        };
        assert!(is_line_shown_alone(&rules, &video));
        assert!(has_trace(&rules, &video, &[]));
    }

    #[test]
    fn general_number_formatting_matches_python() {
        for (value, text) in [
            (1.0, "1"),
            (2.0, "2"),
            (1.5, "1.5"),
            (0.25, "0.25"),
            (0.2, "0.2"),
            (12.0, "12"),
            (1.25, "1.25"),
        ] {
            assert_eq!(format_g(value), text, "value {value}");
        }
    }
}
