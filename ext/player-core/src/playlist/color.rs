//! Colours as upstream writes them: the CSS name, else short hex.
//!
//! `Video.color` and `video_defaults.color` are `pydantic_extra_types.color.Color`,
//! whose JSON form is `str(Color)` → `as_named(fallback=True)`: the CSS3 name
//! when the RGB triple is one of the 138 named colours, otherwise short hex
//! (`#123` for `#112233`), and hex with alpha when the colour has one
//! (`Color` only reaches a name when it has no alpha). Verified by the oracle
//! fixtures: input `"#ffffff"` is written back as `"white"`, `"#ff0000"` as
//! `"red"`.
//!
//! Parsing accepts what upstream accepts for the shapes a playlist actually
//! holds: named colours (147 spellings, `grey`/`gray` and `aqua`/`cyan`
//! among them) and hex in 3/4/6/8 digits with an optional `#` or `0x`, plus
//! `rgb()`/`rgba()` in its integer form. Anything else is rejected, as
//! upstream rejects it.
//!
//! The tables below are generated from `pydantic_extra_types.color` itself
//! (`COLORS_BY_VALUE` and `COLORS_BY_NAME`) — never typed by hand.

/// The RGB triple (no alpha) each CSS colour name stands for.
const NAME_TO_RGB: &[(&str, &str)] = &[
    ("aliceblue", "#f0f8ff"),
    ("antiquewhite", "#faebd7"),
    ("aqua", "#00ffff"),
    ("aquamarine", "#7fffd4"),
    ("azure", "#f0ffff"),
    ("beige", "#f5f5dc"),
    ("bisque", "#ffe4c4"),
    ("black", "#000000"),
    ("blanchedalmond", "#ffebcd"),
    ("blue", "#0000ff"),
    ("blueviolet", "#8a2be2"),
    ("brown", "#a52a2a"),
    ("burlywood", "#deb887"),
    ("cadetblue", "#5f9ea0"),
    ("chartreuse", "#7fff00"),
    ("chocolate", "#d2691e"),
    ("coral", "#ff7f50"),
    ("cornflowerblue", "#6495ed"),
    ("cornsilk", "#fff8dc"),
    ("crimson", "#dc143c"),
    ("cyan", "#00ffff"),
    ("darkblue", "#00008b"),
    ("darkcyan", "#008b8b"),
    ("darkgoldenrod", "#b8860b"),
    ("darkgray", "#a9a9a9"),
    ("darkgreen", "#006400"),
    ("darkgrey", "#a9a9a9"),
    ("darkkhaki", "#bdb76b"),
    ("darkmagenta", "#8b008b"),
    ("darkolivegreen", "#556b2f"),
    ("darkorange", "#ff8c00"),
    ("darkorchid", "#9932cc"),
    ("darkred", "#8b0000"),
    ("darksalmon", "#e9967a"),
    ("darkseagreen", "#8fbc8f"),
    ("darkslateblue", "#483d8b"),
    ("darkslategray", "#2f4f4f"),
    ("darkslategrey", "#2f4f4f"),
    ("darkturquoise", "#00ced1"),
    ("darkviolet", "#9400d3"),
    ("deeppink", "#ff1493"),
    ("deepskyblue", "#00bfff"),
    ("dimgray", "#696969"),
    ("dimgrey", "#696969"),
    ("dodgerblue", "#1e90ff"),
    ("firebrick", "#b22222"),
    ("floralwhite", "#fffaf0"),
    ("forestgreen", "#228b22"),
    ("fuchsia", "#ff00ff"),
    ("gainsboro", "#dcdcdc"),
    ("ghostwhite", "#f8f8ff"),
    ("gold", "#ffd700"),
    ("goldenrod", "#daa520"),
    ("gray", "#808080"),
    ("green", "#008000"),
    ("greenyellow", "#adff2f"),
    ("grey", "#808080"),
    ("honeydew", "#f0fff0"),
    ("hotpink", "#ff69b4"),
    ("indianred", "#cd5c5c"),
    ("indigo", "#4b0082"),
    ("ivory", "#fffff0"),
    ("khaki", "#f0e68c"),
    ("lavender", "#e6e6fa"),
    ("lavenderblush", "#fff0f5"),
    ("lawngreen", "#7cfc00"),
    ("lemonchiffon", "#fffacd"),
    ("lightblue", "#add8e6"),
    ("lightcoral", "#f08080"),
    ("lightcyan", "#e0ffff"),
    ("lightgoldenrodyellow", "#fafad2"),
    ("lightgray", "#d3d3d3"),
    ("lightgreen", "#90ee90"),
    ("lightgrey", "#d3d3d3"),
    ("lightpink", "#ffb6c1"),
    ("lightsalmon", "#ffa07a"),
    ("lightseagreen", "#20b2aa"),
    ("lightskyblue", "#87cefa"),
    ("lightslategray", "#778899"),
    ("lightslategrey", "#778899"),
    ("lightsteelblue", "#b0c4de"),
    ("lightyellow", "#ffffe0"),
    ("lime", "#00ff00"),
    ("limegreen", "#32cd32"),
    ("linen", "#faf0e6"),
    ("magenta", "#ff00ff"),
    ("maroon", "#800000"),
    ("mediumaquamarine", "#66cdaa"),
    ("mediumblue", "#0000cd"),
    ("mediumorchid", "#ba55d3"),
    ("mediumpurple", "#9370db"),
    ("mediumseagreen", "#3cb371"),
    ("mediumslateblue", "#7b68ee"),
    ("mediumspringgreen", "#00fa9a"),
    ("mediumturquoise", "#48d1cc"),
    ("mediumvioletred", "#c71585"),
    ("midnightblue", "#191970"),
    ("mintcream", "#f5fffa"),
    ("mistyrose", "#ffe4e1"),
    ("moccasin", "#ffe4b5"),
    ("navajowhite", "#ffdead"),
    ("navy", "#000080"),
    ("oldlace", "#fdf5e6"),
    ("olive", "#808000"),
    ("olivedrab", "#6b8e23"),
    ("orange", "#ffa500"),
    ("orangered", "#ff4500"),
    ("orchid", "#da70d6"),
    ("palegoldenrod", "#eee8aa"),
    ("palegreen", "#98fb98"),
    ("paleturquoise", "#afeeee"),
    ("palevioletred", "#db7093"),
    ("papayawhip", "#ffefd5"),
    ("peachpuff", "#ffdab9"),
    ("peru", "#cd853f"),
    ("pink", "#ffc0cb"),
    ("plum", "#dda0dd"),
    ("powderblue", "#b0e0e6"),
    ("purple", "#800080"),
    ("red", "#ff0000"),
    ("rosybrown", "#bc8f8f"),
    ("royalblue", "#4169e1"),
    ("saddlebrown", "#8b4513"),
    ("salmon", "#fa8072"),
    ("sandybrown", "#f4a460"),
    ("seagreen", "#2e8b57"),
    ("seashell", "#fff5ee"),
    ("sienna", "#a0522d"),
    ("silver", "#c0c0c0"),
    ("skyblue", "#87ceeb"),
    ("slateblue", "#6a5acd"),
    ("slategray", "#708090"),
    ("slategrey", "#708090"),
    ("snow", "#fffafa"),
    ("springgreen", "#00ff7f"),
    ("steelblue", "#4682b4"),
    ("tan", "#d2b48c"),
    ("teal", "#008080"),
    ("thistle", "#d8bfd8"),
    ("tomato", "#ff6347"),
    ("turquoise", "#40e0d0"),
    ("violet", "#ee82ee"),
    ("wheat", "#f5deb3"),
    ("white", "#ffffff"),
    ("whitesmoke", "#f5f5f5"),
    ("yellow", "#ffff00"),
    ("yellowgreen", "#9acd32"),
];
/// The name a colour without alpha is written as: upstream's
/// `COLORS_BY_VALUE` (where two names share a triple, the later one
/// alphabetically wins, so `#00ffff` is `cyan`, not `aqua`).
/// The value is the `#rrggbb` hex.
const RGB_TO_NAME: &[(&str, &str)] = &[
    ("#000000", "black"),
    ("#000080", "navy"),
    ("#00008b", "darkblue"),
    ("#0000cd", "mediumblue"),
    ("#0000ff", "blue"),
    ("#006400", "darkgreen"),
    ("#008000", "green"),
    ("#008080", "teal"),
    ("#008b8b", "darkcyan"),
    ("#00bfff", "deepskyblue"),
    ("#00ced1", "darkturquoise"),
    ("#00fa9a", "mediumspringgreen"),
    ("#00ff00", "lime"),
    ("#00ff7f", "springgreen"),
    ("#00ffff", "cyan"),
    ("#191970", "midnightblue"),
    ("#1e90ff", "dodgerblue"),
    ("#20b2aa", "lightseagreen"),
    ("#228b22", "forestgreen"),
    ("#2e8b57", "seagreen"),
    ("#2f4f4f", "darkslategrey"),
    ("#32cd32", "limegreen"),
    ("#3cb371", "mediumseagreen"),
    ("#40e0d0", "turquoise"),
    ("#4169e1", "royalblue"),
    ("#4682b4", "steelblue"),
    ("#483d8b", "darkslateblue"),
    ("#48d1cc", "mediumturquoise"),
    ("#4b0082", "indigo"),
    ("#556b2f", "darkolivegreen"),
    ("#5f9ea0", "cadetblue"),
    ("#6495ed", "cornflowerblue"),
    ("#66cdaa", "mediumaquamarine"),
    ("#696969", "dimgrey"),
    ("#6a5acd", "slateblue"),
    ("#6b8e23", "olivedrab"),
    ("#708090", "slategrey"),
    ("#778899", "lightslategrey"),
    ("#7b68ee", "mediumslateblue"),
    ("#7cfc00", "lawngreen"),
    ("#7fff00", "chartreuse"),
    ("#7fffd4", "aquamarine"),
    ("#800000", "maroon"),
    ("#800080", "purple"),
    ("#808000", "olive"),
    ("#808080", "grey"),
    ("#87ceeb", "skyblue"),
    ("#87cefa", "lightskyblue"),
    ("#8a2be2", "blueviolet"),
    ("#8b0000", "darkred"),
    ("#8b008b", "darkmagenta"),
    ("#8b4513", "saddlebrown"),
    ("#8fbc8f", "darkseagreen"),
    ("#90ee90", "lightgreen"),
    ("#9370db", "mediumpurple"),
    ("#9400d3", "darkviolet"),
    ("#98fb98", "palegreen"),
    ("#9932cc", "darkorchid"),
    ("#9acd32", "yellowgreen"),
    ("#a0522d", "sienna"),
    ("#a52a2a", "brown"),
    ("#a9a9a9", "darkgrey"),
    ("#add8e6", "lightblue"),
    ("#adff2f", "greenyellow"),
    ("#afeeee", "paleturquoise"),
    ("#b0c4de", "lightsteelblue"),
    ("#b0e0e6", "powderblue"),
    ("#b22222", "firebrick"),
    ("#b8860b", "darkgoldenrod"),
    ("#ba55d3", "mediumorchid"),
    ("#bc8f8f", "rosybrown"),
    ("#bdb76b", "darkkhaki"),
    ("#c0c0c0", "silver"),
    ("#c71585", "mediumvioletred"),
    ("#cd5c5c", "indianred"),
    ("#cd853f", "peru"),
    ("#d2691e", "chocolate"),
    ("#d2b48c", "tan"),
    ("#d3d3d3", "lightgrey"),
    ("#d8bfd8", "thistle"),
    ("#da70d6", "orchid"),
    ("#daa520", "goldenrod"),
    ("#db7093", "palevioletred"),
    ("#dc143c", "crimson"),
    ("#dcdcdc", "gainsboro"),
    ("#dda0dd", "plum"),
    ("#deb887", "burlywood"),
    ("#e0ffff", "lightcyan"),
    ("#e6e6fa", "lavender"),
    ("#e9967a", "darksalmon"),
    ("#ee82ee", "violet"),
    ("#eee8aa", "palegoldenrod"),
    ("#f08080", "lightcoral"),
    ("#f0e68c", "khaki"),
    ("#f0f8ff", "aliceblue"),
    ("#f0fff0", "honeydew"),
    ("#f0ffff", "azure"),
    ("#f4a460", "sandybrown"),
    ("#f5deb3", "wheat"),
    ("#f5f5dc", "beige"),
    ("#f5f5f5", "whitesmoke"),
    ("#f5fffa", "mintcream"),
    ("#f8f8ff", "ghostwhite"),
    ("#fa8072", "salmon"),
    ("#faebd7", "antiquewhite"),
    ("#faf0e6", "linen"),
    ("#fafad2", "lightgoldenrodyellow"),
    ("#fdf5e6", "oldlace"),
    ("#ff0000", "red"),
    ("#ff00ff", "magenta"),
    ("#ff1493", "deeppink"),
    ("#ff4500", "orangered"),
    ("#ff6347", "tomato"),
    ("#ff69b4", "hotpink"),
    ("#ff7f50", "coral"),
    ("#ff8c00", "darkorange"),
    ("#ffa07a", "lightsalmon"),
    ("#ffa500", "orange"),
    ("#ffb6c1", "lightpink"),
    ("#ffc0cb", "pink"),
    ("#ffd700", "gold"),
    ("#ffdab9", "peachpuff"),
    ("#ffdead", "navajowhite"),
    ("#ffe4b5", "moccasin"),
    ("#ffe4c4", "bisque"),
    ("#ffe4e1", "mistyrose"),
    ("#ffebcd", "blanchedalmond"),
    ("#ffefd5", "papayawhip"),
    ("#fff0f5", "lavenderblush"),
    ("#fff5ee", "seashell"),
    ("#fff8dc", "cornsilk"),
    ("#fffacd", "lemonchiffon"),
    ("#fffaf0", "floralwhite"),
    ("#fffafa", "snow"),
    ("#ffff00", "yellow"),
    ("#ffffe0", "lightyellow"),
    ("#fffff0", "ivory"),
    ("#ffffff", "white"),
];

