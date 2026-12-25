//! A frame's shape on screen: its pixels' sample aspect, the aspect-ratio
//! strings, ratio crops, and the cropped region.
//!
//! Upstream `gridplayer/utils/aspect_calc.py`: `calc_crop_region`,
//! `calc_frame_pixel_shape`, `calc_full_pixel_shape`, `calc_picture_shape`,
//! `parse_aspect_ratio`, `calc_shown_pixel_aspect`, `calc_ratio_crop`,
//! `calc_full_size`.

use crate::playlist::enums::VideoTransform;
use crate::playlist::model::VideoCrop;

use super::arith::{floor_div, round_i64};
use super::view::{MAX_ASPECT_RATIO, MIN_ASPECT_RATIO, is_rotation};

/// The cropped region as `(x, y, width, height)`, clamped to the video bounds.
///
/// `crop` is frame pixels per side. Over-cropping yields a 1-pixel region,
/// never a negative one, and `x`/`y` never pass the last pixel — upstream's
/// exact clamps, which the parity fixtures pin.
pub fn calc_crop_region(video_dimensions: (i64, i64), crop: VideoCrop) -> (i64, i64, i64, i64) {
    let (vid_x, vid_y) = video_dimensions;
    let [left, top, right, bottom] = crop.0;

    let x = left.min((vid_x - 1).max(0));
    let y = top.min((vid_y - 1).max(0));

    let width = (vid_x - left - right).max(1);
    let height = (vid_y - top - bottom).max(1);

    (x, y, width, height)
}

/// How wide and how tall a frame pixel is on screen, relatively.
///
/// `pixel_aspect` is the sample aspect ratio, how wide a frame pixel is for
/// its height, before the transform. Under a rotation the frame stays at its
/// unrotated size and the turned picture is squeezed into it, so a 1920x1080
/// frame of square pixels then holds a picture 1080 wide and 1920 tall.
pub fn calc_frame_pixel_shape(
    frame_size: (i64, i64),
    transform: Option<VideoTransform>,
    pixel_aspect: f64,
) -> (f64, f64) {
    if !is_rotation(transform) {
        return (pixel_aspect, 1.0);
    }

    let (frame_w, frame_h) = frame_size;

    (frame_h as f64 / frame_w as f64, frame_w as f64 * pixel_aspect / frame_h as f64)
}

/// How wide and how tall to make a frame pixel for the picture to have its
/// shape and lose nothing, in whole frame pixels of square ones.
///
/// Pixels not square widen the picture or make it taller, as VLC does, rather
/// than shrink it the other way.
///
/// `(0, 0)` where the frame or the pixel aspect says nothing usable: upstream
/// divides by zero there (recorded in the oracle's `errors.json`), and every
/// caller of this one guards it, so the port answers instead of panicking.
pub fn calc_full_pixel_shape(
    frame_size: (i64, i64),
    transform: Option<VideoTransform>,
    pixel_aspect: f64,
) -> (f64, f64) {
    let (unit_x, unit_y) = calc_frame_pixel_shape(frame_size, transform, pixel_aspect);
    let (square_x, square_y) = calc_frame_pixel_shape(frame_size, transform, 1.0);

    if unit_x <= 0.0 || unit_y <= 0.0 {
        return (0.0, 0.0);
    }

    let grown = (square_x / unit_x).max(square_y / unit_y).max(1.0);

    (unit_x * grown, unit_y * grown)
}

/// How wide the picture is for its height on screen: what the crop keeps of
/// the frame, turned and in pixels as wide as `pixel_aspect` says.
///
/// `None` where there is no frame to work it out from.
pub fn calc_picture_shape(
    frame_size: (i64, i64),
    crop: VideoCrop,
    transform: Option<VideoTransform>,
    pixel_aspect: f64,
) -> Option<f64> {
    if frame_size.0 <= 0 || frame_size.1 <= 0 || pixel_aspect <= 0.0 {
        return None;
    }

    let (_, _, region_w, region_h) = calc_crop_region(frame_size, crop);
    let (unit_x, unit_y) = calc_frame_pixel_shape(frame_size, transform, pixel_aspect);

    Some(region_w as f64 * unit_x / (region_h as f64 * unit_y))
}

