//! Moving and zooming the picture: shifts, moves, drags, zooms about a point,
//! and the view-sharing a synced grid needs.
//!
//! Upstream `gridplayer/utils/aspect_calc.py`: `calc_view_shift`,
//! `calc_shift_range`, `calc_view_step`, `calc_moved_shift`,
//! `calc_dragged_shift`, `calc_zoomed_shift`, `calc_selection_zoom`,
//! `calc_shared_view` and `calc_followed_view`.
//!
//! Every shift here is in **whole frame pixels**, positive right and down,
//! measured from the anchor's place. `moved`, `focus` and `selection` are in
//! pane pixels (pointer travel, a pane point, a selection), because that is
//! what the user's pointer reports.

use crate::playlist::enums::VideoTransform;
use crate::playlist::model::VideoShift;

use super::arith::{ROUNDING_SLACK, floor_div, floor_i64, half_up_i64, round_i64};
use super::placement::{Fit, bounds, picture_position};
use super::view::{AxisPlace, Rect, SHIFT_STEP, SharedView, ViewParams, anchor_position};

/// The shift the picture really stands at, in whole frame pixels: what was
/// asked for where it is within the bounds [`calc_view_placement`] holds the
/// picture in, the nearest shift that is where it would take the picture past
/// them.
///
/// A move goes from here, not from wherever past a bound the picture was held
/// at, which would take presses to come back from without anything moving.
pub fn calc_view_shift(
    frame_size: (i64, i64),
    pane_size: (f64, f64),
    view: &ViewParams,
    transform: Option<VideoTransform>,
    pixel_aspect: f64,
) -> VideoShift {
    let (lowest, highest) = calc_shift_range(frame_size, pane_size, view, transform, pixel_aspect);

    VideoShift([
        view.shift.0[0].clamp(lowest.0[0], highest.0[0]),
        view.shift.0[1].clamp(lowest.0[1], highest.0[1]),
    ])
}

/// The least and the most the shift can be, in whole frame pixels: as far as
/// the bounds [`calc_view_placement`] holds the picture in let it go, from the
/// anchor's place, left and up and then right and down.
///
/// 0 is always in it. Both bounds are the shift as it is where there is nothing
/// to work it out from.
pub fn calc_shift_range(
    frame_size: (i64, i64),
    pane_size: (f64, f64),
    view: &ViewParams,
    transform: Option<VideoTransform>,
    pixel_aspect: f64,
) -> (VideoShift, VideoShift) {
    let Some(fit) = Fit::of(frame_size, pane_size, view, transform, pixel_aspect) else {
        return (view.shift, view.shift);
    };

    let (pane_w, pane_h) = pane_size;
    let (anchor_x, anchor_y) = anchor_position(view.anchor);

    let (lowest_x, highest_x) = shift_range(
        bounds(pane_w, fit.picture_w(), view.is_shift_past_edges),
        (pane_w - fit.picture_w()) * anchor_x,
        fit.per_x,
    );
    let (lowest_y, highest_y) = shift_range(
        bounds(pane_h, fit.picture_h(), view.is_shift_past_edges),
        (pane_h - fit.picture_h()) * anchor_y,
        fit.per_y,
    );

    (
        VideoShift([lowest_x, lowest_y]),
        VideoShift([highest_x, highest_y]),
    )
}

/// What one move right and one move down add to the shift, in whole frame
/// pixels.
///
/// A share of the part on show, so a press goes as far on screen however big
/// the video is and however far it is zoomed, taken from the part on show while
/// the picture is within the edges. `(0, 0)` where there is nothing to work it
/// out from.
pub fn calc_view_step(
    frame_size: (i64, i64),
    pane_size: (f64, f64),
    view: &ViewParams,
    transform: Option<VideoTransform>,
    pixel_aspect: f64,
) -> (i64, i64) {
    let Some(fit) = Fit::of(frame_size, pane_size, view, transform, pixel_aspect) else {
        return (0, 0);
    };

    let (pane_w, pane_h) = pane_size;

    (
        step(
            fit.picture_w().min(pane_w) / fit.per_x,
            fit.picture_w() > pane_w + ROUNDING_SLACK,
        ),
        step(
            fit.picture_h().min(pane_h) / fit.per_y,
            fit.picture_h() > pane_h + ROUNDING_SLACK,
        ),
    )
}

