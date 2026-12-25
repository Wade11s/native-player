//! The one call a renderer or the engine makes: given the frame as the video
//! output has it, the cell's size and the user's view, where does the picture
//! go and what part of the frame does that show?
//!
//! [`compute_picture_layout`] is upstream's own composition order, the one
//! `VideoFrameBase.adjust_view` and the VLC player's `_apply_view` perform:
//!
//! 1. the sample aspect the picture is shown with, from the picked
//!    `aspect_ratio` ([`calc_shown_pixel_aspect`]);
//! 2. the margins the picture is cut by: the picked `crop_ratio`'s, which
//!    replace the stored `crop` margins ([`calc_ratio_crop`]);
//! 3. the placement ([`calc_view_placement`]) and the unclipped picture rect
//!    ([`calc_picture_rect`]) from the view with those margins.
//!
//! # Coordinates, once and for all
//!
//! - **`frame` size** is the frame *as the video output gets it*: the stored
//!   size turned by the file's own orientation tag
//!   ([`FrameInfo::from_stored`]), because both upstream's VLC path and our
//!   `vf` turn filters turn it before anything is drawn.
//! - **`pane` size** is the cell's size in layout points. The arithmetic is
//!   upstream's pane pixels; on our side a point is what a cell is measured in.
//! - **`placement.source`** is in `frame` pixels — the part of the frame on
//!   show — and **`placement.target`** is in pane points — where it goes,
//!   clipped inside the cell.
//! - **`source_uv`** is `placement.source` divided by the frame's size:
//!   `u0 = x / frame_w`, `v0 = y / frame_h`, `u1 = (x + width) / frame_w`,
//!   `v1 = (y + height) / frame_h`, with `(0, 0)` the frame's top-left as mpv
//!   writes its rows into the texture. Row 0 is the top, so no V flip. It is
//!   clamped into `[0, 1]` so sampling can never wrap or smear.
//! - **`buffer_uv`** is the same region after the `vf` turn and flip, in the
//!   buffer the renderer actually samples: its size is the frame with its sides
//!   swapped for a 90°/270° turn, and the region is carried through the turn
//!   and then the mirror, so it holds the same picture content as `source`
//!   does. Feed this one to the shader; see
//!   [`source_rect_in_render_buffer`].
//!
//! The rotation in `transform` is **not** applied to `frame` by the geometry:
//! upstream models VLC 3, which keeps the frame at its unrotated size and
//! squeezes the turned picture into it, so [`super::shape::calc_frame_pixel_shape`]
//! transposes the pixel shape instead. Rendering the squeezed frame straight
//! would stretch it, which is why the renderer samples the turned buffer
//! through [`source_rect_in_render_buffer`] rather than drawing `source` as if
//! it were the buffer.

use crate::playlist::enums::VideoTransform;

use super::filters::{TurnFlip, turn_flip_for, turn_degrees, shown_flip};
use super::placement::{calc_view_placement, calc_picture_rect};
use super::shape::{calc_picture_shape, calc_ratio_crop, calc_shown_pixel_aspect};
use super::view::{Rect, ViewParams, ViewPlacement, is_rotation};

/// The frame as the video output gets it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameInfo {
    /// The frame's size: the stored size turned by the file's orientation.
    pub size: (i64, i64),
    /// How wide a frame pixel is shown for its height, in that orientation
    /// (upstream `VideoTrack.pixel_aspect`): the video's SAR, inverted when the
    /// file is on its side.
    pub pixel_aspect: f64,
    /// What the file says to turn or flip the picture by to show it, as a phone
    /// records it (upstream `VideoTrack.orientation`).
    pub orientation: Option<VideoTransform>,
}

impl FrameInfo {
    /// The frame from what a track reports: its stored size, the file's own
    /// orientation and its stored sample aspect ratio.
    ///
    /// A turned file swaps the sides and inverts the SAR, exactly as upstream's
    /// `VideoTrack.video_dimensions`/`pixel_aspect` do — the frame is then
    /// described the way it is shown, which is what the geometry wants.
    pub fn from_stored(
        stored_size: (i64, i64),
        orientation: Option<VideoTransform>,
        stored_pixel_aspect: f64,
    ) -> Self {
        let (width, height) = stored_size;

        if is_rotation(orientation) {
            return Self {
                size: (height, width),
                pixel_aspect: if stored_pixel_aspect == 0.0 {
                    0.0
                } else {
                    1.0 / stored_pixel_aspect
                },
                orientation,
            };
        }

        Self {
            size: stored_size,
            pixel_aspect: stored_pixel_aspect,
            orientation,
        }
    }
}