/// A colour as `pydantic_extra_types.color.Color` keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Color {
    red: u8,
    green: u8,
    blue: u8,
    /// `None` for a colour with no alpha channel.
    alpha: Option<u8>,
}

impl Color {
    /// The CSS colour `white`, which is upstream's default for
    /// `video_defaults/color`.
    pub const WHITE: Self = Self {
        red: 255,
        green: 255,
        blue: 255,
        alpha: None,
    };

    /// A colour from its parts.
    pub const fn rgba(red: u8, green: u8, blue: u8, alpha: Option<u8>) -> Self {
        Self {
            red,
            green,
            blue,
            alpha,
        }
    }

    /// Parse the text forms a `.gpls` holds, exactly as upstream
    /// `pydantic_extra_types.color.parse_str` does: a CSS name, hex in 3/4/6/8
    /// digits, `rgb()`/`rgba()` in comma or space syntax, `hsl()`/`hsla()` with
    /// bare/`deg`/`rad`/`turn` hues, and `transparent`. Anything else is no
    /// colour at all.
    pub fn parse(text: &str) -> Option<Self> {
        let lowered = text.trim().to_ascii_lowercase();

        // Upstream checks the name first (a name never looks like hex).
        if let Some((_, hex)) = NAME_TO_RGB.iter().find(|(name, _)| *name == lowered) {
            return parse_hex(hex);
        }

        if let Some(color) = parse_hex(&lowered) {
            return Some(color);
        }

        if let Some(color) = parse_rgb_function(&lowered) {
            return Some(color);
        }

        if let Some(color) = parse_hsl_function(&lowered) {
            return Some(color);
        }

        // `transparent` is black with no alpha at all.
        if lowered == "transparent" {
            return Some(Self::rgba(0, 0, 0, Some(0)));
        }

        None
    }