/// The shift so many moves right and down take the picture to (left and up are
/// negative).
///
/// From where the picture stands, a whole step at a time, onto whole steps from
/// the anchor: a move from between two goes as far as the next, so moving back
/// comes back to where it was. Held within the bounds again after.
pub fn calc_moved_shift(
    frame_size: (i64, i64),
    pane_size: (f64, f64),
    view: &ViewParams,
    steps: (i64, i64),
    transform: Option<VideoTransform>,
    pixel_aspect: f64,
) -> VideoShift {
    let shift = calc_view_shift(frame_size, pane_size, view, transform, pixel_aspect);
    let (step_x, step_y) = calc_view_step(frame_size, pane_size, view, transform, pixel_aspect);

    let moved = view.with_shift(VideoShift([
        on_steps(shift.0[0], steps.0 * step_x, step_x.abs()),
        on_steps(shift.0[1], steps.1 * step_y, step_y.abs()),
    ]));

    calc_view_shift(frame_size, pane_size, &moved, transform, pixel_aspect)
}

/// The shift the picture goes to, dragged along with the pointer, and what of
/// the move is left over.
///
/// `moved` is how far the pointer went, right and down, in pane pixels; the
/// picture goes the same way as far, from where it stands, in whole frame
/// pixels and held within the bounds after. What is left over — less than a
/// frame pixel each way — is for the next move to go on from, so a slow drag of
/// a zoomed-in picture still gets somewhere. Nothing is left over where the
/// picture was held: going back takes it back at once.
pub fn calc_dragged_shift(
    frame_size: (i64, i64),
    pane_size: (f64, f64),
    view: &ViewParams,
    moved: (f64, f64),
    transform: Option<VideoTransform>,
    pixel_aspect: f64,
) -> (VideoShift, (f64, f64)) {
    let Some(fit) = Fit::of(frame_size, pane_size, view, transform, pixel_aspect) else {
        return (view.shift, (0.0, 0.0));
    };

    let (lowest, highest) = calc_shift_range(frame_size, pane_size, view, transform, pixel_aspect);
    let shift = calc_view_shift(frame_size, pane_size, view, transform, pixel_aspect);

    let (shift_x, left_x) = dragged(
        shift.0[0],
        moved.0,
        fit.per_x,
        lowest.0[0],
        highest.0[0],
    );
    let (shift_y, left_y) = dragged(
        shift.0[1],
        moved.1,
        fit.per_y,
        lowest.0[1],
        highest.0[1],
    );

    (VideoShift([shift_x, shift_y]), (left_x, left_y))
}

/// The shift that keeps what is under a pane point there, zoomed, and the frame
/// point kept on each axis for the next zoom about the same focus.
///
/// `focus` is the point in pane pixels. Over no picture, the nearest part of
/// the picture on show is the one that stays. On an axis where the zoomed
/// picture is no bigger than the pane, it goes to the anchor's place instead
/// (not past the edges, where the picture stands wherever it is put). Held
/// within the bounds after, so near an edge the point slides out from under the
/// focus rather than black coming in.
///
/// `kept` is the frame point from each axis's near edge kept under the focus,
/// so the next zoom about the same focus keeps its place instead of wandering
/// by up to half a frame pixel a notch.
pub fn calc_zoomed_shift(
    frame_size: (i64, i64),
    pane_size: (f64, f64),
    view: &ViewParams,
    scale: f64,
    focus: (f64, f64),
    transform: Option<VideoTransform>,
    kept: (Option<f64>, Option<f64>),
    pixel_aspect: f64,
) -> (VideoShift, (Option<f64>, Option<f64>)) {
    let fit = Fit::of(frame_size, pane_size, view, transform, pixel_aspect);
    let zoomed = view.with_scale(scale);
    let zoomed_fit = Fit::of(frame_size, pane_size, &zoomed, transform, pixel_aspect);

    let (Some(fit), Some(zoomed_fit)) = (fit, zoomed_fit) else {
        return (view.shift, (None, None));
    };

    let (pane_w, pane_h) = pane_size;
    let (anchor_x, anchor_y) = anchor_position(view.anchor);
    let (left, top) = picture_position(&fit, pane_size, view);

    let (wanted_x, kept_x) = zoomed_shift(
        pane_w,
        (left, fit.picture_w(), fit.per_x),
        (zoomed_fit.picture_w(), zoomed_fit.per_x),
        anchor_x,
        focus.0,
        kept.0,
        view.is_shift_past_edges,
    );
    let (wanted_y, kept_y) = zoomed_shift(
        pane_h,
        (top, fit.picture_h(), fit.per_y),
        (zoomed_fit.picture_h(), zoomed_fit.per_y),
        anchor_y,
        focus.1,
        kept.1,
        view.is_shift_past_edges,
    );

    let shift = calc_view_shift(
        frame_size,
        pane_size,
        &zoomed.with_shift(VideoShift([wanted_x, wanted_y])),
        transform,
        pixel_aspect,
    );

    (
        shift,
        (
            if shift.0[0] == wanted_x { kept_x } else { None },
            if shift.0[1] == wanted_y { kept_y } else { None },
        ),
    )
}

