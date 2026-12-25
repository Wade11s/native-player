//! Subtitle properties on mpv: upstream `mpv_player/subtitles.py`, ported
//! formula for formula.
//!
//! mpv draws subtitles into the frame, so what the cell view cuts off would
//! take them with it. Upstream keeps them in the part on show at the same size
//! on screen through `sub-scale`, `sub-pos` and `sub-margin-x`; the oracle
//! (`tests/fixtures/audio_sub/subtitle_mapping_cases.json`, 1,230 cases) pins
//! every value and the order mpv is told them.
//!
//! Values are **strings**, exactly as `set_option` sends them: `sub-scale` is
//! `%.4f`, `sub-pos` is `%.2f`, the margins are Python `round()` (half to
//! even) formatted as integers, and colours use mpv's `#aarrggbb` (alpha
//! first), not the model's `#rrggbb`.

use serde::{Deserialize, Serialize};

use crate::playlist::enums::SubtitleOutline;

use super::model::SubtitleStyle;

/// Files in these carry no byte that isn't ASCII, so mpv would try UTF-8
/// first unless told not to (`subtitles.py:14-16`).
pub const SEVEN_BIT_ENCODINGS: [&str; 3] = ["ISO-2022-CN-EXT", "ISO-2022-JP-2", "ISO-2022-KR"];

/// mpv's sizes assume a picture 720 high (`_VIRTUAL_HEIGHT`).
pub const VIRTUAL_HEIGHT: f64 = 720.0;
/// `_FONT_SIZE` (`subtitles.py:22`): what an untouched mpv looks like.
pub const FONT_SIZE: i64 = 50;
/// `_LEAST_SIZE` (`subtitles.py:24`).
pub const LEAST_SIZE: f64 = 0.1;
/// `_MARGIN_BOTTOM` (`subtitles.py:25`).
pub const MARGIN_BOTTOM: f64 = 34.0;
/// `_MARGIN_SIDES` (`subtitles.py:26`).
pub const MARGIN_SIDES: f64 = 25.0;
/// `_SHADOW_OFFSET` (`subtitles.py:33`).
pub const SHADOW_OFFSET: f64 = 2.5;
/// `_FONT_DEFAULT` (`subtitles.py:35`).
pub const FONT_DEFAULT: &str = "sans-serif";
/// `_NO_COLOR` (`subtitles.py:36`).
pub const NO_COLOR: &str = "#00000000";
/// `SHADOW_OPACITY` (`params/subtitle_style.py:33`).
pub const SHADOW_OPACITY: u8 = 128;
/// `BACKGROUND_OPACITY` (`params/subtitle_style.py:34`).
pub const BACKGROUND_OPACITY: u8 = 255;

/// What of the picture is on show, in shares of it (`SubtitleView`,
/// `subtitles.py:39-48`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SubtitleView {
    /// How far down the part on show reaches, 0..=1.
    pub bottom: f64,
    /// How much of the picture's height is on show, 0..=1.
    pub height: f64,
    /// What the view cuts off each side, in mpv's sizes.
    pub cut_off_each_side: f64,
    /// How many pixels high the raise goes by.
    pub pixels_high: i64,
}

impl Default for SubtitleView {
    fn default() -> Self {
        Self {
            bottom: 1.0,
            height: 1.0,
            cut_off_each_side: 0.0,
            pixels_high: VIRTUAL_HEIGHT as i64,
        }
    }
}

/// What an older libmpv has (`SubtitleLimits`, `subtitles.py:51-60`). `None`
/// for `largest_side_margin` is upstream's `inf`: no cap.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SubtitleLimits {
    /// `sub-outline-size` / `sub-outline-color` exist (0.38 and later).
    pub has_outline_options: bool,
    /// `sub-border-style` exists (0.38 and later).
    pub has_border_style: bool,
    /// `sub-margin-x`'s maximum, when the option has one.
    pub largest_side_margin: Option<f64>,
}

impl Default for SubtitleLimits {
    fn default() -> Self {
        Self {
            has_outline_options: true,
            has_border_style: true,
            largest_side_margin: None,
        }
    }
}