/// What the geometry needs to place a picture.
#[derive(Debug, Clone, PartialEq)]
pub struct PictureLayoutInput {
    /// The frame as the video output gets it.
    pub frame: FrameInfo,
    /// The cell's size, in layout points.
    pub pane_size: (f64, f64),
    /// The user's view parameters.
    pub view: ViewParams,
    /// The user's transform: the rotate/flip picked, not the file's own.
    pub transform: Option<VideoTransform>,
}

/// A normalized source rectangle for the quad's UVs: `(0, 0)` the frame's
/// top-left, `(1, 1)` its bottom-right.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UvRect {
    /// The left edge, `0`..=`1`.
    pub u0: f64,
    /// The top edge, `0`..=`1`.
    pub v0: f64,
    /// The right edge, `0`..=`1`.
    pub u1: f64,
    /// The bottom edge, `0`..=`1`.
    pub v1: f64,
}

impl UvRect {
    /// A whole frame: `(0, 0, 1, 1)`.
    pub const WHOLE: Self = Self {
        u0: 0.0,
        v0: 0.0,
        u1: 1.0,
        v1: 1.0,
    };

    /// `rect` of a `size`-sized buffer, normalized and clamped into `[0, 1]`.
    ///
    /// Clamping is deliberate: rounding can put a source edge a hair outside
    /// the frame, and a UV past 1 with a `ClampToEdge` sampler would smear the
    /// last column across the picture rather than stop at it.
    pub fn from_rect(size: (i64, i64), rect: Rect) -> Self {
        let (width, height) = (size.0 as f64, size.1 as f64);

        if width <= 0.0 || height <= 0.0 {
            return Self::WHOLE;
        }

        let clamp = |value: f64| value.clamp(0.0, 1.0);

        Self {
            u0: clamp(rect.x / width),
            v0: clamp(rect.y / height),
            u1: clamp((rect.x + rect.width) / width),
            v1: clamp((rect.y + rect.height) / height),
        }
    }

    /// The width of the rectangle in UV units.
    pub fn width(&self) -> f64 {
        self.u1 - self.u0
    }

    /// The height of the rectangle in UV units.
    pub fn height(&self) -> f64 {
        self.v1 - self.v0
    }
}

/// Where the picture goes and what of the frame that shows.
#[derive(Debug, Clone, PartialEq)]
pub struct PictureLayout {
    /// The sample aspect the picture is shown with, after `aspect_ratio`.
    pub pixel_aspect: f64,
    /// The view as it is applied: `crop` holds the margins actually cut by
    /// (the ratio crop's, when a `crop_ratio` is picked).
    pub view: ViewParams,
    /// What of the frame is on show and where it goes, clipped to the pane.
    pub placement: Option<ViewPlacement>,
    /// The whole frame's window for a reoriented file (upstream
    /// `calc_whole_placement`), `None` for a picture not drawn whole.
    pub whole: Option<ViewPlacement>,
    /// The picture's rect before the pane clips it, in pane points.
    pub picture: Option<Rect>,
    /// How wide the cropped picture is for its height: what resize notices and
    /// the aspect menus show.
    pub picture_shape: Option<f64>,
    /// The part of the frame on show, normalized for the frame **as the video
    /// output has it** (`0, 0` at its top-left).
    pub source_uv: Option<UvRect>,
    /// The same part as UVs into the buffer the renderer samples after the `vf`
    /// turn and flip — what the shader wants when `transform` turns the picture.
    pub buffer_uv: Option<UvRect>,
    /// What to turn and flip the picture by before mpv draws subtitles into it
    /// (SPEC §8.4).
    pub turn_flip: TurnFlip,
}