/// The zoom and shift that fit a part of the picture into the pane.
///
/// `selection` is `(x, y, width, height)` in pane pixels: what of it is over the
/// picture on show is fitted whole into the pane and put in its middle, never
/// zoomed out. Up to `max_scale`, and the scale is in hundredths, down. `room`
/// is how much of the pane the selection may take, all of it if `None`.
///
/// `None` where nothing of the selection is over the picture, and where there
/// is nothing to work it out from.
pub fn calc_selection_zoom(
    frame_size: (i64, i64),
    pane_size: (f64, f64),
    view: &ViewParams,
    selection: Rect,
    transform: Option<VideoTransform>,
    max_scale: f64,
    room: Option<(f64, f64)>,
    pixel_aspect: f64,
) -> Option<(f64, VideoShift)> {
    let fit = Fit::of(frame_size, pane_size, view, transform, pixel_aspect)?;

    let (pane_w, pane_h) = pane_size;
    let (left, top) = picture_position(&fit, pane_size, view);

    let (start_x, end_x) = over_picture(selection.x, selection.width, left, fit.picture_w());
    let (start_y, end_y) = over_picture(selection.y, selection.height, top, fit.picture_h());

    let (start_x, end_x) = (start_x.max(0.0), end_x.min(pane_w));
    let (start_y, end_y) = (start_y.max(0.0), end_y.min(pane_h));

    if end_x - start_x <= ROUNDING_SLACK || end_y - start_y <= ROUNDING_SLACK {
        return None;
    }

    let (room_w, room_h) = room.unwrap_or(pane_size);
    let by = (room_w / (end_x - start_x)).min(room_h / (end_y - start_y));
    let scale = (view.scale * by).min(max_scale);
    let scale = ((scale * 100.0 + ROUNDING_SLACK).floor() / 100.0).max(view.scale);

    let zoomed = view.with_scale(scale);
    let zoomed_fit = Fit::of(frame_size, pane_size, &zoomed, transform, pixel_aspect)?;
    let (anchor_x, anchor_y) = anchor_position(view.anchor);

    // The selection's middle, kept at the pane's: the point is in frame pixels
    // from the picture's near edge.
    let (wanted_x, _) = zoomed_shift(
        pane_w,
        (left, fit.picture_w(), fit.per_x),
        (zoomed_fit.picture_w(), zoomed_fit.per_x),
        anchor_x,
        pane_w / 2.0,
        Some(((start_x + end_x) / 2.0 - left) / fit.per_x),
        view.is_shift_past_edges,
    );
    let (wanted_y, _) = zoomed_shift(
        pane_h,
        (top, fit.picture_h(), fit.per_y),
        (zoomed_fit.picture_h(), zoomed_fit.per_y),
        anchor_y,
        pane_h / 2.0,
        Some(((start_y + end_y) / 2.0 - top) / fit.per_y),
        view.is_shift_past_edges,
    );

    let shift = calc_view_shift(
        frame_size,
        pane_size,
        &zoomed.with_shift(VideoShift([wanted_x, wanted_y])),
        transform,
        pixel_aspect,
    );

    Some((scale, shift))
}

