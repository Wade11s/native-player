//! Where a frame goes in a pane, and what of it is on show.
//!
//! Upstream `gridplayer/utils/aspect_calc.py`: `_Fit` with `calc_view_placement`,
//! `calc_picture_rect`, `calc_whole_placement`, `calc_whole_geometry`,
//! `calc_render_size`, `calc_view_borders`, `calc_view_geometry`,
//! `calc_vlc_picture` and `_shape_override`.
//!
//! # Units and orientation
//!
//! `frame_size` is the frame **as the video output gets it**: the stored size
//! turned by the file's own orientation tag (a phone video's 90° rotation is
//! applied before anything here sees it, on both upstream's VLC path and our
//! turn-filter path — see [`super::filters`]). `pane_size` is the cell's size;
//! this module treats it as pixels, and on our side of the fence those are
//! layout points, which is the same arithmetic.
//!
//! A rotation in `transform` (the *user's* rotate/transpose, not the file's
//! tag) does not swap `frame_size`: upstream models VLC 3, which keeps the
//! frame at its unrotated size and squeezes the turned picture into it. See
//! [`super::layout`] for mapping the result onto a buffer the turn filters have
//! already turned.

use crate::playlist::enums::{VideoCellViewMode, VideoTransform};
use crate::playlist::model::VideoCrop;

use super::arith::{Fraction, gcd, round_i64};
use super::shape::{
    calc_crop_region, calc_frame_pixel_shape, calc_full_pixel_shape, strip_digit_underscores,
    whole_override,
};
use super::view::{Rect, ViewParams, ViewPlacement, anchor_position};

/// How big a picture VLC is asked to draw whole: no side past what Direct3D 11
/// allows one, and no more pixels than a couple of such buffers can be spared
/// (upstream `_WHOLE_MAX_SIDE`).
pub const WHOLE_MAX_SIDE: f64 = 16_000.0;
/// The pixel budget beside [`WHOLE_MAX_SIDE`] (upstream `_WHOLE_MAX_PIXELS`).
pub const WHOLE_MAX_PIXELS: f64 = 32_000_000.0;
/// No product in VLC's 32-bit aspect sums may reach this
/// (upstream `_VLC_UINT_LIMIT`).
pub const VLC_UINT_LIMIT: i128 = (1 << 31) - 1;

/// A frame sized for a pane: the region on show and its scale (upstream
/// `_Fit`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    /// The crop region's left edge, in frame pixels.
    pub x: i64,
    /// The crop region's top edge, in frame pixels.
    pub y: i64,
    /// The crop region's width, in frame pixels.
    pub region_w: i64,
    /// The crop region's height, in frame pixels.
    pub region_h: i64,
    /// Pane pixels per frame pixel, across.
    pub per_x: f64,
    /// Pane pixels per frame pixel, down.
    pub per_y: f64,
}

impl Fit {
    /// How wide the picture is in the pane, in pane pixels.
    pub fn picture_w(&self) -> f64 {
        self.region_w as f64 * self.per_x
    }

    /// How tall the picture is in the pane, in pane pixels.
    pub fn picture_h(&self) -> f64 {
        self.region_h as f64 * self.per_y
    }

    /// The frame sized for the pane, `None` when there is nothing to place: no
    /// frame or no pane, no zoom, no pixel aspect.
    pub fn of(
        frame_size: (i64, i64),
        pane_size: (f64, f64),
        view: &ViewParams,
        transform: Option<VideoTransform>,
        pixel_aspect: f64,
    ) -> Option<Self> {
        let (frame_w, frame_h) = frame_size;
        let (pane_w, pane_h) = pane_size;

        if frame_w.min(frame_h) <= 0
            || pane_w <= 0.0
            || pane_h <= 0.0
            || view.scale <= 0.0
            || pixel_aspect <= 0.0
        {
            return None;
        }

        let (x, y, region_w, region_h) = calc_crop_region(frame_size, view.crop);
        let (unit_x, unit_y) = calc_frame_pixel_shape(frame_size, transform, pixel_aspect);

        let mut fit_x = pane_w / (region_w as f64 * unit_x);
        let mut fit_y = pane_h / (region_h as f64 * unit_y);

        match view.cell_view_mode {
            VideoCellViewMode::Fill => {
                if is_fill_too_much(fit_x, fit_y, view.fill_limit) {
                    let fit = fit_x.min(fit_y);
                    fit_x = fit;
                    fit_y = fit;
                } else {
                    let fit = fit_x.max(fit_y);
                    fit_x = fit;
                    fit_y = fit;
                }
            }
            VideoCellViewMode::Fit => {
                let fit = fit_x.min(fit_y);
                fit_x = fit;
                fit_y = fit;
            }
            VideoCellViewMode::Stretch => {}
        }

        Some(Self {
            x,
            y,
            region_w,
            region_h,
            per_x: fit_x * unit_x * view.scale,
            per_y: fit_y * unit_y * view.scale,
        })
    }
}

