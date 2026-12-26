//! A video's picture adjustments and effects, in what mpv takes.
//!
//! Verbatim port of upstream `gridplayer/models/video_picture.py`'s computed
//! `@property` values and `gridplayer/mpv_player/picture.py` at commit
//! `0d39520`:
//!
//! - [`properties`] — mpv's own `brightness`/`contrast`/`saturation`/`hue`/
//!   `gamma`, all 0 while a shader effect is on (the effect shader adjusts
//!   then), with the mid-grey brightness compensation and grayscale's
//!   saturation (README of the oracle fixture records the rules).
//! - [`lutyuv`] / [`eq_filter`] — the software renderer's adjust filters.
//! - [`lavfi_filter`] — one `lavfi=[…]` chain for the software renderer, or
//!   `""` when there is nothing to do or nothing this libmpv can do.
//! - [`unavailable_fields`] — what this libmpv's filters cannot express.
//! - [`shader`] — the GPU user shader string (the hardware render path;
//!   NativePlayer renders with libmpv's software renderer — ADR `0006` — so
//!   the panel plans [`lavfi_filter`] instead, and this function is kept for
//!   parity and for a future GPU path).
//!
//! The values are the model's, -100..100 with 0 as the picture is; the
//! amounts are 1..100 and `posterize_levels` 2..16 (Pydantic's `Field`
//! bounds, mirrored by [`clamp_amount`] / [`clamp_levels`]).

use crate::geometry::arith::round_i64;
use crate::playlist::model::VideoPicture;

/// The lowest adjust value (upstream `PICTURE_MIN`).
pub const PICTURE_MIN: i64 = -100;
/// The highest adjust value (upstream `PICTURE_MAX`).
pub const PICTURE_MAX: i64 = 100;
/// The lowest effect amount (upstream `AMOUNT_MIN`).
pub const AMOUNT_MIN: i64 = 1;
/// The highest effect amount (upstream `AMOUNT_MAX`).
pub const AMOUNT_MAX: i64 = 100;
/// The fewest posterize levels (upstream `LEVELS_MIN`).
pub const LEVELS_MIN: i64 = 2;
/// The most posterize levels (upstream `LEVELS_MAX`).
pub const LEVELS_MAX: i64 = 16;
/// How much sharpening adds at the most (upstream `SHARPEN_MAX`).
pub const SHARPEN_MAX: f64 = 2.0;

/// The five adjustment fields, in upstream's order.
pub const ADJUST_FIELDS: [&str; 5] = ["brightness", "contrast", "saturation", "hue", "gamma"];
/// The six effects, in the order the drivers put them on.
pub const EFFECT_FIELDS: [&str; 6] = ["invert", "grayscale", "sepia", "posterize", "sharpen", "grain"];
/// The effect amounts, by effect: field, low, high (upstream `EFFECT_AMOUNTS`).
pub const EFFECT_AMOUNTS: [(&str, &str, i64, i64); 4] = [
    ("sepia", "sepia_amount", AMOUNT_MIN, AMOUNT_MAX),
    ("posterize", "posterize_levels", LEVELS_MIN, LEVELS_MAX),
    ("sharpen", "sharpen_amount", AMOUNT_MIN, AMOUNT_MAX),
    ("grain", "grain_amount", AMOUNT_MIN, AMOUNT_MAX),
];

/// lutyuv's middle of the chroma range, and the range (upstream `_MID`,
/// `_RANGE`).
const MID: &str = "(maxval+minval)/2";
const RANGE: &str = "(maxval-minval)";

/// BT.709's share of the light in red, green and blue (upstream `LUMA`).
pub const LUMA: (f64, f64, f64) = (0.2126, 0.7152, 0.0722);
/// VLC's sepia: the blue share of its range, at the most.
pub const SEPIA_BLUE: f64 = 0.18;
/// VLC's sepia: the red share of its range, at the most.
pub const SEPIA_RED: f64 = 0.07;
/// Grain at its strongest, as the shader's share of the light.
pub const GRAIN_SHADER_MAX: f64 = 0.055;
/// Grain at its strongest, as lavfi `noise`'s strength.
const GRAIN_NOISE_MAX: i64 = 7;

/// The filter each effect's lavfi chain needs (upstream `_NEEDED_FILTERS`).
pub const NEEDED_FILTERS: [(&str, &[&str]); 6] = [
    ("hue", &["hue"]),
    ("sharpen", &["unsharp"]),
    ("sepia", &["lutyuv"]),
    ("posterize", &["lutrgb"]),
    ("invert", &["negate"]),
    ("grain", &["noise"]),
];