/// Where a picture is in its pane, for other videos to show the same part.
///
/// The scale and the anchor go as they are. On an axis where the picture is
/// bigger than the pane, the point of it at the pane's middle, a share of the
/// picture; where it is smaller, where it stands in the room beside it, a share
/// of the room. Where it fits exactly, at the anchor's place, or the point at
/// the middle where it has been moved past the edges.
pub fn calc_shared_view(
    frame_size: (i64, i64),
    pane_size: (f64, f64),
    view: &ViewParams,
    transform: Option<VideoTransform>,
    pixel_aspect: f64,
) -> Option<SharedView> {
    let fit = Fit::of(frame_size, pane_size, view, transform, pixel_aspect)?;

    let (pane_w, pane_h) = pane_size;
    let (anchor_x, anchor_y) = anchor_position(view.anchor);
    let (left, top) = picture_position(&fit, pane_size, view);
    let shift = calc_view_shift(frame_size, pane_size, view, transform, pixel_aspect);

    Some(SharedView {
        view: view.with_shift(shift),
        frame_size,
        pane_size,
        transform,
        place_x: axis_place(pane_w, fit.picture_w(), left, anchor_x),
        place_y: axis_place(pane_h, fit.picture_h(), top, anchor_y),
        pixel_aspect,
    })
}

/// This video's view, showing the part of its picture another one shows.
///
/// The scale and the anchor are the shared ones, the rest of the view this
/// video's own. The same video in a pane the same takes the shift as it is; any
/// other puts its picture where the other's stands, to the nearest whole frame
/// pixel. Held within its own bounds either way.
pub fn calc_followed_view(
    frame_size: (i64, i64),
    pane_size: (f64, f64),
    view: &ViewParams,
    shared: &SharedView,
    transform: Option<VideoTransform>,
    pixel_aspect: f64,
) -> Option<ViewParams> {
    let followed = view.with_scale_anchor(shared.view.scale, shared.view.anchor);

    let fit = Fit::of(frame_size, pane_size, &followed, transform, pixel_aspect)?;

    let is_same = frame_size == shared.frame_size
        && pane_size == shared.pane_size
        && transform == shared.transform
        && pixel_aspect == shared.pixel_aspect
        && view.crop == shared.view.crop
        && view.cell_view_mode == shared.view.cell_view_mode
        && view.fill_limit == shared.view.fill_limit;

    let shift = if is_same {
        shared.view.shift
    } else {
        let (pane_w, pane_h) = pane_size;
        let (anchor_x, anchor_y) = anchor_position(followed.anchor);

        VideoShift([
            followed_shift(pane_w, fit.picture_w(), fit.per_x, anchor_x, shared.place_x),
            followed_shift(pane_h, fit.picture_h(), fit.per_y, anchor_y, shared.place_y),
        ])
    };

    let followed = followed.with_shift(shift);

    Some(followed.with_shift(calc_view_shift(
        frame_size,
        pane_size,
        &followed,
        transform,
        pixel_aspect,
    )))
}

/// One whole step of a move.
fn step(shown: f64, is_bigger_than_pane: bool) -> i64 {
    let step = round_i64(shown * SHIFT_STEP).max(1);

    if is_bigger_than_pane { -step } else { step }
}

/// The shift moved so many pane pixels, and what is left over of them.
fn dragged(shift: i64, moved: f64, per: f64, lowest: i64, highest: i64) -> (i64, f64) {
    let wanted = shift as f64 + moved / per;
    let whole = half_up_i64(wanted);
    let held = whole.clamp(lowest, highest);

    if held != whole {
        return (held, 0.0);
    }

    (held, (wanted - held as f64) * per)
}