    /// The red channel.
    pub const fn red(self) -> u8 {
        self.red
    }

    /// The green channel.
    pub const fn green(self) -> u8 {
        self.green
    }

    /// The blue channel.
    pub const fn blue(self) -> u8 {
        self.blue
    }

    /// The alpha channel, `None` for a colour with none.
    pub const fn alpha(self) -> Option<u8> {
        self.alpha
    }

    /// The colour as the file writes it: the CSS name when it has one and no
    /// alpha, else short hex (upstream `str(Color)` → `as_named(fallback=True)`).
    pub fn to_file_string(self) -> String {
        if self.alpha.is_none() {
            let hex = self.long_hex();
            if let Some((_, name)) = RGB_TO_NAME.iter().find(|(value, _)| *value == hex) {
                return (*name).to_owned();
            }
        }

        self.short_hex()
    }

    /// `#rrggbb`, or `#rrggbbaa` when the colour has alpha.
    pub fn long_hex(self) -> String {
        match self.alpha {
            Some(alpha) => format!(
                "#{:02x}{:02x}{:02x}{:02x}",
                self.red, self.green, self.blue, alpha
            ),
            None => format!("#{:02x}{:02x}{:02x}", self.red, self.green, self.blue),
        }
    }

    /// `#rgb` when every channel's two hex digits match, as upstream's
    /// `as_hex(format="short")` writes, else the long form.
    pub fn short_hex(self) -> String {
        let mut channels = vec![self.red, self.green, self.blue];

        if let Some(alpha) = self.alpha {
            channels.push(alpha);
        }

        if !channels.iter().all(|channel| is_doubled(*channel)) {
            return self.long_hex();
        }

        let digits: String = channels
            .iter()
            .map(|channel| char::from_digit(u32::from(channel >> 4), 16).unwrap_or('0'))
            .collect();

        format!("#{digits}")
    }
}