/// Whether filling the pane would cut more of the picture than the limit
/// allows, a percentage of it.
///
/// Filled, the picture loses on one axis what its fit on that axis falls short
/// of the other's; the zoom goes on top and never decides it.
fn is_fill_too_much(fit_x: f64, fit_y: f64, fill_limit: i64) -> bool {
    if fill_limit >= super::view::NO_FILL_LIMIT {
        return false;
    }

    let cut = 1.0 - fit_x.min(fit_y) / fit_x.max(fit_y);

    cut * 100.0 > fill_limit as f64 + 1e-9
}

/// Where the whole picture's top-left corner goes in the pane.
pub(crate) fn picture_position(fit: &Fit, pane_size: (f64, f64), view: &ViewParams) -> (f64, f64) {
    let (pane_w, pane_h) = pane_size;
    let (anchor_x, anchor_y) = anchor_position(view.anchor);

    let left = hold(
        place(pane_w, fit.picture_w(), anchor_x, view.shift.0[0] as f64 * fit.per_x),
        bounds(pane_w, fit.picture_w(), view.is_shift_past_edges),
    );
    let top = hold(
        place(pane_h, fit.picture_h(), anchor_y, view.shift.0[1] as f64 * fit.per_y),
        bounds(pane_h, fit.picture_h(), view.is_shift_past_edges),
    );

    (left, top)
}

/// `(pane - picture) * anchor + shift`.
fn place(pane: f64, picture: f64, anchor: f64, shift: f64) -> f64 {
    (pane - picture) * anchor + shift
}

/// How far along an axis the picture's near edge can go, both ways.
///
/// Within the edges, as far as leaves no black beside a picture bigger than
/// the pane and cuts none of a smaller one. Past them, as far as leaves half
/// the picture on show, or half the pane covered by one bigger than that,
/// which takes in every place within the edges too.
pub(crate) fn bounds(pane: f64, picture: f64, is_shift_past_edges: bool) -> (f64, f64) {
    if is_shift_past_edges {
        let overlap = pane.min(picture) / 2.0;

        return (overlap - picture, pane - overlap);
    }

    let room = pane - picture;

    (room.min(0.0), room.max(0.0))
}

/// Clamp a position into its bounds.
fn hold(position: f64, limits: (f64, f64)) -> f64 {
    position.max(limits.0).min(limits.1)
}

/// Where a stretch of one axis starts and ends inside the pane.
fn clip(start: f64, length: f64, pane: f64) -> (f64, f64) {
    let clipped_start = start.max(0.0);

    (clipped_start, (start + length).min(pane) - clipped_start)
}

/// Where a frame goes in a pane: the one sum every driver draws from.
///
/// The frame is what the video output gets, after the transform; the crop and
/// the shift are in its pixels, in the orientation the picture is shown in.
///
/// `None` when there is nothing to place: no frame or no pane.
pub fn calc_view_placement(
    frame_size: (i64, i64),
    pane_size: (f64, f64),
    view: &ViewParams,
    transform: Option<VideoTransform>,
    pixel_aspect: f64,
) -> Option<ViewPlacement> {
    let fit = Fit::of(frame_size, pane_size, view, transform, pixel_aspect)?;

    let (pane_w, pane_h) = pane_size;
    let (left, top) = picture_position(&fit, pane_size, view);

    let (target_x, target_w) = clip(left, fit.picture_w(), pane_w);
    let (target_y, target_h) = clip(top, fit.picture_h(), pane_h);

    if target_w <= 0.0 || target_h <= 0.0 {
        return None;
    }

    Some(ViewPlacement {
        source: Rect::new(
            fit.x as f64 + (target_x - left) / fit.per_x,
            fit.y as f64 + (target_y - top) / fit.per_y,
            target_w / fit.per_x,
            target_h / fit.per_y,
        ),
        target: Rect::new(target_x, target_y, target_w, target_h),
    })
}