/// One axis of [`calc_zoomed_shift`]: the shift wanted, and the point kept.
fn zoomed_shift(
    pane: f64,
    before: (f64, f64, f64),
    after: (f64, f64),
    anchor: f64,
    focus: f64,
    kept: Option<f64>,
    is_shift_past_edges: bool,
) -> (i64, Option<f64>) {
    let (start, picture, per) = before;
    let (zoomed_picture, zoomed_per) = after;

    if !is_shift_past_edges && zoomed_picture <= pane + ROUNDING_SLACK {
        return (0, None);
    }

    let (at, point, is_kept) = match kept {
        None => {
            // The nearest part of the picture on show, which is not kept for
            // the next zoom where it is not the focus: it moves as it zooms.
            let at = focus.max(start).max(0.0).min(start + picture).min(pane);
            let point = (at - start) / per;
            let is_kept = (at - focus).abs() <= ROUNDING_SLACK;

            (at, point, is_kept)
        }
        Some(kept) => (focus, kept, true),
    };

    let near = at - point * zoomed_per;
    let wanted = (near - (pane - zoomed_picture) * anchor) / zoomed_per;

    (half_up_i64(wanted), if is_kept { Some(point) } else { None })
}

/// One axis of [`calc_shared_view`]: the picture's near edge at `start`.
fn axis_place(pane: f64, picture: f64, start: f64, anchor: f64) -> AxisPlace {
    let room = pane - picture;

    if room > ROUNDING_SLACK {
        return AxisPlace {
            is_middle: false,
            share: start / room,
        };
    }

    if room >= -ROUNDING_SLACK && start.abs() <= ROUNDING_SLACK {
        return AxisPlace {
            is_middle: false,
            share: anchor,
        };
    }

    AxisPlace {
        is_middle: true,
        share: (pane / 2.0 - start) / picture,
    }
}

/// One axis of [`calc_followed_view`]: the shift that puts the picture there.
fn followed_shift(pane: f64, picture: f64, per: f64, anchor: f64, place: AxisPlace) -> i64 {
    let room = pane - picture;

    let start = if place.is_middle {
        pane / 2.0 - place.share * picture
    } else {
        place.share * room
    };

    // `math.floor((start - room * anchor) / per + 0.5)`: ties up, not a
    // second half added to `half_up`'s own.
    floor_i64((start - room * anchor) / per + 0.5)
}

/// Where a stretch of one axis starts and ends over the picture.
fn over_picture(start: f64, length: f64, picture_start: f64, picture: f64) -> (f64, f64) {
    (
        start.max(picture_start),
        (start + length).min(picture_start + picture),
    )
}

/// The shift moved by so many whole steps, onto whole steps.
fn on_steps(shift: i64, by: i64, step: i64) -> i64 {
    if by == 0 || step == 0 {
        return shift;
    }

    let count = floor_div(by, step);

    if by > 0 {
        (floor_div(shift, step) + count) * step
    } else {
        (-floor_div(-shift, step) + count) * step
    }
}