impl SubtitleLimits {
    /// The limits the oracle's case ids name (`subtitle_mapping_cases.json`).
    /// Kept here so both the Rust tests and the TS bridge use one mapping.
    pub fn from_case_id(id: &str) -> Self {
        match id {
            "old_libmpv_037" => Self {
                has_outline_options: false,
                has_border_style: false,
                largest_side_margin: None,
            },
            "margin_capped_100" => Self {
                largest_side_margin: Some(100.0),
                ..Self::default()
            },
            "margin_capped_25" => Self {
                largest_side_margin: Some(25.0),
                ..Self::default()
            },
            "border_style_only_missing" => Self {
                has_border_style: false,
                ..Self::default()
            },
            "outline_options_only_missing" => Self {
                has_outline_options: false,
                ..Self::default()
            },
            _ => Self::default(),
        }
    }
}

/// `subtitle_codepage` (`subtitles.py:78-79`): the three seven-bit ISO-2022
/// sets take a `+` so mpv skips the UTF-8 guess.
pub fn subtitle_codepage(encoding: &str) -> String {
    if SEVEN_BIT_ENCODINGS.contains(&encoding) {
        format!("+{encoding}")
    } else {
        encoding.to_owned()
    }
}

/// `subtitle_view` (`subtitles.py:82-108`).
pub fn subtitle_view(
    source: [i64; 4],
    source_size: [i64; 2],
    frame_size: [i64; 2],
    full_height: i64,
) -> SubtitleView {
    let [source_w, source_h] = source_size;
    let [frame_w, frame_h] = frame_size;
    let [_, y, width, height] = source;

    // A zero-sized picture is no picture; upstream would divide by zero and
    // the caller has nothing to show, so the untouched default is the honest
    // answer instead of an infinity that mpv would refuse.
    if source_w == 0 || source_h == 0 || frame_h == 0 {
        return SubtitleView::default();
    }

    let width_on_show = (width as f64 / source_w as f64).min(1.0);

    SubtitleView {
        bottom: ((y + height) as f64 / source_h as f64).min(1.0),
        height: (height as f64 / source_h as f64).min(1.0),
        cut_off_each_side: (1.0 - width_on_show) / 2.0 * VIRTUAL_HEIGHT * frame_w as f64
            / frame_h as f64,
        pixels_high: full_height.max(frame_h),
    }
}

/// Python's `round()`: half to even. Rust's `f64::round` is half away from
/// zero, which would put `sub-margin-x` one pixel off on a tie.
pub fn round_half_even(value: f64) -> i64 {
    if !value.is_finite() {
        return 0;
    }
    value.round_ties_even() as i64
}

/// `_OUTLINE_SIZES` (`subtitles.py:27-32`).
pub fn outline_size(outline: SubtitleOutline) -> i64 {
    match outline {
        SubtitleOutline::None => 0,
        SubtitleOutline::Thin => 1,
        SubtitleOutline::Normal => 2,
        SubtitleOutline::Thick => 3,
    }
}

/// `_with_opacity` (`subtitles.py:160-163`): mpv spells a colour with its
/// alpha first, `#aarrggbb`.
pub fn with_opacity(color: &str, opacity: u8) -> String {
    format!("#{opacity:02X}{}", color.strip_prefix('#').unwrap_or(color))
}