/// Compute the layout for a picture.
pub fn compute_picture_layout(input: &PictureLayoutInput) -> PictureLayout {
    let frame_size = input.frame.size;
    let transform = input.transform;

    let pixel_aspect = calc_shown_pixel_aspect(
        frame_size,
        transform,
        &input.view.aspect_ratio,
        input.frame.pixel_aspect,
    );

    // A picked crop ratio replaces the margins: it is a recipe, not an extra
    // cut, and the model says the two are never both set.
    let view = if input.view.crop_ratio.is_empty() {
        input.view.clone()
    } else {
        ViewParams {
            crop: calc_ratio_crop(
                frame_size,
                transform,
                &input.view.crop_ratio,
                pixel_aspect,
            ),
            ..input.view.clone()
        }
    };

    let placement = calc_view_placement(
        frame_size,
        input.pane_size,
        &view,
        transform,
        pixel_aspect,
    );
    let picture = calc_picture_rect(frame_size, input.pane_size, &view, transform, pixel_aspect);

    // The whole-frame window is what a reoriented file needs on VLC's hardware
    // path; it is carried for completeness so the engine can tell the two
    // apart without recomputing.
    let whole = if input
        .frame
        .orientation
        .is_some_and(|orientation| orientation != VideoTransform::None)
    {
        super::placement::calc_whole_placement(
            frame_size,
            input.pane_size,
            &view,
            transform,
            pixel_aspect,
        )
    } else {
        None
    };

    let picture_shape = calc_picture_shape(frame_size, view.crop, transform, pixel_aspect);

    let source_uv = placement.map(|placement| UvRect::from_rect(frame_size, placement.source));
    let buffer_uv = placement.map(|placement| {
        UvRect::from_rect(
            render_buffer_size(frame_size, transform),
            source_rect_in_render_buffer_for_file(input.frame, transform, placement.source),
        )
    });

    PictureLayout {
        pixel_aspect,
        view,
        placement,
        whole,
        picture,
        picture_shape,
        source_uv,
        buffer_uv,
        turn_flip: turn_flip_for(input.frame.orientation, transform),
    }
}

/// The size of the buffer the renderer samples after the `vf` turn: the frame
/// with its sides swapped for a 90°/270° turn.
pub fn render_buffer_size(
    frame_size: (i64, i64),
    transform: Option<VideoTransform>,
) -> (i64, i64) {
    if is_rotation(transform) {
        return (frame_size.1, frame_size.0);
    }

    frame_size
}

/// Carry a region of the frame through the `vf` turn and flip, so it names the
/// same picture content in the buffer the renderer samples.
///
/// The chain upstream builds turns first, then mirrors
/// ([`super::filters::turn_flip_for`]), so the mapping does the same: a quarter
/// turn clockwise maps `(x, y)` to `(frame_h - y, x)`, a quarter turn
/// counter-clockwise maps it to `(y, frame_w - x)`, and the mirror then takes
/// the turned buffer's far side.
pub fn source_rect_in_render_buffer(
    frame_size: (i64, i64),
    transform: Option<VideoTransform>,
    source: Rect,
) -> Rect {
    carry_through_turn_and_flip(
        frame_size,
        turn_degrees(transform),
        shown_flip(transform, false),
        source,
    )
}

/// [`source_rect_in_render_buffer`] for a file that may itself be on its side:
/// the mirror is the one the `vf` chain applies for the shown picture.
pub fn source_rect_in_render_buffer_for_file(
    frame: FrameInfo,
    transform: Option<VideoTransform>,
    source: Rect,
) -> Rect {
    carry_through_turn_and_flip(
        frame.size,
        turn_degrees(transform),
        shown_flip(transform, is_rotation(frame.orientation)),
        source,
    )
}