/// Whether a channel byte's two hex digits are the same (`0x11`, `0xff`),
/// which is what makes a colour writable in short hex.
fn is_doubled(channel: u8) -> bool {
    (channel >> 4) == (channel & 0x0f)
}

/// Hex in 3, 4, 6 or 8 digits, with an optional `#` or `0x` prefix.
fn parse_hex(text: &str) -> Option<Color> {
    let digits = text
        .strip_prefix('#')
        .or_else(|| text.strip_prefix("0x"))
        .unwrap_or(text);

    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }

    let short = |index: usize| u8::from_str_radix(&digits[index..index + 1], 16).ok();
    let long = |index: usize| u8::from_str_radix(&digits[index..index + 2], 16).ok();

    // Upstream keeps alpha as a 0..1 float, so a short hex's alpha goes through
    // `/255` and back out as the same byte.
    match digits.len() {
        3 | 4 => Some(Color {
            red: short(0)? * 17,
            green: short(1)? * 17,
            blue: short(2)? * 17,
            alpha: if digits.len() == 4 {
                Some(short(3)? * 17)
            } else {
                None
            },
        }),
        6 | 8 => Some(Color {
            red: long(0)?,
            green: long(2)?,
            blue: long(4)?,
            alpha: if digits.len() == 8 {
                Some(long(6)?)
            } else {
                None
            },
        }),
        _ => None,
    }
}