/// `subtitle_options` (`subtitles.py:111-157`) as an ordered list, because mpv
/// is told them one `set` each in this order (the oracle's `option_order`).
///
/// The older-libmpv renames keep their place: `sub-outline-size` becomes
/// `sub-border-size` where it appeared, and `sub-border-style` is dropped.
pub fn subtitle_options(
    style: &SubtitleStyle,
    view: &SubtitleView,
    limits: &SubtitleLimits,
) -> Vec<(String, String)> {
    let size = (style.size as f64 / 100.0).max(LEAST_SIZE);
    let scale = size * view.height;
    let raised = style.margin as f64 / view.pixels_high as f64 * view.height;
    let position = (view.bottom - raised).max(0.0) * 100.0;
    let side_margin =
        (MARGIN_SIDES * view.height + view.cut_off_each_side) / scale;
    let capped = match limits.largest_side_margin {
        Some(maximum) => side_margin.min(maximum),
        None => side_margin,
    };

    let mut options: Vec<(String, String)> = vec![
        (
            "sub-font".to_owned(),
            if style.font.is_empty() {
                FONT_DEFAULT.to_owned()
            } else {
                style.font.clone()
            },
        ),
        ("sub-font-size".to_owned(), FONT_SIZE.to_string()),
        ("sub-scale".to_owned(), format!("{scale:.4}")),
        ("sub-color".to_owned(), style.color.clone()),
        (
            "sub-bold".to_owned(),
            if style.bold { "yes" } else { "no" }.to_owned(),
        ),
        (
            "sub-outline-size".to_owned(),
            outline_size(style.outline).to_string(),
        ),
        ("sub-outline-color".to_owned(), style.outline_color.clone()),
        (
            "sub-shadow-offset".to_owned(),
            if style.shadow {
                format!("{SHADOW_OFFSET}")
            } else {
                "0".to_owned()
            },
        ),
        (
            "sub-shadow-color".to_owned(),
            with_opacity(&style.shadow_color, SHADOW_OPACITY),
        ),
        (
            "sub-border-style".to_owned(),
            if style.background {
                "background-box"
            } else {
                "outline-and-shadow"
            }
            .to_owned(),
        ),
        (
            "sub-back-color".to_owned(),
            if style.background {
                with_opacity(&style.background_color, BACKGROUND_OPACITY)
            } else {
                NO_COLOR.to_owned()
            },
        ),
        (
            "sub-margin-x".to_owned(),
            round_half_even(capped).to_string(),
        ),
        (
            "sub-margin-y".to_owned(),
            round_half_even(MARGIN_BOTTOM / size).to_string(),
        ),
        ("sub-pos".to_owned(), format!("{position:.2}")),
    ];

    if !limits.has_outline_options {
        // Upstream renames the two entries to their 0.37 names with
        // `options["sub-border-size"] = options.pop("sub-outline-size")`
        // (`subtitles.py:150-152`): a pop removes them and the assignment
        // appends them, so both move to the end of the order — which the
        // oracle's `option_order` proves.
        options.retain(|(name, _)| {
            !matches!(name.as_str(), "sub-outline-size" | "sub-outline-color")
        });
        options.push((
            "sub-border-size".to_owned(),
            outline_size(style.outline).to_string(),
        ));
        options.push((
            "sub-border-color".to_owned(),
            style.outline_color.clone(),
        ));
    }

    if !limits.has_border_style {
        options.retain(|(name, _)| name != "sub-border-style");
    }

    options
}

/// A subtitle encoding choice, as upstream's `subtitle_encoding.py` dialog
/// lists it (`params/subtitle_encodings.py`), in that order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncodingChoice {
    /// The value stored in `Video.subtitle_encoding` (`""` = leave it alone).
    pub value: &'static str,
    /// The label the dialog shows.
    pub label: &'static str,
}

/// `DEFAULT_ENCODING`: nothing named, so mpv works it out (`""`).
pub const DEFAULT_ENCODING: &str = "";

