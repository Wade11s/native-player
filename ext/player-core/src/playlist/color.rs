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

    /// Parse the text forms a `.gpls` holds.
    pub fn parse(text: &str) -> Option<Self> {
        let trimmed = text.trim();
        let lowered = trimmed.to_ascii_lowercase();

        if let Some(rgba) = parse_hex(&lowered) {
            return Some(rgba);
        }

        if let Some(rgba) = parse_rgb_function(&lowered) {
            return Some(rgba);
        }

        NAME_TO_RGB
            .iter()
            .find(|(name, _)| *name == lowered)
            .and_then(|(_, hex)| parse_hex(hex))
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

    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }

    let channel = |index: usize| u8::from_str_radix(&digits[index..index + 1], 16).ok();

    match digits.len() {
        3 | 4 => {
            let expand = |index: usize| {
                let value = channel(index)?;
                Some(value * 17)
            };
            Some(Color {
                red: expand(0)?,
                green: expand(1)?,
                blue: expand(2)?,
                alpha: if digits.len() == 4 {
                    Some(expand(3)?)
                } else {
                    None
                },
            })
        }
        6 | 8 => {
            let pair = |index: usize| u8::from_str_radix(&digits[index..index + 2], 16).ok();
            Some(Color {
                red: pair(0)?,
                green: pair(2)?,
                blue: pair(4)?,
                alpha: if digits.len() == 8 {
                    Some(pair(6)?)
                } else {
                    None
                },
            })
        }
        _ => None,
    }
}

/// `rgb(1, 2, 3)` and `rgba(1, 2, 3, 0.5)` in their comma form.
fn parse_rgb_function(text: &str) -> Option<Color> {
    let inner = text
        .strip_prefix("rgba(")
        .or_else(|| text.strip_prefix("rgb("))?
        .strip_suffix(')')?;

    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();

    if parts.len() < 3 || parts.len() > 4 {
        return None;
    }

    let channel = |part: &str| -> Option<u8> {
        let value: f64 = part.parse().ok()?;
        if !(0.0..=255.0).contains(&value) {
            return None;
        }
        Some(value.round() as u8)
    };

    let alpha = match parts.get(3) {
        Some(part) => {
            let value = part.strip_suffix('%').map_or_else(
                || part.parse::<f64>().ok(),
                |percent| percent.parse::<f64>().ok().map(|percent| percent / 100.0),
            )?;
            if !(0.0..=1.0).contains(&value) {
                return None;
            }
            Some((value * 255.0).round() as u8)
        }
        None => None,
    };

    Some(Color {
        red: channel(parts[0])?,
        green: channel(parts[1])?,
        blue: channel(parts[2])?,
        alpha,
    })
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