/// The one mapping both of the above use: the turn's degrees clockwise, then
/// the mirror of the resulting buffer.
fn carry_through_turn_and_flip(
    frame_size: (i64, i64),
    degrees: u32,
    flip: Option<(bool, bool)>,
    source: Rect,
) -> Rect {
    let (frame_w, frame_h) = (frame_size.0 as f64, frame_size.1 as f64);

    let turned = match degrees {
        90 => Rect::new(
            frame_h - (source.y + source.height),
            source.x,
            source.height,
            source.width,
        ),
        180 => Rect::new(
            frame_w - (source.x + source.width),
            frame_h - (source.y + source.height),
            source.width,
            source.height,
        ),
        270 => Rect::new(
            source.y,
            frame_w - (source.x + source.width),
            source.height,
            source.width,
        ),
        _ => source,
    };

    let (buffer_w, buffer_h) = render_buffer_size(frame_size, transform_from_degrees(degrees));
    let (buffer_w, buffer_h) = (buffer_w as f64, buffer_h as f64);

    match flip {
        Some((true, _)) => Rect::new(
            buffer_w - (turned.x + turned.width),
            turned.y,
            turned.width,
            turned.height,
        ),
        Some((_, true)) => Rect::new(
            turned.x,
            buffer_h - (turned.y + turned.height),
            turned.width,
            turned.height,
        ),
        _ => turned,
    }
}