/// `rgb(1, 2, 3)` / `rgba(1, 2, 3, 0.5)` in the comma form, and
/// `rgb(1 2 3)` / `rgb(1 2 3 / 0.5)` in the CSS4 space form.
fn parse_rgb_function(text: &str) -> Option<Color> {
    let inner = text
        .strip_prefix("rgba(")
        .or_else(|| text.strip_prefix("rgb("))?
        .strip_suffix(')')?;

    let (channels, alpha) = split_color_arguments(inner)?;

    if channels.len() != 3 {
        return None;
    }

    Some(Color {
        red: parse_channel(channels[0])?,
        green: parse_channel(channels[1])?,
        blue: parse_channel(channels[2])?,
        alpha: parse_alpha(alpha)?,
    })
}

/// `hsl(120, 50%, 50%)` / `hsla(120, 50%, 50%, 0.5)` in the comma form, and
/// `hsl(120 50% 50%)` / `hsl(120 50% 50% / 0.5)` in the CSS4 space form.
///
/// The conversion is Python's `colorsys.hls_to_rgb`, which is what upstream
/// calls, so the bytes match exactly.
fn parse_hsl_function(text: &str) -> Option<Color> {
    let inner = text
        .strip_prefix("hsla(")
        .or_else(|| text.strip_prefix("hsl("))?
        .strip_suffix(')')?;

    let (parts, alpha) = split_color_arguments(inner)?;

    if parts.len() != 3 {
        return None;
    }

    let hue = parse_hue(parts[0])?;
    let saturation = parse_percentage(parts[1])?;
    let lightness = parse_percentage(parts[2])?;

    let (red, green, blue) = hls_to_rgb(hue, lightness, saturation);

    Some(Color {
        red: float_to_255(red),
        green: float_to_255(green),
        blue: float_to_255(blue),
        alpha: parse_alpha(alpha)?,
    })
}