/// The lowest and highest shifts for one axis, from the bounds it may go in.
fn shift_range(limits: (f64, f64), anchored: f64, per: f64) -> (i64, i64) {
    // 0 is always within: no shift leaves the picture at the anchor's place in
    // the room, which is inside the bounds either way.
    let lowest = ((limits.0 - anchored) / per - ROUNDING_SLACK).ceil() as i64;
    let highest = ((limits.1 - anchored) / per + ROUNDING_SLACK).floor() as i64;

    (lowest, highest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::placement::calc_view_placement;
    use crate::playlist::enums::{VideoAnchor, VideoCellViewMode};

    fn fit_view() -> ViewParams {
        ViewParams {
            cell_view_mode: VideoCellViewMode::Fit,
            ..ViewParams::default()
        }
    }

    #[test]
    fn shift_range_is_zero_when_the_picture_is_cut_to_the_pane() {
        // Stretch fills the pane exactly: no shift is possible within the edges.
        let view = ViewParams {
            cell_view_mode: VideoCellViewMode::Stretch,
            ..ViewParams::default()
        };
        let (lowest, highest) = calc_shift_range((1920, 1080), (1600.0, 900.0), &view, None, 1.0);

        assert_eq!(lowest.0, [0, 0]);
        assert_eq!(highest.0, [0, 0]);
    }

    #[test]
    fn a_zoomed_picture_can_be_panned_by_what_is_hidden() {
        let mut view = fit_view();
        view.scale = 2.0;

        let (lowest, highest) = calc_shift_range((1920, 1080), (800.0, 600.0), &view, None, 1.0);
        // Zoomed 2x, the picture is 2x the pane: half the picture's width is
        // hidden, in frame pixels.
        assert!(lowest.0[0] < 0 && highest.0[0] > 0);
        assert_eq!(lowest.0[0], -highest.0[0]);
        assert_eq!(lowest.0[0], -480);
    }

    #[test]
    fn past_edges_allows_more_than_within_them() {
        let mut view = fit_view();
        view.scale = 2.0;
        let within = calc_shift_range((1920, 1080), (800.0, 600.0), &view, None, 1.0);

        view.is_shift_past_edges = true;
        let past = calc_shift_range((1920, 1080), (800.0, 600.0), &view, None, 1.0);

        assert!(past.0.0[0] < within.0.0[0]);
        assert!(past.1.0[0] > within.1.0[0]);
    }

    #[test]
    fn view_shift_clamps_a_shift_left_past_the_bounds() {
        let mut view = fit_view();
        view.scale = 2.0;
        view.shift = VideoShift([100_000, -100_000]);

        let (_, highest) = calc_shift_range((1920, 1080), (800.0, 600.0), &view, None, 1.0);
        let shift = calc_view_shift((1920, 1080), (800.0, 600.0), &view, None, 1.0);

        assert_eq!(shift.0[0], highest.0[0]);
    }

    #[test]
    fn a_move_goes_a_share_of_what_is_on_show() {
        let mut view = fit_view();
        view.scale = 2.0;

        let (step_x, step_y) = calc_view_step((1920, 1080), (800.0, 600.0), &view, None, 1.0);
        // 5% of the 800x600 points on show, in frame pixels at 2x zoom.
        assert_eq!((step_x, step_y), (-48, -36));
    }

    #[test]
    fn moves_land_back_where_they_started() {
        let mut view = fit_view();
        view.scale = 2.0;

        let there = calc_moved_shift((1920, 1080), (800.0, 600.0), &view, (3, -2), None, 1.0);
        assert_ne!(there.0, [0, 0]);

        let moved = view.with_shift(there);
        let back = calc_moved_shift((1920, 1080), (800.0, 600.0), &moved, (-3, 2), None, 1.0);
        assert_eq!(back.0, [0, 0], "a move back onto the anchor lands on it");
    }

    #[test]
    fn a_drag_keeps_the_leftover_for_the_next_move() {
        let mut view = fit_view();
        view.scale = 4.0;

        let (shift, left) =
            calc_dragged_shift((1920, 1080), (800.0, 600.0), &view, (10.5, 0.0), None, 1.0);
        assert!(shift.0[0] > 0, "dragging right moves the picture right");
        assert!(left.0 > 0.0 && left.0 < 1.0, "leftover is under one frame pixel");

        // Held at a bound: nothing is left over, so going back moves at once.
        let mut held = view.clone();
        held.is_shift_past_edges = true;
        let (at_edge, left_over) =
            calc_dragged_shift((1920, 1080), (800.0, 600.0), &held, (100_000.0, 0.0), None, 1.0);
        assert_eq!(left_over.0, 0.0);
        let (back, _) = calc_dragged_shift(
            (1920, 1080),
            (800.0, 600.0),
            &held.with_shift(at_edge),
            (-1.0, 0.0),
            None,
            1.0,
        );
        assert_ne!(back.0[0], at_edge.0[0], "one pixel back moves at once");
    }

    #[test]
    fn zooming_about_a_point_keeps_it_under_the_focus() {
        let view = fit_view();
        let frame = (1920, 1080);
        let pane = (800.0, 600.0);

        let (shift, kept) =
            calc_zoomed_shift(frame, pane, &view, 2.0, (200.0, 150.0), None, (None, None), 1.0);

        // The frame point under (200, 150) before the zoom is under the same
        // point after it.
        let before = calc_view_placement(frame, pane, &view, None, 1.0).expect("a placement");
        let after = calc_view_placement(
            frame,
            pane,
            &view.with_scale(2.0).with_shift(shift),
            None,
            1.0,
        )
        .expect("a placement");

        let frame_point = |placement: crate::geometry::view::ViewPlacement, focus: (f64, f64)| {
            (
                placement.source.x
                    + (focus.0 - placement.target.x) * placement.source.width / placement.target.width,
                placement.source.y
                    + (focus.1 - placement.target.y) * placement.source.height
                        / placement.target.height,
            )
        };

        let (point_x, point_y) = frame_point(before, (200.0, 150.0));
        let (seen_x, seen_y) = frame_point(after, (200.0, 150.0));

        assert!((point_x - seen_x).abs() <= 1.0, "{point_x} vs {seen_x}");
        assert!((point_y - seen_y).abs() <= 1.0, "{point_y} vs {seen_y}");
        assert!(kept.0.is_some() && kept.1.is_some());
    }

    #[test]
    fn zooming_out_to_the_fit_returns_to_the_anchor() {
        let mut view = fit_view();
        view.scale = 3.0;
        view.shift = VideoShift([200, 100]);

        let (shift, kept) =
            calc_zoomed_shift((1920, 1080), (800.0, 600.0), &view, 1.0, (200.0, 150.0), None, (None, None), 1.0);

        assert_eq!(shift.0, [0, 0], "the fit goes back to the anchor's place");
        assert_eq!(kept, (None, None), "nothing is kept where nothing moved");
    }

    #[test]
    fn a_selection_zoom_fits_the_selection_and_lands_in_hundredths() {
        let view = fit_view();
        let selection = Rect::new(100.0, 100.0, 400.0, 300.0);

        let (scale, shift) = calc_selection_zoom(
            (1920, 1080),
            (1600.0, 900.0),
            &view,
            selection,
            None,
            10.0,
            None,
            1.0,
        )
        .expect("a selection over the picture zooms");

        assert!((scale - scale.round()).abs() < 1e-12, "hundredths only: {scale}");
        assert!(scale >= view.scale);
        assert_ne!(shift.0, [0, 0], "the selection's middle moves the picture");

        // Nothing of it over the picture: no zoom.
        let off = Rect::new(5000.0, 5000.0, 10.0, 10.0);
        assert!(
            calc_selection_zoom((1920, 1080), (1600.0, 900.0), &view, off, None, 10.0, None, 1.0)
                .is_none()
        );
    }

    #[test]
    fn a_shared_view_puts_the_same_point_at_the_middle() {
        let mut view = fit_view();
        view.scale = 2.0;
        view.shift = VideoShift([100, 50]);

        let shared = calc_shared_view((1920, 1080), (800.0, 600.0), &view, None, 1.0)
            .expect("a shared view");

        assert!(shared.place_x.is_middle, "a zoomed picture is bigger than the pane");
        assert!(shared.place_y.is_middle);

        // Another video, same pane: it puts the same share of its picture at
        // the middle.
        let followed =
            calc_followed_view((1920, 1080), (800.0, 600.0), &view, &shared, None, 1.0)
                .expect("a followed view");

        assert_eq!(followed.scale, view.scale);
        assert_eq!(followed.anchor, view.anchor);
        assert_eq!(followed.shift, calc_view_shift((1920, 1080), (800.0, 600.0), &view, None, 1.0));
    }

    #[test]
    fn a_different_pane_follows_the_share_and_not_the_pixels() {
        let mut view = fit_view();
        view.scale = 2.0;
        view.shift = VideoShift([100, 50]);

        let shared = calc_shared_view((1920, 1080), (800.0, 600.0), &view, None, 1.0)
            .expect("a shared view");

        let followed = calc_followed_view((1280, 720), (1000.0, 1000.0), &view, &shared, None, 1.0)
            .expect("a followed view");

        assert_eq!(followed.scale, view.scale);
        assert_ne!(followed.shift.0, view.shift.0, "another pane needs another shift");
    }

    #[test]
    fn a_corner_anchor_measures_the_shift_from_its_own_corner() {
        let mut view = fit_view();
        view.scale = 2.0;
        view.anchor = VideoAnchor::TopLeft;

        let (lowest, highest) = calc_shift_range((1920, 1080), (800.0, 600.0), &view, None, 1.0);
        // The anchor pins the top-left: the picture can only move right and
        // down from there while it is bigger than the pane.
        assert_eq!(highest.0[0], 0, "no room left of the anchor's corner");
        assert_eq!(highest.0[1], 0);
        assert!(lowest.0[0] < 0 && lowest.0[1] < 0);
    }
}