/// The transform whose turn is these degrees, for the buffer's size: only the
/// side swap matters here.
fn transform_from_degrees(degrees: u32) -> Option<VideoTransform> {
    match degrees {
        90 | 270 => Some(VideoTransform::Rotate90),
        180 => Some(VideoTransform::Rotate180),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playlist::enums::{VideoAnchor, VideoCellViewMode};
    use crate::playlist::model::{VideoCrop, VideoShift};

    fn input(frame: FrameInfo, view: ViewParams) -> PictureLayoutInput {
        PictureLayoutInput {
            frame,
            pane_size: (800.0, 600.0),
            view,
            transform: None,
        }
    }

    #[test]
    fn a_square_pixel_frame_fills_a_cell_of_its_shape() {
        let frame = FrameInfo::from_stored((1920, 1080), None, 1.0);
        let layout = compute_picture_layout(&input(frame, ViewParams::default()));

        let placement = layout.placement.expect("a placement");
        assert_eq!(placement.target, Rect::new(0.0, 0.0, 800.0, 600.0));
        let uv = layout.source_uv.expect("a uv");
        // Fill cuts 240 columns off each side of the 1920-wide frame.
        assert!((uv.u0 - 240.0 / 1920.0).abs() < 1e-12, "{uv:?}");
        assert!((uv.v0 - 0.0).abs() < 1e-12, "{uv:?}");
        assert!((uv.u1 - 1680.0 / 1920.0).abs() < 1e-12, "{uv:?}");
        assert!((uv.v1 - 1.0).abs() < 1e-12, "{uv:?}");
        assert!((layout.picture_shape.expect("a shape") - 16.0 / 9.0).abs() < 1e-12);
        assert!(layout.turn_flip.is_identity());
    }

    #[test]
    fn the_source_uv_is_the_source_over_the_frame() {
        let frame = FrameInfo::from_stored((1920, 1080), None, 1.0);
        let view = ViewParams {
            cell_view_mode: VideoCellViewMode::Fit,
            ..ViewParams::default()
        };
        let layout = compute_picture_layout(&input(frame, view));
        let placement = layout.placement.expect("a placement");

        let uv = layout.source_uv.expect("a uv");
        assert!((uv.u0 - placement.source.x / 1920.0).abs() < 1e-12);
        assert!((uv.v0 - placement.source.y / 1080.0).abs() < 1e-12);
        assert!((uv.width() - placement.source.width / 1920.0).abs() < 1e-12);
        assert!((uv.height() - placement.source.height / 1080.0).abs() < 1e-12);
    }

    #[test]
    fn a_ratio_crop_replaces_the_margins() {
        let frame = FrameInfo::from_stored((1920, 1080), None, 1.0);
        let view = ViewParams {
            crop: VideoCrop([10, 10, 10, 10]),
            crop_ratio: "4:3".to_owned(),
            cell_view_mode: VideoCellViewMode::Fit,
            ..ViewParams::default()
        };

        let layout = compute_picture_layout(&input(frame, view));
        assert_eq!(layout.view.crop, VideoCrop([240, 0, 240, 0]));
        assert!((layout.picture_shape.expect("a shape") - 4.0 / 3.0).abs() < 1e-12);
    }

    #[test]
    fn an_aspect_ratio_changes_the_shown_pixel_aspect() {
        let frame = FrameInfo::from_stored((1920, 1080), None, 1.0);
        let view = ViewParams {
            aspect_ratio: "1:1".to_owned(),
            cell_view_mode: VideoCellViewMode::Fit,
            ..ViewParams::default()
        };

        let layout = compute_picture_layout(&input(frame, view));
        // A square picture in an 800x600 pane: 600x600 in the middle.
        let placement = layout.placement.expect("a placement");
        assert_eq!(placement.target, Rect::new(100.0, 0.0, 600.0, 600.0));
        assert!((layout.pixel_aspect - 1080.0 / 1920.0).abs() < 1e-12);
    }

    #[test]
    fn a_phone_video_reports_its_turned_frame() {
        // Stored 1920x1080 with a 90° tag: shown as 1080x1920, SAR inverted.
        let frame = FrameInfo::from_stored((1920, 1080), Some(VideoTransform::Rotate90), 2.0);
        assert_eq!(frame.size, (1080, 1920));
        assert_eq!(frame.pixel_aspect, 0.5);

        let layout = compute_picture_layout(&input(frame, ViewParams::default()));
        let placement = layout.placement.expect("a placement");
        // Portrait picture in a landscape pane: Fill cuts the top and bottom.
        assert_eq!(placement.target, Rect::new(0.0, 0.0, 800.0, 600.0));
        assert!(placement.source.height < 1920.0);
        assert_eq!(layout.turn_flip.degrees, 90);
        assert!(layout.whole.is_some(), "a reoriented file can be drawn whole");
    }

    #[test]
    fn the_turn_to_a_quarter_turn_maps_the_frame_onto_the_buffer() {
        let frame = (1920, 1080);
        let whole = Rect::new(0.0, 0.0, 1920.0, 1080.0);

        assert_eq!(
            render_buffer_size(frame, Some(VideoTransform::Rotate90)),
            (1080, 1920)
        );
        let turned = source_rect_in_render_buffer(frame, Some(VideoTransform::Rotate90), whole);
        assert_eq!(
            turned,
            Rect::new(0.0, 0.0, 1080.0, 1920.0),
            "the whole frame is the whole buffer, sides swapped"
        );

        // Top-left quarter of the frame, turned clockwise: top-right of the
        // buffer.
        let quarter = Rect::new(0.0, 0.0, 960.0, 540.0);
        let turned = source_rect_in_render_buffer(frame, Some(VideoTransform::Rotate90), quarter);
        assert_eq!(turned, Rect::new(540.0, 0.0, 540.0, 960.0));

        // Counter-clockwise: bottom-left of the buffer.
        let turned =
            source_rect_in_render_buffer(frame, Some(VideoTransform::Rotate270), quarter);
        assert_eq!(turned, Rect::new(0.0, 960.0, 540.0, 960.0));

        // Half a turn: the opposite corner.
        let turned =
            source_rect_in_render_buffer(frame, Some(VideoTransform::Rotate180), quarter);
        assert_eq!(turned, Rect::new(960.0, 540.0, 960.0, 540.0));
    }

    #[test]
    fn a_mirror_carries_the_region_to_the_buffer_s_far_side() {
        let frame = (1920, 1080);
        let quarter = Rect::new(0.0, 0.0, 960.0, 540.0);

        let flipped = source_rect_in_render_buffer(frame, Some(VideoTransform::Hflip), quarter);
        assert_eq!(flipped, Rect::new(960.0, 0.0, 960.0, 540.0));

        let flipped = source_rect_in_render_buffer(frame, Some(VideoTransform::Vflip), quarter);
        assert_eq!(flipped, Rect::new(0.0, 540.0, 960.0, 540.0));

        // Transpose is a quarter turn plus a horizontal flip: (x, y) -> (y, x).
        let flipped = source_rect_in_render_buffer(frame, Some(VideoTransform::Transpose), quarter);
        assert_eq!(flipped, Rect::new(0.0, 0.0, 540.0, 960.0));

        // Antitranspose mirrors across the other diagonal.
        let flipped =
            source_rect_in_render_buffer(frame, Some(VideoTransform::Antitranspose), quarter);
        assert_eq!(flipped, Rect::new(540.0, 960.0, 540.0, 960.0));
    }

    #[test]
    fn mapping_a_region_of_every_transform_stays_inside_the_buffer() {
        let frame = (1920, 1080);
        let source = Rect::new(200.0, 100.0, 900.0, 500.0);

        for transform in VideoTransform::ALL {
            let rect = source_rect_in_render_buffer(frame, Some(*transform), source);
            let (buffer_w, buffer_h) = render_buffer_size(frame, Some(*transform));

            assert!(
                rect.x >= -1e-9
                    && rect.y >= -1e-9
                    && rect.right() <= buffer_w as f64 + 1e-9
                    && rect.bottom() <= buffer_h as f64 + 1e-9,
                "{transform}: {rect:?} outside {buffer_w}x{buffer_h}"
            );
            let swapped = crate::geometry::view::is_rotation(Some(*transform));
            let (expect_w, expect_h) = if swapped {
                (source.height, source.width)
            } else {
                (source.width, source.height)
            };

            assert!(
                (rect.width - expect_w).abs() < 1e-9 && (rect.height - expect_h).abs() < 1e-9,
                "{transform}: {rect:?} should be {expect_w}x{expect_h}"
            );
        }
    }

    #[test]
    fn a_flip_of_a_file_on_its_side_swaps_the_pair_in_the_buffer_too() {
        let frame = FrameInfo::from_stored(
            (1920, 1080),
            Some(VideoTransform::Rotate90),
            1.0,
        );
        let quarter = Rect::new(0.0, 0.0, 540.0, 960.0);

        // The shown picture's horizontal flip is the stored frame's vertical
        // one; the mapping must agree with the filters the chain sends.
        let rect = source_rect_in_render_buffer_for_file(
            frame,
            Some(VideoTransform::Hflip),
            quarter,
        );
        assert_eq!(rect, Rect::new(0.0, 960.0, 540.0, 960.0));
    }

    #[test]
    fn buffer_uv_of_the_whole_frame_is_the_whole_texture() {
        let frame = FrameInfo::from_stored((1920, 1080), None, 1.0);
        let view = ViewParams {
            cell_view_mode: VideoCellViewMode::Stretch,
            ..ViewParams::default()
        };
        for transform in VideoTransform::ALL {
            let mut turned = input(frame, view.clone());
            turned.transform = Some(*transform);

            let layout = compute_picture_layout(&turned);
            let uv = layout.buffer_uv.expect("a uv");

            assert!((uv.u0 - 0.0).abs() < 1e-12, "{transform}: {uv:?}");
            assert!((uv.v0 - 0.0).abs() < 1e-12, "{transform}: {uv:?}");
            assert!((uv.u1 - 1.0).abs() < 1e-12, "{transform}: {uv:?}");
            assert!((uv.v1 - 1.0).abs() < 1e-12, "{transform}: {uv:?}");
        }
    }

    #[test]
    fn a_shift_that_leaves_the_frame_still_gives_uvs_inside_it() {
        let frame = FrameInfo::from_stored((1920, 1080), None, 1.0);
        let view = ViewParams {
            scale: 4.0,
            shift: VideoShift([100_000, -100_000]),
            anchor: VideoAnchor::BottomRight,
            ..ViewParams::default()
        };

        let layout = compute_picture_layout(&input(frame, view));
        let uv = layout.source_uv.expect("a uv");

        assert!(uv.u0 >= 0.0 && uv.v0 >= 0.0 && uv.u1 <= 1.0 && uv.v1 <= 1.0);
        assert!(uv.u1 > uv.u0 && uv.v1 > uv.v0);
    }

    #[test]
    fn nothing_to_place_is_reported_as_nothing() {
        let frame = FrameInfo::from_stored((0, 0), None, 1.0);
        let layout = compute_picture_layout(&input(frame, ViewParams::default()));

        assert!(layout.placement.is_none());
        assert!(layout.source_uv.is_none());
        assert!(layout.picture.is_none());
        assert!(layout.picture_shape.is_none());
    }
}