/// How wide for its height a ratio as VLC writes one says: `"16:9"`,
/// `"2.35:1"`. `None` for anything else, an empty one among them.
///
/// Splits on the first `:` only, so `"16:9:1"` is `None`; the ratio must be
/// within [`MIN_ASPECT_RATIO`]..=[`MAX_ASPECT_RATIO`]; every malformed string
/// is `None`, never a panic.
pub fn parse_aspect_ratio(text: &str) -> Option<f64> {
    let (width, height) = text.split_once(':')?;

    let width = python_float(width)?;
    let height = python_float(height)?;

    if height == 0.0 {
        return None;
    }

    let ratio = width / height;

    if !(MIN_ASPECT_RATIO..=MAX_ASPECT_RATIO).contains(&ratio) {
        return None;
    }

    Some(ratio)
}

/// How wide a frame pixel is shown, for the whole frame to be shown in the
/// aspect ratio picked, as it is shown.
///
/// `pixel_aspect`, the video's own, where none is picked or there is no frame
/// to work it out from. The frame is as it is shown: turned where the file
/// says to show it on its side, and the result too.
pub fn calc_shown_pixel_aspect(
    frame_size: (i64, i64),
    transform: Option<VideoTransform>,
    aspect_ratio: &str,
    pixel_aspect: f64,
) -> f64 {
    let Some(ratio) = parse_aspect_ratio(aspect_ratio) else {
        return pixel_aspect;
    };

    let (frame_w, frame_h) = frame_size;

    if frame_w.min(frame_h) <= 0 {
        return pixel_aspect;
    }

    if is_rotation(transform) {
        return frame_h as f64 / (frame_w as f64 * ratio);
    }

    ratio * frame_h as f64 / frame_w as f64
}

/// The crop that cuts the picture to the shape picked, as it is shown:
/// `"2.35:1"`. Taken evenly off the two sides it is too long between, in
/// frame pixels, the frame's pixels as wide as `pixel_aspect` says.
///
/// No crop where there is no ratio, or no frame to work it out from.
pub fn calc_ratio_crop(
    frame_size: (i64, i64),
    transform: Option<VideoTransform>,
    crop_ratio: &str,
    pixel_aspect: f64,
) -> VideoCrop {
    let Some(ratio) = parse_aspect_ratio(crop_ratio) else {
        return VideoCrop::default();
    };

    let (frame_w, frame_h) = frame_size;

    if frame_w.min(frame_h) <= 0 || pixel_aspect <= 0.0 {
        return VideoCrop::default();
    }

    let (unit_x, unit_y) = calc_frame_pixel_shape(frame_size, transform, pixel_aspect);
    let shown_w = frame_w as f64 * unit_x;
    let shown_h = frame_h as f64 * unit_y;

    if shown_w > shown_h * ratio {
        let kept = round_i64(shown_h * ratio / unit_x).clamp(1, frame_w);
        let left = floor_div(frame_w - kept, 2);

        return VideoCrop([left, 0, frame_w - kept - left, 0]);
    }

    let kept = round_i64(shown_w / ratio / unit_y).clamp(1, frame_h);
    let top = floor_div(frame_h - kept, 2);

    VideoCrop([0, top, 0, frame_h - kept - top])
}

/// The size at which the picture, in its shape, has all that it holds.
///
/// `(0, 0)` for a frame with a side of 0, and for a pixel aspect of 0 or less,
/// where upstream raises `ZeroDivisionError` (see
/// [`calc_full_pixel_shape`]).
pub fn calc_full_size(
    picture_size: (i64, i64),
    transform: Option<VideoTransform>,
    pixel_aspect: f64,
) -> (i64, i64) {
    if picture_size.0 == 0 || picture_size.1 == 0 {
        return (0, 0);
    }

    if pixel_aspect <= 0.0 {
        return (0, 0);
    }

    let (full_x, full_y) = calc_full_pixel_shape(picture_size, transform, pixel_aspect);

    (
        round_i64(picture_size.0 as f64 * full_x).max(1),
        round_i64(picture_size.1 as f64 * full_y).max(1),
    )
}