/// Where all of the picture goes in the pane, past its edges where it is: what
/// the crop keeps, as [`calc_view_placement`] places it before the pane cuts
/// it. `None` when there is nothing to place.
pub fn calc_picture_rect(
    frame_size: (i64, i64),
    pane_size: (f64, f64),
    view: &ViewParams,
    transform: Option<VideoTransform>,
    pixel_aspect: f64,
) -> Option<Rect> {
    let fit = Fit::of(frame_size, pane_size, view, transform, pixel_aspect)?;
    let (left, top) = picture_position(&fit, pane_size, view);

    Some(Rect::new(left, top, fit.picture_w(), fit.picture_h()))
}

/// All of the frame and where it goes, past the pane where it is: the window to
/// put over the frame for a video the file turns or flips as it shows it.
///
/// `None` where that would take too big a window, and where there is nothing to
/// place.
pub fn calc_whole_placement(
    frame_size: (i64, i64),
    pane_size: (f64, f64),
    view: &ViewParams,
    transform: Option<VideoTransform>,
    pixel_aspect: f64,
) -> Option<ViewPlacement> {
    let fit = Fit::of(frame_size, pane_size, view, transform, pixel_aspect)?;

    let (frame_w, frame_h) = frame_size;
    let whole_w = frame_w as f64 * fit.per_x;
    let whole_h = frame_h as f64 * fit.per_y;

    if whole_w.max(whole_h) > WHOLE_MAX_SIDE {
        return None;
    }

    if whole_w * whole_h > WHOLE_MAX_PIXELS {
        return None;
    }

    let (left, top) = picture_position(&fit, pane_size, view);

    Some(ViewPlacement {
        source: Rect::new(0.0, 0.0, frame_w as f64, frame_h as f64),
        target: Rect::new(
            left - fit.x as f64 * fit.per_x,
            top - fit.y as f64 * fit.per_y,
            whole_w,
            whole_h,
        ),
    })
}

/// Aspect override and crop geometry for [`calc_whole_placement`].
///
/// The frame is as VLC has it, stored the way the file has it rather than
/// shown: turned when the file says to show it on its side, and its pixels with
/// it. `None` where there is no whole picture to show.
pub fn calc_whole_geometry(
    frame_size: (i64, i64),
    pane_size: (f64, f64),
    view: &ViewParams,
    transform: Option<VideoTransform>,
    is_turned: bool,
    pixel_aspect: f64,
) -> Option<(String, String)> {
    let (frame_w, frame_h) = frame_size;
    let shown_frame = if is_turned {
        (frame_h, frame_w)
    } else {
        frame_size
    };
    let shown_pixel = if is_turned {
        1.0 / pixel_aspect
    } else {
        pixel_aspect
    };

    let placement = calc_whole_placement(shown_frame, pane_size, view, transform, shown_pixel)?;

    let (mut shape_w, mut shape_h) = (placement.target.width, placement.target.height);

    if is_turned {
        std::mem::swap(&mut shape_w, &mut shape_h);
    }

    let override_shape = shape_override(
        round_i64(shape_w).max(1) as i128,
        round_i64(shape_h).max(1) as i128,
        frame_size,
        frame_size,
    );

    Some(format_view(override_shape, VideoCrop::default()))
}

/// How big to have the whole picture drawn, for what is on show of it.
///
/// As many pixels as the screen shows of it, so what the picture is scaled with
/// and subtitles are at display size, and more when zoomed in, up to what the
/// picture has. With something drawn over it to keep sharp (`sharp_in`), up to
/// as much as fits in that box, if that is more.
///
/// `(0, 0)` for a placement with no source to scale (upstream divides by
/// zero); every placement from [`calc_view_placement`] has a positive one.
pub fn calc_render_size(
    picture_size: (i64, i64),
    placement: &ViewPlacement,
    device_ratio: f64,
    pixel_aspect: f64,
    transform: Option<VideoTransform>,
    sharp_in: Option<(f64, f64)>,
) -> (i64, i64) {
    let (picture_w, picture_h) = picture_size;
    let (full_x, full_y) = calc_full_pixel_shape(picture_size, transform, pixel_aspect);

    let source_w = placement.source.width;
    let source_h = placement.source.height;

    if source_w <= 0.0 || source_h <= 0.0 {
        return (0, 0);
    }

    // device pixels on screen per pixel of the picture
    let scale_x = placement.target.width * device_ratio / source_w;
    let scale_y = placement.target.height * device_ratio / source_h;

    let mut has_room = 1.0;

    if let Some((sharp_w, sharp_h)) = sharp_in {
        has_room = (sharp_w / (picture_w as f64 * full_x))
            .min(sharp_h / (picture_h as f64 * full_y))
            .max(1.0);
    }

    let width = picture_w as f64 * scale_x.min(full_x * has_room);
    let height = picture_h as f64 * scale_y.min(full_y * has_room);

    (round_i64(width).max(2), round_i64(height).max(2))
}