/// Split a colour function's arguments: the comma form's parts, or the CSS4
/// space form's, with an optional `/ alpha` after them.
fn split_color_arguments(inner: &str) -> Option<(Vec<&str>, Option<&str>)> {
    let inner = inner.trim();

    if inner.contains(',') {
        let mut parts: Vec<&str> = inner.split(',').map(str::trim).collect();

        if parts.len() < 3 || parts.len() > 4 {
            return None;
        }

        let alpha = if parts.len() == 4 { parts.pop() } else { None };

        return Some((parts, alpha));
    }

    // CSS4: `r g b`, optionally `/ alpha`.
    let (channels, alpha) = match inner.split_once('/') {
        Some((channels, alpha)) => (channels, Some(alpha.trim())),
        None => (inner, None),
    };

    let parts: Vec<&str> = channels.split_whitespace().collect();

    if parts.len() != 3 {
        return None;
    }

    Some((parts, alpha))
}

/// One `rgb()` channel: 0 to 255, read as upstream's `parse_color_value` does.
fn parse_channel(part: &str) -> Option<u8> {
    let value: f64 = part.parse().ok()?;

    if !(0.0..=255.0).contains(&value) {
        return None;
    }

    Some(float_to_255(value / 255.0))
}

/// One `hsl()` saturation or lightness: a percentage, 0 to 100.
fn parse_percentage(part: &str) -> Option<f64> {
    let percent = part.strip_suffix('%')?;
    let value: f64 = percent.parse().ok()?;

    if !(0.0..=100.0).contains(&value) {
        return None;
    }

    Some(value / 100.0)
}

/// One `hsl()` hue, in degrees (bare or `deg`), `rad` or `turn`, normalized to
/// `0..1` as upstream's `parse_hsl` does.
fn parse_hue(part: &str) -> Option<f64> {
    let (number, unit) = if let Some(number) = part.strip_suffix("deg") {
        (number, "deg")
    } else if let Some(number) = part.strip_suffix("rad") {
        (number, "rad")
    } else if let Some(number) = part.strip_suffix("turn") {
        (number, "turn")
    } else {
        (part, "deg")
    };

    let value: f64 = number.trim().parse().ok()?;

    Some(match unit {
        "rad" => value.rem_euclid(std::f64::consts::TAU) / std::f64::consts::TAU,
        "turn" => value.rem_euclid(1.0),
        _ => value.rem_euclid(360.0) / 360.0,
    })
}

/// Upstream's `parse_float_alpha`: nothing for no argument, a `%` taken as a
/// share, and a full alpha (1.0) as no alpha channel at all.
fn parse_alpha(part: Option<&str>) -> Option<Option<u8>> {
    let Some(part) = part else {
        return Some(None);
    };

    let value = match part.strip_suffix('%') {
        Some(percent) => percent.parse::<f64>().ok()? / 100.0,
        None => part.parse::<f64>().ok()?,
    };

    if !(0.0..=1.0).contains(&value) {
        return None;
    }

    // `math.isclose(alpha, 1)` upstream: a full alpha is no alpha channel.
    if (value - 1.0).abs() < 1e-9 {
        return Some(None);
    }

    Some(Some(float_to_255(value)))
}

/// Upstream's `float_to_255`: a 0..1 value as a byte, rounded the way Python's
/// `round` rounds — half to even, so `10.5` is `10` and `127.5` is `128`.
fn float_to_255(value: f64) -> u8 {
    (value * 255.0).round_ties_even().clamp(0.0, 255.0) as u8
}

/// Python's `colorsys.hls_to_rgb`, which upstream's `parse_hsl` uses.
fn hls_to_rgb(hue: f64, lightness: f64, saturation: f64) -> (f64, f64, f64) {
    if saturation == 0.0 {
        return (lightness, lightness, lightness);
    }

    let m2 = if lightness <= 0.5 {
        lightness * (1.0 + saturation)
    } else {
        lightness + saturation - (lightness * saturation)
    };
    let m1 = 2.0 * lightness - m2;

    let channel = |hue: f64| {
        let hue = hue.rem_euclid(1.0);

        if hue < 1.0 / 6.0 {
            m1 + (m2 - m1) * hue * 6.0
        } else if hue < 0.5 {
            m2
        } else if hue < 2.0 / 3.0 {
            m1 + (m2 - m1) * (2.0 / 3.0 - hue) * 6.0
        } else {
            m1
        }
    };

    (
        channel(hue + 1.0 / 3.0),
        channel(hue),
        channel(hue - 1.0 / 3.0),
    )
}