/// The override that shows the whole frame in the shape it has: its size on
/// screen as far as whole pixels go, `(0, 0)` where there is no frame
/// (upstream `_whole_override`).
pub(crate) fn whole_override(
    frame_size: (i64, i64),
    transform: Option<VideoTransform>,
    pixel_aspect: f64,
) -> (i64, i64) {
    let (frame_w, frame_h) = frame_size;

    if frame_w.min(frame_h) <= 0 {
        return (0, 0);
    }

    let (unit_x, unit_y) = calc_frame_pixel_shape(frame_size, transform, pixel_aspect);

    (
        round_i64(frame_w as f64 * unit_x).max(1),
        round_i64(frame_h as f64 * unit_y).max(1),
    )
}

/// Python's `float(text)`, as far as the aspect-ratio strings need it.
///
/// Surrounding whitespace is allowed (Python's `float` strips it), underscores
/// between digits are allowed, and everything else Rust's `f64` parser rejects
/// (`"0x10"`, `"1 6"`, `""`) is `None` — as is anything Rust accepts that
/// Python does not. `"inf"`/`"nan"` parse, and are then rejected by the range
/// check, exactly as upstream's are.
fn python_float(text: &str) -> Option<f64> {
    let trimmed = text.trim_matches(char::is_whitespace);

    if trimmed.is_empty() {
        return None;
    }

    let cleaned = strip_digit_underscores(trimmed)?;

    cleaned.parse::<f64>().ok()
}