/// What the view cuts off each side of the frame, in whole frame pixels: the
/// crop the hardware drivers have VLC make, zoom and all.
///
/// Just the user crop where there is nothing to work it out from.
pub fn calc_view_borders(
    frame_size: (i64, i64),
    pane_size: (f64, f64),
    view: &ViewParams,
    transform: Option<VideoTransform>,
    pixel_aspect: f64,
) -> VideoCrop {
    let Some(placement) = calc_view_placement(frame_size, pane_size, view, transform, pixel_aspect)
    else {
        return view.crop;
    };

    source_borders(frame_size, placement.source)
}

/// Aspect override and crop geometry strings to pass to libvlc.
///
/// VLC is told to crop the frame to exactly the part on show, zoom included,
/// and to give that part the shape it has on screen. Never `None`: with nothing
/// placeable it falls back to the whole frame's shape plus the user's crop.
pub fn calc_view_geometry(
    frame_size: (i64, i64),
    pane_size: (f64, f64),
    view: &ViewParams,
    transform: Option<VideoTransform>,
    pixel_aspect: f64,
) -> (String, String) {
    let Some(placement) = calc_view_placement(frame_size, pane_size, view, transform, pixel_aspect)
    else {
        let (override_w, override_h) = whole_override(frame_size, transform, pixel_aspect);

        return format_view(
            (override_w as i128, override_h as i128),
            view.crop,
        );
    };

    let borders = source_borders(frame_size, placement.source);
    let (_, _, region_w, region_h) = calc_crop_region(frame_size, borders);

    let override_shape = shape_override(
        round_i64(placement.target.width).max(1) as i128,
        round_i64(placement.target.height).max(1) as i128,
        frame_size,
        (region_w, region_h),
    );

    format_view(override_shape, borders)
}

/// Where VLC 3 puts the picture in a window this size, told the geometry:
/// upstream's emulation of `vout_display_PlacePicture`.
///
/// `None` where VLC goes by the file's own shape, and for a degenerate window.
/// The window size is in whole pixels.
pub fn calc_vlc_picture(
    frame_size: (i64, i64),
    geometry: &(String, String),
    window_size: (i64, i64),
) -> Option<(i64, i64, i64, i64)> {
    let (override_shape, crop) = geometry;
    let (num, den) = parse_override(override_shape)?;

    let (frame_w, frame_h) = (frame_size.0 as i128, frame_size.1 as i128);
    let (window_w, window_h) = (window_size.0 as i128, window_size.1 as i128);

    if num.min(den).min(frame_w).min(frame_h).min(window_w).min(window_h) <= 0 {
        return None;
    }

    let borders = parse_crop_geometry(crop)?;
    let (_, _, region_w, region_h) = calc_crop_region(frame_size, borders);
    let (region_w, region_h) = (region_w as i128, region_h as i128);

    let mut sar_num = num * frame_h;
    let mut sar_den = den * frame_w;
    let shared = gcd(sar_num, sar_den);

    if shared != 0 {
        sar_num /= shared;
        sar_den /= shared;
    }

    let fill_w = region_w * window_h * sar_num / (region_h * sar_den);

    let (width, height) = if fill_w <= window_w {
        (fill_w, window_h)
    } else {
        (
            window_w,
            region_h * window_w * sar_den / (region_w * sar_num),
        )
    };

    Some((
        ((window_w - width) / 2) as i64,
        ((window_h - height) / 2) as i64,
        width as i64,
        height as i64,
    ))
}