/// A value as a filter takes it: no more than 4 places, none trailing
/// (upstream `plain_number`).
pub fn plain_number(value: f64) -> String {
    let text = format!("{value:.4}");
    let text = text.trim_end_matches('0');
    let text = text.trim_end_matches('.');

    if text.is_empty() || text == "-" {
        "0".to_owned()
    } else {
        text.to_owned()
    }
}

/// A value as a shader takes it: [`plain_number`] with a `.0` when whole.
fn float_literal(value: f64) -> String {
    let text = plain_number(value);
    if text.contains('.') {
        return text;
    }
    format!("{text}.0")
}

/// Clamp an adjust value into `-100..=100`.
pub fn clamp_adjust(value: i64) -> i64 {
    value.clamp(PICTURE_MIN, PICTURE_MAX)
}

/// Clamp an effect amount into `1..=100`.
pub fn clamp_amount(value: i64) -> i64 {
    value.clamp(AMOUNT_MIN, AMOUNT_MAX)
}

/// Clamp the posterize level count into `2..=16`.
pub fn clamp_levels(value: i64) -> i64 {
    value.clamp(LEVELS_MIN, LEVELS_MAX)
}

/// `is_adjusted`: any of the five adjustments is not 0.
pub fn is_adjusted(picture: &VideoPicture) -> bool {
    ADJUST_FIELDS
        .iter()
        .any(|name| adjust_value(picture, name) != 0)
}

/// `has_effects`: any of the six effects is on.
pub fn has_effects(picture: &VideoPicture) -> bool {
    EFFECT_FIELDS.iter().any(|name| effect_on(picture, name))
}

/// `is_changed`: anything other than the picture as it is.
pub fn is_changed(picture: &VideoPicture) -> bool {
    is_adjusted(picture) || has_effects(picture)
}

/// `saturation_shown`: grayscale is no colour at all, whatever the saturation;
/// but with sepia, whose picture is grey already and tinted, the adjustments
/// come after the effects and must keep the tint.
pub fn saturation_shown(picture: &VideoPicture) -> i64 {
    if picture.grayscale && !picture.sepia {
        PICTURE_MIN
    } else {
        picture.saturation
    }
}

/// `is_adjust_shown`: whether the adjustments change the picture.
pub fn is_adjust_shown(picture: &VideoPicture) -> bool {
    is_adjusted(picture) || saturation_shown(picture) != 0
}

/// `contrast_factor`: how far the light goes from the middle grey, 0 to 2.
pub fn contrast_factor(picture: &VideoPicture) -> f64 {
    1.0 + picture.contrast as f64 / 100.0
}

/// `brightness_shift`: the light added, of all of it, -1 to 1.
pub fn brightness_shift(picture: &VideoPicture) -> f64 {
    picture.brightness as f64 / 100.0
}

/// `gamma_power`: what the light is raised to; below 1 lighter.
pub fn gamma_power(picture: &VideoPicture) -> f64 {
    1.0 / 8f64.powf(picture.gamma as f64 / 100.0)
}

/// `hue_turn`: how far the colour is turned, in radians.
pub fn hue_turn(picture: &VideoPicture) -> f64 {
    (picture.hue as f64 * 1.8).to_radians()
}

/// `saturation_factor`: the colour times 0 to 2, grayscale's none among them.
pub fn saturation_factor(picture: &VideoPicture) -> f64 {
    1.0 + saturation_shown(picture) as f64 / 100.0
}

/// `sharpen_strength`: times the difference from the pixels around, added.
pub fn sharpen_strength(picture: &VideoPicture) -> f64 {
    SHARPEN_MAX * picture.sharpen_amount as f64 / AMOUNT_MAX as f64
}

/// `sepia_share`: how strong the tint is, 0 to 1 (`picture.sepia_amount`).
pub fn sepia_share(picture: &VideoPicture) -> f64 {
    picture.sepia_amount as f64 / AMOUNT_MAX as f64
}

/// `grain_share`: the square root of the amount, 0 to 1.
pub fn grain_share(picture: &VideoPicture) -> f64 {
    (picture.grain_amount as f64 / AMOUNT_MAX as f64).sqrt()
}