/// `SUBTITLE_ENCODINGS`, transcribed from upstream in its table order.
pub const SUBTITLE_ENCODINGS: &[EncodingChoice] = &[
    EncodingChoice { value: "", label: "Default" },
    EncodingChoice { value: "UTF-8", label: "Universal (UTF-8)" },
    EncodingChoice { value: "UTF-16", label: "Universal (UTF-16)" },
    EncodingChoice { value: "UTF-16BE", label: "Universal (big endian UTF-16)" },
    EncodingChoice { value: "UTF-16LE", label: "Universal (little endian UTF-16)" },
    EncodingChoice { value: "GB18030", label: "Universal, Chinese (GB18030)" },
    EncodingChoice { value: "ISO-8859-15", label: "Western European (Latin-9)" },
    EncodingChoice { value: "Windows-1252", label: "Western European (Windows-1252)" },
    EncodingChoice { value: "IBM850", label: "Western European (IBM 00850)" },
    EncodingChoice { value: "ISO-8859-2", label: "Eastern European (Latin-2)" },
    EncodingChoice { value: "Windows-1250", label: "Eastern European (Windows-1250)" },
    EncodingChoice { value: "ISO-8859-3", label: "Esperanto (Latin-3)" },
    EncodingChoice { value: "ISO-8859-10", label: "Nordic (Latin-6)" },
    EncodingChoice { value: "Windows-1251", label: "Cyrillic (Windows-1251)" },
    EncodingChoice { value: "KOI8-R", label: "Russian (KOI8-R)" },
    EncodingChoice { value: "KOI8-U", label: "Ukrainian (KOI8-U)" },
    EncodingChoice { value: "ISO-8859-6", label: "Arabic (ISO 8859-6)" },
    EncodingChoice { value: "Windows-1256", label: "Arabic (Windows-1256)" },
    EncodingChoice { value: "ISO-8859-7", label: "Greek (ISO 8859-7)" },
    EncodingChoice { value: "Windows-1253", label: "Greek (Windows-1253)" },
    EncodingChoice { value: "ISO-8859-8", label: "Hebrew (ISO 8859-8)" },
    EncodingChoice { value: "Windows-1255", label: "Hebrew (Windows-1255)" },
    EncodingChoice { value: "ISO-8859-9", label: "Turkish (ISO 8859-9)" },
    EncodingChoice { value: "Windows-1254", label: "Turkish (Windows-1254)" },
    EncodingChoice { value: "ISO-8859-11", label: "Thai (TIS 620-2533/ISO 8859-11)" },
    EncodingChoice { value: "Windows-874", label: "Thai (Windows-874)" },
    EncodingChoice { value: "ISO-8859-13", label: "Baltic (Latin-7)" },
    EncodingChoice { value: "Windows-1257", label: "Baltic (Windows-1257)" },
    EncodingChoice { value: "ISO-8859-14", label: "Celtic (Latin-8)" },
    EncodingChoice { value: "ISO-8859-16", label: "South-Eastern European (Latin-10)" },
    EncodingChoice { value: "ISO-2022-CN-EXT", label: "Simplified Chinese (ISO-2022-CN-EXT)" },
    EncodingChoice { value: "EUC-CN", label: "Simplified Chinese Unix (EUC-CN)" },
    EncodingChoice { value: "ISO-2022-JP-2", label: "Japanese (7-bits JIS/ISO-2022-JP-2)" },
    EncodingChoice { value: "EUC-JP", label: "Japanese Unix (EUC-JP)" },
    EncodingChoice { value: "Shift_JIS", label: "Japanese (Shift JIS)" },
    EncodingChoice { value: "CP949", label: "Korean (EUC-KR/CP949)" },
    EncodingChoice { value: "ISO-2022-KR", label: "Korean (ISO-2022-KR)" },
    EncodingChoice { value: "Big5", label: "Traditional Chinese (Big5)" },
    EncodingChoice { value: "EUC-TW", label: "Traditional Chinese Unix (EUC-TW)" },
    EncodingChoice { value: "Big5-HKSCS", label: "Hong-Kong Supplementary (HKSCS)" },
    EncodingChoice { value: "Windows-1258", label: "Vietnamese (Windows-1258)" },
];

/// Python's `str(float)` for a delay in seconds.
///
/// Upstream sends `str(delay_ms / 1000)` (`widgets/video_frame_mpv.py:710`),
/// which prints `-3.0` and `0.05`, never `-3` or `5e-02`. Every legal delay is
/// an integer number of milliseconds, so the shortest Rust rendering plus a
/// `.0` on an integral value is exactly Python's.
pub fn delay_seconds_text(delay_ms: i64) -> String {
    let seconds = delay_ms as f64 / 1000.0;
    let text = format!("{seconds}");
    if text.contains('.') || text.contains('e') || text.contains('E') {
        text
    } else {
        format!("{text}.0")
    }
}