/// The aspect override that shows the region in the shape given (upstream
/// `_shape_override`).
///
/// VLC shows the region with `DAR = region_x * sar_num : region_y * sar_den`,
/// the SAR coming from the override `A` through the whole frame:
/// `sar = A_num * vid_y : A_den * vid_x`. The SAR is picked first, as near to
/// what the shape takes as VLC can multiply without overflowing, and the
/// override worked back from it exactly.
///
/// `(0, 0)` — "reset to the native aspect" — for a degenerate shape. Upstream
/// raises `ZeroDivisionError` for `shape_h == 0` (see the oracle's
/// `errors.json`); that path is unreachable through the public functions here,
/// which all pass a height of at least 1.
pub fn shape_override(
    shape_w: i128,
    shape_h: i128,
    frame_size: (i64, i64),
    region_size: (i64, i64),
) -> (i128, i128) {
    let (vid_x, vid_y) = (frame_size.0 as i128, frame_size.1 as i128);
    let (region_x, region_y) = (region_size.0 as i128, region_size.1 as i128);

    if shape_h == 0 || region_x == 0 || vid_x == 0 || vid_y == 0 {
        return (0, 0);
    }

    let sar = bounded(
        Fraction::new(shape_w * region_y, shape_h * region_x),
        sar_term_limit(frame_size, region_size),
    );

    if sar.is_zero() {
        return (0, 0);
    }

    let override_shape = sar.times(&Fraction::new(vid_x, vid_y));

    (override_shape.numerator(), override_shape.denominator())
}

/// How big the SAR's terms can be for VLC's sums on them to fit (upstream
/// `_sar_term_limit`).
fn sar_term_limit(frame_size: (i64, i64), region_size: (i64, i64)) -> i128 {
    let (vid_x, vid_y) = (frame_size.0 as i128, frame_size.1 as i128);
    let region_max = (region_size.0 as i128).max(region_size.1 as i128);

    if vid_x <= 0 || vid_y <= 0 || region_max <= 0 {
        return 1;
    }

    let through_frame = VLC_UINT_LIMIT * gcd(vid_x, vid_y) / (vid_x * vid_y);
    let through_region = VLC_UINT_LIMIT / region_max;

    through_frame.min(through_region).max(1)
}

/// The nearest fraction with neither of its terms past `limit` (upstream
/// `_bounded`).
///
/// `limit_denominator` only bounds the denominator; above 1 it is the
/// numerator that has to be kept down, so the inverse is bounded instead.
fn bounded(value: Fraction, limit: i128) -> Fraction {
    if value >= Fraction::from_integer(1) {
        let inverse = value.inverse().limit_denominator(limit);

        if inverse.is_zero() {
            inverse
        } else {
            inverse.inverse()
        }
    } else {
        value.limit_denominator(limit)
    }
}

/// The borders that leave the source, rounded to whole pixels.
///
/// At least one pixel is left each way, which a tiny region in a wildly
/// mismatched pane could otherwise round away, sending VLC a 0-size crop.
fn source_borders(frame_size: (i64, i64), source: Rect) -> VideoCrop {
    let (frame_w, frame_h) = frame_size;

    // `min(max(.., 0), frame - 1)`: a frame with no side leaves -1, which is
    // upstream's answer too (its callers never pass one).
    let left = round_i64(source.x).max(0).min(frame_w - 1);
    let top = round_i64(source.y).max(0).min(frame_h - 1);
    let right = (frame_w - round_i64(source.x + source.width))
        .max(0)
        .min(frame_w - left - 1);
    let bottom = (frame_h - round_i64(source.y + source.height))
        .max(0)
        .min(frame_h - top - 1);

    VideoCrop([left, top, right, bottom])
}

/// `(override, crop)` as libvlc writes them.
fn format_view(override_shape: (i128, i128), borders: VideoCrop) -> (String, String) {
    let [left, top, right, bottom] = borders.0;

    (
        format!("{}:{}", override_shape.0, override_shape.1),
        format!("+{left}+{top}+{right}+{bottom}"),
    )
}

/// The terms of an `"A:B"` override, `None` for anything else.
fn parse_override(text: &str) -> Option<(i128, i128)> {
    let (num, den) = text.split_once(':')?;
    let num = python_int(num)?;
    let den = python_int(den)?;

    Some((num, den))
}

/// The four margins of an `"+left+top+right+bottom"` crop, `None` for anything
/// else.
fn parse_crop_geometry(text: &str) -> Option<VideoCrop> {
    let mut parts = text.split('+');

    if parts.next()? != "" {
        return None;
    }

    let mut numbers = [0_i64; 4];

    for number in &mut numbers {
        *number = python_int(parts.next()?).and_then(|value| i64::try_from(value).ok())?;
    }

    if parts.next().is_some() {
        return None;
    }

    Some(VideoCrop(numbers))
}