/// Remove the underscores Python allows between digits, `None` for one
/// anywhere else. Shared with `placement`'s `int()` parsing, which accepts the
/// same numbers.
pub(crate) fn strip_digit_underscores(text: &str) -> Option<String> {
    if !text.contains('_') {
        return Some(text.to_owned());
    }

    let characters: Vec<char> = text.chars().collect();
    let mut cleaned = String::with_capacity(text.len());

    for (index, character) in characters.iter().enumerate() {
        if *character == '_' {
            let after_digit = index > 0 && characters[index - 1].is_ascii_digit();
            let before_digit = characters
                .get(index + 1)
                .is_some_and(|next| next.is_ascii_digit());

            if !after_digit || !before_digit {
                return None;
            }

            continue;
        }

        cleaned.push(*character);
    }

    Some(cleaned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_region_clamps_to_the_frame() {
        assert_eq!(
            calc_crop_region((1920, 1080), VideoCrop([0, 0, 0, 0])),
            (0, 0, 1920, 1080)
        );
        assert_eq!(
            calc_crop_region((1920, 1080), VideoCrop([40, 30, 40, 30])),
            (40, 30, 1840, 1020)
        );
        // Over-cropping leaves one pixel, never a negative region.
        assert_eq!(
            calc_crop_region((100, 50), VideoCrop([500, 400, 500, 400])),
            (99, 49, 1, 1)
        );
        // A frame with no side still answers.
        assert_eq!(
            calc_crop_region((0, 0), VideoCrop([10, 20, 30, 40])),
            (0, 0, 1, 1)
        );
    }

    #[test]
    fn a_rotated_frame_squeezes_the_turned_picture() {
        assert_eq!(
            calc_frame_pixel_shape((1920, 1080), Some(VideoTransform::Rotate90), 1.0),
            (0.5625, 1920.0 / 1080.0)
        );
        // Not a rotation: square pixels stay square.
        assert_eq!(
            calc_frame_pixel_shape((1920, 1080), Some(VideoTransform::Hflip), 1.0),
            (1.0, 1.0)
        );
        assert_eq!(calc_frame_pixel_shape((720, 576), None, 64.0 / 45.0), (64.0 / 45.0, 1.0));
    }

    #[test]
    fn full_pixel_shape_never_shrinks_a_side() {
        let (x, y) = calc_full_pixel_shape((1920, 1080), None, 1.0);
        assert_eq!((x, y), (1.0, 1.0));

        let (x, y) = calc_full_pixel_shape((1920, 1080), None, 2.0);
        assert!(x >= 1.0 && y >= 1.0);
        assert!(x > 1.0, "wide pixels widen the picture");
    }

    #[test]
    fn aspect_ratio_strings_parse_as_upstream_does() {
        assert_eq!(parse_aspect_ratio("16:9"), Some(16.0 / 9.0));
        assert_eq!(parse_aspect_ratio(" 16:9 "), Some(16.0 / 9.0));
        assert_eq!(parse_aspect_ratio("16 : 9"), Some(16.0 / 9.0));
        assert_eq!(parse_aspect_ratio("16:9\n"), Some(16.0 / 9.0));
        assert_eq!(parse_aspect_ratio("1e1:1"), Some(10.0));
        assert_eq!(parse_aspect_ratio("1:1"), Some(1.0));
        assert_eq!(parse_aspect_ratio("1:0.1"), Some(10.0));

        for text in [
            "", "abc", "16", "16:", ":9", "16:9:1", "0:9", "9:0", "0:0", "-16:9", "16:-9",
            "1:0.05", "0.05:1", "10.0001:1", "100:1", "1:100", "inf:1", "nan:1", "1e400:1",
            "0.1", "16,9", "16/9", "＋16:9", "--1:2", "0.0:1", "_16:9",
        ] {
            assert_eq!(parse_aspect_ratio(text), None, "{text:?} must not parse");
        }
    }

    #[test]
    fn shown_pixel_aspect_turns_with_the_picture() {
        // 720x576 shown 16:9: 64/45 wide pixels.
        let aspect = calc_shown_pixel_aspect((720, 576), None, "16:9", 1.0);
        assert!((aspect - 64.0 / 45.0).abs() < 1e-12, "{aspect}");

        // Turned, the sum inverts: the frame is still the unrotated one (VLC
        // squeezes the turned picture into it), and the shape it is shown in
        // comes out as the ratio asked for.
        let turned =
            calc_shown_pixel_aspect((1920, 1080), Some(VideoTransform::Rotate90), "16:9", 1.0);
        assert!(
            (turned - 1080.0 / (1920.0 * (16.0 / 9.0))).abs() < 1e-12,
            "{turned}"
        );
        let shape = calc_picture_shape(
            (1920, 1080),
            VideoCrop::default(),
            Some(VideoTransform::Rotate90),
            turned,
        )
        .expect("a shape");
        assert!((shape - 16.0 / 9.0).abs() < 1e-12, "the turned picture is 16:9: {shape}");

        // Nothing picked, nothing to work it out from: the video's own.
        assert_eq!(calc_shown_pixel_aspect((1920, 1080), None, "", 1.5), 1.5);
        assert_eq!(calc_shown_pixel_aspect((0, 1080), None, "16:9", 1.5), 1.5);
    }

    #[test]
    fn ratio_crop_takes_evenly_off_the_long_sides() {
        // 1920x1080 to 4:3 keeps 1440 wide: 240 off each side.
        assert_eq!(
            calc_ratio_crop((1920, 1080), None, "4:3", 1.0),
            VideoCrop([240, 0, 240, 0])
        );
        // 1920x1080 to 1:1 keeps 1080: 420 off each side.
        assert_eq!(
            calc_ratio_crop((1920, 1080), None, "1:1", 1.0),
            VideoCrop([420, 0, 420, 0])
        );
        // A tall frame cut to 16:9 keeps 608 rows: 656 off the top and bottom.
        assert_eq!(
            calc_ratio_crop((1080, 1920), None, "16:9", 1.0),
            VideoCrop([0, 656, 0, 656])
        );
        // Nothing picked or an unusable frame: no crop.
        assert_eq!(
            calc_ratio_crop((1920, 1080), None, "", 1.0),
            VideoCrop::default()
        );
        assert_eq!(
            calc_ratio_crop((0, 1080), None, "4:3", 1.0),
            VideoCrop::default()
        );
        assert_eq!(
            calc_ratio_crop((1920, 1080), None, "4:3", 0.0),
            VideoCrop::default()
        );
    }

    #[test]
    fn full_size_keeps_whole_pixels_of_square_ones() {
        assert_eq!(calc_full_size((1920, 1080), None, 1.0), (1920, 1080));
        assert_eq!(calc_full_size((0, 1080), None, 1.0), (0, 0));
        // Upstream raises here; the port answers (see the oracle's errors.json).
        assert_eq!(calc_full_size((1920, 1080), None, 0.0), (0, 0));
    }

    #[test]
    fn whole_override_is_the_shape_the_whole_frame_has() {
        assert_eq!(whole_override((1920, 1080), None, 1.0), (1920, 1080));
        assert_eq!(whole_override((0, 0), None, 1.0), (0, 0));
    }
}