/// One adjustment's value, by field name.
fn adjust_value(picture: &VideoPicture, name: &str) -> i64 {
    match name {
        "brightness" => picture.brightness,
        "contrast" => picture.contrast,
        "saturation" => picture.saturation,
        "hue" => picture.hue,
        "gamma" => picture.gamma,
        _ => 0,
    }
}

/// One effect's on/off, by field name.
fn effect_on(picture: &VideoPicture, name: &str) -> bool {
    match name {
        "invert" => picture.invert,
        "grayscale" => picture.grayscale,
        "sepia" => picture.sepia,
        "posterize" => picture.posterize,
        "sharpen" => picture.sharpen,
        "grain" => picture.grain,
        _ => false,
    }
}

/// `_has_shader_effects`: whether the picture's effects need the effect shader
/// (all but grayscale, which the adjustments do themselves).
fn has_shader_effects(picture: &VideoPicture) -> bool {
    picture.sharpen || picture.sepia || picture.posterize || picture.invert || picture.grain
}

/// `properties(picture)`: mpv's own adjust properties, in upstream's order.
///
/// All 0 while a shader effect is on (the shader does them then). The
/// brightness keeps the middle grey where it is: `round(b - c / 2)`, clamped.
pub fn properties(picture: &VideoPicture) -> Vec<(&'static str, i64)> {
    let mut out: Vec<(&'static str, i64)> = Vec::with_capacity(ADJUST_FIELDS.len());
    if has_shader_effects(picture) {
        for name in ADJUST_FIELDS {
            out.push((name, 0));
        }
        return out;
    }
    let brightness = round_i64(picture.brightness as f64 - picture.contrast as f64 / 2.0)
        .clamp(PICTURE_MIN, PICTURE_MAX);
    for name in ADJUST_FIELDS {
        let value = match name {
            "brightness" => brightness,
            "contrast" => picture.contrast,
            "saturation" => saturation_shown(picture),
            "hue" => picture.hue,
            _ => picture.gamma,
        };
        out.push((name, value));
    }
    out
}

/// `_eq`: eq's own equivalents of the adjustments.
pub fn eq_filter(picture: &VideoPicture) -> String {
    format!(
        "eq=brightness={}:contrast={}:saturation={}:gamma={}",
        plain_number(brightness_shift(picture)),
        plain_number(contrast_factor(picture)),
        plain_number(saturation_factor(picture)),
        plain_number(8f64.powf(picture.gamma as f64 / 100.0)),
    )
}

/// `_lutyuv`: eq's sums with the video's own black, for the Mac's libmpv.
pub fn lutyuv(picture: &VideoPicture) -> String {
    let contrast = plain_number(contrast_factor(picture));
    let brightness = plain_number(brightness_shift(picture));
    let gamma = plain_number(gamma_power(picture));
    let saturation = plain_number(saturation_factor(picture));

    // all of the values, 255 for 8 bits: a video's light runs 219 of them
    let whole = "if(minval,(maxval-minval)*255/219,maxval)";
    let moved = format!("({whole}*((val/{whole}-0.5)*{contrast}+0.5+{brightness}))");
    let light = format!(
        "minval+(maxval-minval)*pow(clip(({moved}-minval)/(maxval-minval),0,1),{gamma})"
    );
    let colour = format!("clip({MID}+(val-{MID})*{saturation},minval,maxval)");

    format!("lutyuv=y='{light}':u='{colour}':v='{colour}'")
}

/// `_sepia_lutyuv`.
fn sepia_lutyuv(picture: &VideoPicture) -> String {
    let t = sepia_share(picture);
    let blue = format!("{MID}-{}*{RANGE}", plain_number(t * SEPIA_BLUE));
    let red = format!("{MID}+{}*{RANGE}", plain_number(t * SEPIA_RED));

    format!("lutyuv=u='{blue}':v='{red}'")
}

/// `_posterize_lutrgb`.
fn posterize_lutrgb(picture: &VideoPicture) -> String {
    let levels = picture.posterize_levels;
    let steps = format!(
        "min(floor((val-minval)/{RANGE}*{levels}),{})*{RANGE}/{}+minval",
        levels - 1,
        levels - 1
    );

    format!("lutrgb=r='{steps}':g='{steps}':b='{steps}'")
}

/// Whether `has_filters` answers yes for one of the effect filters.
fn has(has_filters: &dyn Fn(&[&str]) -> bool, names: &[&str]) -> bool {
    has_filters(names)
}

/// `lavfi_filter(picture, has_filters)`: the software renderer's chain.
pub fn lavfi_filter(picture: &VideoPicture, has_filters: &dyn Fn(&[&str]) -> bool) -> String {
    let mut parts: Vec<String> = Vec::new();

    if picture.sharpen && has(has_filters, &["unsharp"]) {
        parts.push(format!(
            "unsharp=lx=3:ly=3:la={}",
            plain_number(sharpen_strength(picture))
        ));
    }
    if picture.sepia && has(has_filters, &["lutyuv"]) {
        parts.push(sepia_lutyuv(picture));
    }
    if picture.posterize && has(has_filters, &["lutrgb"]) {
        parts.push(posterize_lutrgb(picture));
    }
    if picture.invert && has(has_filters, &["negate"]) {
        parts.push("negate".to_owned());
    }
    if picture.grain && has(has_filters, &["noise"]) {
        let round = round_i64(GRAIN_NOISE_MAX as f64 * grain_share(picture)).max(1);
        parts.push(format!("noise=c0s={round}:c0f=t"));
    }

    if picture.brightness != 0
        || picture.contrast != 0
        || saturation_shown(picture) != 0
        || picture.gamma != 0
    {
        // eq's gamma moves black; lutyuv's keeps it
        let is_lutyuv = has_filters(&["lutyuv"]) && (picture.gamma != 0 || !has_filters(&["eq"]));
        if is_lutyuv {
            parts.push(lutyuv(picture));
        } else if has_filters(&["eq"]) {
            parts.push(eq_filter(picture));
        }
    }

    // turned VLC's and mpv's way
    if picture.hue != 0 && has_filters(&["hue"]) {
        parts.push(format!(
            "hue=h={}",
            plain_number(-(picture.hue as f64) * 1.8)
        ));
    }

    if parts.is_empty() {
        return String::new();
    }

    format!("lavfi=[{}]", parts.join(","))
}

/// `unavailable_fields(has_filters)`: what the software renderer can't do with
/// this libmpv's filters, sorted.
pub fn unavailable_fields(has_filters: &dyn Fn(&[&str]) -> bool) -> Vec<String> {
    let mut unavailable: Vec<String> = NEEDED_FILTERS
        .iter()
        .filter(|(_, needed)| !has(has_filters, needed))
        .map(|(name, _)| (*name).to_owned())
        .collect();

    if !has_filters(&["eq"]) && !has_filters(&["lutyuv"]) {
        for name in ["brightness", "contrast", "saturation", "gamma", "grayscale"] {
            unavailable.push(name.to_owned());
        }
    }

    unavailable.sort();
    unavailable
}

// -- the GPU user shader (upstream `shader`) ------------------------------

const SHADER_HEAD: &str = "//!HOOK MAIN\n//!BIND HOOKED\n//!DESC GridPlayer picture effects\nvec4 hook() {\n    vec4 c = HOOKED_tex(HOOKED_pos);\n    const vec3 luma = vec3(%s, %s, %s);\n";

const SHADER_SHARPEN: &str = "    vec3 around = vec3(0.0);\n    for (int x = -1; x <= 1; x++)\n        for (int y = -1; y <= 1; y++)\n            if (x != 0 || y != 0)\n                around += HOOKED_texOff(vec2(x, y)).rgb;\n    c.rgb = clamp(c.rgb + %s * dot(c.rgb - around / 8.0, luma), 0.0, 1.0);\n";

const SHADER_SEPIA: &str = "    float light = dot(c.rgb, luma);\n    float blue = %s;\n    float red = %s;\n    c.rgb = clamp(\n        light + vec3(1.5748 * red, -0.1873 * blue - 0.4681 * red, 1.8556 * blue),\n        0.0,\n        1.0\n    );\n";

const SHADER_POSTERIZE: &str = "    c.rgb = min(floor(c.rgb * %s), %s) / %s;\n";

const SHADER_INVERT: &str = "    c.rgb = 1.0 - c.rgb;\n";

const SHADER_GRAIN: &str = "    {\n        vec2 p = HOOKED_pos * HOOKED_size + vec2(1013.0, 727.0) * random;\n        vec3 p3 = fract(vec3(p.xyx) * 0.1031);\n        p3 += dot(p3, p3.yzx + 33.33);\n        float noise = fract((p3.x + p3.y) * p3.z) - 0.5;\n        c.rgb = clamp(c.rgb + %s * noise, 0.0, 1.0);\n    }\n";

const SHADER_ADJUST: &str = "    {\n        float y = dot(c.rgb, luma);\n        float u = (c.b - y) / 1.8556;\n        float v = (c.r - y) / 1.5748;\n        y = pow(clamp((y - 0.5) * %s + 0.5 + %s, 0.0, 1.0), %s);\n        float u2 = u * %s + v * %s;\n        float v2 = v * %s - u * %s;\n        c.rgb = clamp(\n            y + vec3(1.5748 * v2, -0.1873 * u2 - 0.4681 * v2, 1.8556 * u2),\n            0.0,\n            1.0\n        );\n    }\n";

const SHADER_TAIL: &str = "    return c;\n}\n";

/// `_shader_adjust`: VLC's adjust sums, on the light and colour of BT.709.
fn shader_adjust(picture: &VideoPicture) -> String {
    let cos = float_literal(hue_turn(picture).cos() * saturation_factor(picture));
    let sin = float_literal(hue_turn(picture).sin() * saturation_factor(picture));

    SHADER_ADJUST
        .replacen("%s", &float_literal(contrast_factor(picture)), 1)
        .replacen("%s", &float_literal(brightness_shift(picture)), 1)
        .replacen("%s", &float_literal(gamma_power(picture)), 1)
        .replacen("%s", &cos, 1)
        .replacen("%s", &sin, 1)
        .replacen("%s", &cos, 1)
        .replacen("%s", &sin, 1)
}

/// `shader(picture)`: the effects as one user shader, or `None` with none on.
pub fn shader(picture: &VideoPicture) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();

    if picture.sharpen {
        parts.push(SHADER_SHARPEN.replacen("%s", &float_literal(sharpen_strength(picture)), 1));
    }
    if picture.sepia {
        let t = sepia_share(picture);
        parts.push(
            SHADER_SEPIA
                .replacen("%s", &float_literal(-t * SEPIA_BLUE), 1)
                .replacen("%s", &float_literal(t * SEPIA_RED), 1),
        );
    }
    if picture.posterize {
        let levels = float_literal(picture.posterize_levels as f64);
        let steps = float_literal(picture.posterize_levels as f64 - 1.0);
        parts.push(
            SHADER_POSTERIZE
                .replacen("%s", &levels, 1)
                .replacen("%s", &steps, 1)
                .replacen("%s", &steps, 1),
        );
    }
    if picture.invert {
        parts.push(SHADER_INVERT.to_owned());
    }
    if picture.grain {
        parts.push(
            SHADER_GRAIN
                .replacen("%s", &float_literal(GRAIN_SHADER_MAX * grain_share(picture)), 1),
        );
    }

    if parts.is_empty() {
        return None;
    }

    if is_adjust_shown(picture) {
        parts.push(shader_adjust(picture));
    }

    let head = SHADER_HEAD
        .replacen("%s", &float_literal(LUMA.0), 1)
        .replacen("%s", &float_literal(LUMA.1), 1)
        .replacen("%s", &float_literal(LUMA.2), 1);

    Some(format!("{head}{}{SHADER_TAIL}", parts.join("")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_number_has_four_places_and_none_trailing() {
        assert_eq!(plain_number(1.234567), "1.2346");
        assert_eq!(plain_number(0.5), "0.5");
        assert_eq!(plain_number(0.0), "0");
        assert_eq!(plain_number(2.0), "2");
    }

    #[test]
    fn a_default_picture_changes_nothing() {
        let picture = VideoPicture::default();
        assert!(!is_changed(&picture));
        assert_eq!(properties(&picture)[0].1, 0);
        assert_eq!(lavfi_filter(&picture, &|_| true), "");
        assert!(shader(&picture).is_none());
    }

    #[test]
    fn grayscale_is_no_colour_but_sepia_keeps_the_tint() {
        let grey = VideoPicture {
            grayscale: true,
            saturation: 70,
            ..VideoPicture::default()
        };
        assert_eq!(saturation_shown(&grey), -100);

        let tinted = VideoPicture {
            grayscale: true,
            sepia: true,
            saturation: 70,
            ..VideoPicture::default()
        };
        assert_eq!(saturation_shown(&tinted), 70);
    }

    #[test]
    fn the_mid_grey_offset_is_rounded_away() {
        let picture = VideoPicture {
            brightness: 2,
            contrast: 5,
            ..VideoPicture::default()
        };
        // 2 - 2.5 = -0.5 -> ties to even -> 0
        assert_eq!(properties(&picture)[0], ("brightness", 0));
    }
}