/// Python's `int(text)` for a plain decimal, `None` for anything it rejects.
fn python_int(text: &str) -> Option<i128> {
    let trimmed = text.trim_matches(char::is_whitespace);
    let cleaned = strip_digit_underscores(trimmed)?;

    cleaned.parse::<i128>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playlist::enums::VideoAnchor;

    fn fill_view() -> ViewParams {
        ViewParams::default()
    }

    #[test]
    fn fill_covers_and_fit_letterboxes() {
        let frame = (1920, 1080);
        let pane = (800.0, 600.0);

        let fill = calc_view_placement(frame, pane, &fill_view(), None, 1.0).expect("a placement");
        assert_eq!(fill.target, Rect::new(0.0, 0.0, 800.0, 600.0));
        // 1920x1080 into 800x600 is scaled by 600/1080; the source is cut to
        // what that shows across.
        assert!((fill.source.width - 800.0 * 1080.0 / 600.0).abs() < 1e-9);
        assert!((fill.source.height - 1080.0).abs() < 1e-9);

        let mut fit_view = fill_view();
        fit_view.cell_view_mode = VideoCellViewMode::Fit;
        let fit = calc_view_placement(frame, pane, &fit_view, None, 1.0).expect("a placement");
        assert_eq!(fit.target, Rect::new(0.0, 75.0, 800.0, 450.0));
        assert_eq!(fit.source, Rect::new(0.0, 0.0, 1920.0, 1080.0));

        let mut stretch_view = fill_view();
        stretch_view.cell_view_mode = VideoCellViewMode::Stretch;
        let stretch = calc_view_placement(frame, pane, &stretch_view, None, 1.0).expect("a placement");
        assert_eq!(stretch.target, Rect::new(0.0, 0.0, 800.0, 600.0));
        assert_eq!(stretch.source, Rect::new(0.0, 0.0, 1920.0, 1080.0));
    }

    #[test]
    fn anchoring_moves_the_picture_within_the_pane() {
        let frame = (1920, 1080);
        let pane = (800.0, 600.0);
        let mut view = fill_view();
        view.cell_view_mode = VideoCellViewMode::Fit;
        view.anchor = VideoAnchor::TopLeft;

        let placement = calc_view_placement(frame, pane, &view, None, 1.0).expect("a placement");
        // Fit leaves 150 points of room top and bottom: the anchor puts the
        // picture at the top for TopLeft, and at the far sides for the others.
        assert_eq!(placement.target, Rect::new(0.0, 0.0, 800.0, 450.0));

        view.anchor = VideoAnchor::BottomRight;
        let placement = calc_view_placement(frame, pane, &view, None, 1.0).expect("a placement");
        assert_eq!(placement.target, Rect::new(0.0, 150.0, 800.0, 450.0));
    }

    #[test]
    fn zoom_scales_about_the_anchor_and_shift_moves_from_it() {
        let frame = (1920, 1080);
        let pane = (800.0, 600.0);
        let mut view = fill_view();
        view.scale = 2.0;

        let placement = calc_view_placement(frame, pane, &view, None, 1.0).expect("a placement");
        // Zoomed 2x about the centre: half of what the fit showed is on show.
        assert!((placement.source.width - 1440.0 / 2.0).abs() < 1e-9);
        assert!((placement.source.height - 1080.0 / 2.0).abs() < 1e-9);

        view.shift = crate::playlist::model::VideoShift([100, -50]);
        let shifted = calc_view_placement(frame, pane, &view, None, 1.0).expect("a placement");
        // The picture moves right, so what stays under the pane is more of its
        // left; moving it up shows more of its bottom.
        assert!(
            shifted.source.x < placement.source.x,
            "a right shift shows more of the left of the frame"
        );
        assert!(
            shifted.source.y > placement.source.y,
            "an up shift shows more below"
        );
    }

    #[test]
    fn fill_limit_turns_fill_into_fit() {
        let frame = (1920, 1080);
        let pane = (800.0, 600.0);

        let mut view = fill_view();
        view.fill_limit = 10;
        // Filling loses ~19% of a 16:9 picture off the sides: over the limit.
        let placement = calc_view_placement(frame, pane, &view, None, 1.0).expect("a placement");
        assert_eq!(placement.target, Rect::new(0.0, 75.0, 800.0, 450.0));

        // With room for it, Fill fills again.
        view.fill_limit = super::super::view::NO_FILL_LIMIT;
        let placement = calc_view_placement(frame, pane, &view, None, 1.0).expect("a placement");
        assert_eq!(placement.target, Rect::new(0.0, 0.0, 800.0, 600.0));
    }

    #[test]
    fn nothing_to_place_is_none() {
        let pane = (800.0, 600.0);

        assert!(calc_view_placement((0, 1080), pane, &fill_view(), None, 1.0).is_none());
        assert!(calc_view_placement((1920, 1080), (0.0, 600.0), &fill_view(), None, 1.0).is_none());

        let mut view = fill_view();
        view.scale = 0.0;
        assert!(calc_view_placement((1920, 1080), pane, &view, None, 1.0).is_none());
        assert!(calc_view_placement((1920, 1080), pane, &fill_view(), None, 0.0).is_none());
    }

    #[test]
    fn source_and_target_stay_in_their_own_units() {
        let frame = (1920, 1080);
        let pane = (800.0, 600.0);
        let mut view = fill_view();
        view.crop = VideoCrop([40, 30, 40, 30]);

        let placement = calc_view_placement(frame, pane, &view, None, 1.0).expect("a placement");
        // The source is inside the crop region, in frame pixels.
        assert!(placement.source.x >= 40.0);
        assert!(placement.source.y >= 30.0);
        assert!(placement.source.right() <= 1920.0 - 40.0 + 1e-9);
        assert!(placement.source.bottom() <= 1080.0 - 30.0 + 1e-9);
        // The target is inside the pane, in pane pixels.
        assert!(placement.target.x >= 0.0);
        assert!(placement.target.y >= 0.0);
        assert!(placement.target.right() <= 800.0 + 1e-9);
        assert!(placement.target.bottom() <= 600.0 + 1e-9);
    }

    #[test]
    fn shape_override_reduces_to_the_frame_shape() {
        assert_eq!(shape_override(1600, 900, (1920, 1080), (1920, 1080)), (16, 9));
        assert_eq!(shape_override(0, 900, (1920, 1080), (1920, 1080)), (0, 0));
        // Upstream raises here; the port answers (see errors.json).
        assert_eq!(shape_override(1600, 0, (1920, 1080), (1920, 1080)), (0, 0));
    }

    #[test]
    fn vlc_picture_centres_the_picture() {
        let geometry = ("4:3".to_owned(), "+0+0+0+0".to_owned());
        assert_eq!(
            calc_vlc_picture((1920, 1080), &geometry, (1600, 900)),
            Some((200, 0, 1200, 900))
        );

        let degenerate = ("0:0".to_owned(), "+0+0+0+0".to_owned());
        assert_eq!(calc_vlc_picture((1920, 1080), &degenerate, (800, 600)), None);
    }

    #[test]
    fn geometry_strings_round_trip_through_vlc_placement() {
        let frame = (1920, 1080);
        let pane = (800.0, 600.0);
        let geometry = calc_view_geometry(frame, pane, &fill_view(), None, 1.0);

        assert_eq!(geometry.0, "16:9");
        // Fill cuts 240 columns off each side of a 1920x1080 frame.
        assert_eq!(geometry.1, "+240+0+240+0");
    }

    #[test]
    fn render_size_never_goes_under_two_pixels() {
        let picture = (1920, 1080);
        let placement = ViewPlacement {
            source: Rect::new(0.0, 0.0, 1920.0, 1080.0),
            target: Rect::new(0.0, 0.0, 1.0, 1.0),
        };

        let size = calc_render_size(picture, &placement, 1.0, 1.0, None, None);
        assert_eq!(size, (2, 2), "a tiny target still has to draw something");

        let placement = ViewPlacement {
            source: Rect::new(0.0, 0.0, 1920.0, 1080.0),
            target: Rect::new(0.0, 0.0, 1600.0, 900.0),
        };
        assert_eq!(
            calc_render_size(picture, &placement, 1.0, 1.0, None, None),
            (1600, 900)
        );
        assert_eq!(
            calc_render_size(picture, &placement, 2.0, 1.0, None, None),
            (1920, 1080),
            "never past what the picture has"
        );
    }

    #[test]
    fn view_borders_fall_back_to_the_crop() {
        let view = fill_view();
        assert_eq!(
            calc_view_borders((0, 0), (800.0, 600.0), &view, None, 1.0),
            VideoCrop::default()
        );
    }
}