impl std::fmt::Display for Color {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.to_file_string())
    }
}

impl serde::Serialize for Color {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_file_string())
    }
}

impl<'de> serde::Deserialize<'de> for Color {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).ok_or_else(|| serde::de::Error::custom(format!("not a colour: {text}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every form below is what upstream `pydantic_extra_types.color` writes
    /// back, captured by running `Playlist.parse`/`dumps` on a video's `color`.
    #[test]
    fn the_forms_upstream_accepts_write_back_as_it_writes_them() {
        let cases = [
            ("hsl(120, 50%, 50%)", "#40bf40"),
            ("hsl(120 50% 50%)", "#40bf40"),
            ("hsla(120, 50%, 50%, 0.5)", "#40bf4080"),
            ("hsl(270, 60%, 40%)", "#6629a3"),
            ("hsl(1.5turn, 100%, 50%)", "cyan"),
            ("hsl(0.5turn, 100%, 50%)", "cyan"),
            ("hsl(3.14159rad, 100%, 50%)", "cyan"),
            ("rgb(10.5, 20, 30)", "#0a141e"),
            ("rgba(0, 0, 255, 50%)", "#0000ff80"),
            ("rgb(255 0 0 / 0.5)", "#ff000080"),
            ("rgb(255 0 0 / 100%)", "red"),
            ("transparent", "#0000"),
            ("RED", "red"),
            ("#ABC", "#abc"),
            ("0x00ff00", "lime"),
        ];

        for (input, expected) in cases {
            let colour = Color::parse(input).unwrap_or_else(|| panic!("{input} parses"));
            assert_eq!(colour.to_file_string(), expected, "{input}");
        }
    }

    #[test]
    fn round_half_to_even_as_python_rounds() {
        // Python's `round` rounds halves to even, so 10.5 is 10 and 127.5 is 128;
        // upstream's `float_to_255` calls it (verified: `rgb(10.5, 20, 30)` is
        // `#0a141e`).
        assert_eq!(
            float_to_255(10.5 / 255.0),
            10,
            "10.5 is a tie, and 10 is even"
        );
        assert_eq!(
            float_to_255(11.5 / 255.0),
            12,
            "11.5 is a tie, and 12 is even"
        );
        assert_eq!(float_to_255(127.5 / 255.0), 128);
        assert_eq!(float_to_255(0.0), 0);
        assert_eq!(float_to_255(1.0), 255);
    }

    #[test]
    fn a_full_alpha_is_no_alpha_channel() {
        // `parse_float_alpha`: `math.isclose(alpha, 1)` means no alpha at all.
        assert_eq!(parse_alpha(Some("1")), Some(None));
        assert_eq!(parse_alpha(Some("100%")), Some(None));
        assert_eq!(parse_alpha(None), Some(None));
        assert_eq!(parse_alpha(Some("0")), Some(Some(0)));
        assert_eq!(parse_alpha(Some("50%")), Some(Some(128)));
        assert_eq!(parse_alpha(Some("2")), None, "outside 0..1");
    }

    #[test]
    fn hsl_without_saturation_is_grey() {
        // `colorsys.hls_to_rgb` short-circuits at zero saturation.
        let grey = Color::parse("hsl(200, 0%, 40%)").expect("parses");
        assert_eq!(grey.red(), 0x66);
        assert_eq!(
            grey.to_file_string(),
            "#666",
            "0x66 is a doubled channel, so upstream writes the short hex",
        );
        assert_eq!(grey.alpha(), None);
    }

    #[test]
    fn forms_upstream_rejects_are_rejected() {
        for input in [
            "rgb(100%, 0%, 0%)",
            "hsl(120, 50, 50)",
            "hsl(120, 50%, 101%)",
            "rgb(300, 0, 0)",
            "rgb(1, 2)",
            "rgba(1, 2, 3, 2)",
            "#12345",
            "",
        ] {
            assert!(Color::parse(input).is_none(), "{input} is no colour");
        }
    }

    #[test]
    fn named_colours_come_back_as_names() {
        assert_eq!(Color::parse("#ffffff").unwrap().to_file_string(), "white");
        assert_eq!(Color::parse("#ff0000").unwrap().to_file_string(), "red");
        assert_eq!(Color::parse("#00ff00").unwrap().to_file_string(), "lime");
        assert_eq!(Color::parse("white").unwrap(), Color::WHITE);
        assert_eq!(Color::parse("RED").unwrap().to_file_string(), "red");
    }

    #[test]
    fn duplicated_names_resolve_the_way_upstream_does() {
        // COLORS_BY_VALUE keeps the last name alphabetically: cyan, not aqua.
        assert_eq!(Color::parse("#00ffff").unwrap().to_file_string(), "cyan");
        assert_eq!(Color::parse("aqua").unwrap().to_file_string(), "cyan");
        // COLORS_BY_VALUE keeps the later spelling alphabetically: grey, cyan.
        assert_eq!(Color::parse("#808080").unwrap().to_file_string(), "grey");
        assert_eq!(Color::parse("grey").unwrap().to_file_string(), "grey");
        assert_eq!(Color::parse("gray").unwrap().to_file_string(), "grey");
    }

    #[test]
    fn unnamed_colours_use_short_hex() {
        assert_eq!(Color::parse("#112233").unwrap().to_file_string(), "#123");
        assert_eq!(Color::parse("#123456").unwrap().to_file_string(), "#123456");
        assert_eq!(
            Color::parse("0x00ff01").unwrap().to_file_string(),
            "#00ff01"
        );
    }

    #[test]
    fn alpha_keeps_the_a_long_or_short_hex() {
        let alpha = Color::parse("#ff000080").unwrap();
        assert_eq!(alpha.alpha(), Some(0x80));
        assert_eq!(alpha.to_file_string(), "#ff000080");
        let short_alpha = Color::parse("#fa0").unwrap();
        assert_eq!(short_alpha.alpha(), None);
        let short_alpha = Color::parse("#fa0a").unwrap();
        assert_eq!(short_alpha.alpha(), Some(0xaa));
        assert_eq!(
            short_alpha.to_file_string(),
            "#fa0a",
            "short hex for both parts, as upstream's as_hex(short) writes",
        );
    }

    #[test]
    fn rgb_function_in_its_comma_form() {
        assert_eq!(
            Color::parse("rgb(255, 0, 0)").unwrap().to_file_string(),
            "red"
        );
        assert_eq!(
            Color::parse("rgba(17, 34, 51, 0.5)")
                .unwrap()
                .to_file_string(),
            "#11223380",
        );
        assert!(Color::parse("rgb(1, 2)").is_none());
        assert!(Color::parse("rgb(300, 2, 3)").is_none());
    }

    #[test]
    fn nonsense_is_rejected() {
        assert!(Color::parse("not-a-colour").is_none());
        assert!(Color::parse("#12345").is_none());
        assert!(Color::parse("").is_none());
    }

    #[test]
    fn serde_is_the_file_form() {
        let json = serde_json::to_string(&Color::parse("#ff0000").unwrap()).unwrap();
        assert_eq!(json, "\"red\"");
        let parsed: Color = serde_json::from_str("\"#00ff01\"").unwrap();
        assert_eq!(parsed.red(), 0x00);
        assert_eq!(parsed.green(), 0xff);
        assert_eq!(parsed.blue(), 0x01);
        assert!(serde_json::from_str::<Color>("\"nope\"").is_err());
    }

    #[test]
    fn every_table_entry_parses_and_names_itself() {
        // Every name parses, and every colour upstream would name is named
        // the same way here: the tables come from pydantic's own constants.
        for (hex, name) in RGB_TO_NAME {
            let colour = Color::parse(hex).expect("table hex parses");
            assert_eq!(&colour.to_file_string(), name, "{hex} is {name}");
        }

        let mut parsed_names = 0;
        for (name, hex) in NAME_TO_RGB {
            let colour = Color::parse(name).unwrap_or_else(|| panic!("{name} parses"));
            let written = colour.to_file_string();
            assert_eq!(
                Color::parse(&written).unwrap(),
                colour,
                "{name} ({hex}) round-trips through {written}",
            );
            parsed_names += 1;
        }
        assert_eq!(parsed_names, 147, "every CSS spelling is accepted");
    }
}
