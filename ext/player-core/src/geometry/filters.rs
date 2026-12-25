//! Turning and flipping the picture inside mpv's filter chain, before OSD
//! subtitles are drawn into the frame.
//!
//! This is the subtitle rule of SPEC §8.4: libmpv's software renderer leaves
//! out a file's rotation, `video-rotate` and shaders, and mpv draws subtitles
//! into the same buffer, so turning or mirroring the rendered image afterwards
//! would mirror the text. Upstream turns and flips with `vf` filters for exactly
//! that reason, and so do we — on every render path, since our wgpu quad has no
//! "paint the flip afterwards" option that keeps subtitles upright.
//!
//! The tables are upstream `player.py`'s, verbatim:
//!
//! - `_TURNS`: the degrees a [`VideoTransform`] adds clockwise, which mpv adds
//!   to what the file says (`transpose`/`antitranspose` turn 90 as well, their
//!   mirror coming from the flip below).
//! - `_TURN_FILTERS`: 90 → `lavfi=[transpose=clock]`, 180 →
//!   `lavfi=[hflip,vflip]`, 270 → `lavfi=[transpose=cclock]`.
//! - `_FLIPS` is the mirror for the picture **as shown**, and
//!   `shown_flip` swaps the pair when the file itself is on its side: a flip is
//!   of the frame as the file stores it, as on VLC's drivers.
//! - `_FLIP_FILTERS`: hflip → `lavfi=[hflip]`, vflip → `lavfi=[vflip]`.
//!
//! `transpose` is therefore rotate 90 clockwise plus a horizontal flip, and
//! `antitranspose` rotate 90 clockwise plus a vertical flip — verified against
//! upstream's `_TURNS`/`_FLIPS` pair, and against the coordinate sum
//! `(x, y) → (y, x)` for the main-diagonal mirror.

use crate::playlist::enums::VideoTransform;

use super::view::is_rotation;

/// The filter that turns the picture by each number of degrees (upstream
/// `_TURN_FILTERS`).
pub const TURN_FILTERS: [(u32, &str); 3] = [
    (90, "lavfi=[transpose=clock]"),
    (180, "lavfi=[hflip,vflip]"),
    (270, "lavfi=[transpose=cclock]"),
];

/// The degrees clockwise each transform adds (upstream `_TURNS`).
pub fn turn_degrees(transform: Option<VideoTransform>) -> u32 {
    match transform {
        Some(VideoTransform::Rotate90 | VideoTransform::Transpose | VideoTransform::Antitranspose) => 90,
        Some(VideoTransform::Rotate180) => 180,
        Some(VideoTransform::Rotate270) => 270,
        Some(VideoTransform::Hflip | VideoTransform::Vflip | VideoTransform::None) | None => 0,
    }
}

/// The mirror of the picture as the file stores it (upstream `_FLIPS`):
/// `(across, up and down)`.
pub fn stored_flip(transform: Option<VideoTransform>) -> Option<(bool, bool)> {
    match transform {
        Some(VideoTransform::Hflip | VideoTransform::Transpose) => Some((true, false)),
        Some(VideoTransform::Vflip | VideoTransform::Antitranspose) => Some((false, true)),
        Some(VideoTransform::Rotate90 | VideoTransform::Rotate180 | VideoTransform::Rotate270)
        | Some(VideoTransform::None)
        | None => None,
    }
}

/// The mirror for the picture **as it is shown** (upstream `shown_flip`): the
/// pair swaps when the file is on its side.
pub fn shown_flip(
    transform: Option<VideoTransform>,
    is_file_on_its_side: bool,
) -> Option<(bool, bool)> {
    let flip = stored_flip(transform)?;

    if is_file_on_its_side {
        return Some((flip.1, flip.0));
    }

    Some(flip)
}

/// The `vf` entry that turns the picture by so many degrees, if any.
pub fn turn_filter(degrees: u32) -> Option<&'static str> {
    TURN_FILTERS
        .iter()
        .find_map(|(at, filter)| (*at == degrees).then_some(*filter))
}

/// The `vf` entry that mirrors the picture, if a mirror is asked for.
pub fn flip_filter(flip: (bool, bool)) -> Option<&'static str> {
    match flip {
        (true, false) => Some("lavfi=[hflip]"),
        (false, true) => Some("lavfi=[vflip]"),
        (false, false) | (true, true) => None,
    }
}

/// What the software render path has to turn and flip the picture by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurnFlip {
    /// Degrees clockwise the turn filter turns the picture by, after what the
    /// file says of it: `(file_turn + user_turn) % 360`.
    pub degrees: u32,
    /// The mirror, for the picture as it is shown.
    pub flip: Option<(bool, bool)>,
}

impl TurnFlip {
    /// The `vf` entries this needs, the turn first (they are separate entries
    /// of the chain, never merged with a comma).
    pub fn filters(&self) -> impl Iterator<Item = &'static str> {
        turn_filter(self.degrees)
            .into_iter()
            .chain(self.flip.and_then(flip_filter))
    }

    /// Whether neither a turn nor a flip is needed.
    pub fn is_identity(&self) -> bool {
        turn_filter(self.degrees).is_none() && self.flip.and_then(flip_filter).is_none()
    }
}

/// What to turn and flip the picture by for a file's own orientation and the
/// user's transform (upstream `_turn_by` plus `shown_flip`).
pub fn turn_flip_for(
    file_orientation: Option<VideoTransform>,
    transform: Option<VideoTransform>,
) -> TurnFlip {
    let file_turn = turn_degrees(file_orientation);
    let user_turn = turn_degrees(transform);

    TurnFlip {
        degrees: (file_turn + user_turn) % 360,
        flip: shown_flip(transform, is_rotation(file_orientation)),
    }
}

/// The parts of the software render path's `vf` chain, in upstream's order:
/// deinterlacing, the picture's adjustment, the turn, the flip.
///
/// Upstream joins the picture filters in the insertion order of its
/// `_picture_filters` dict — `adjust`, `turn`, `flip` — after the deinterlace
/// slot, and only the non-empty ones, with a comma. Each filter is already a
/// `lavfi=[…]` list, so the inner commas of `lavfi=[hflip,vflip]` stay inside
/// the brackets and are never read as chain separators.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FilterChain {
    /// Deinterlacing's filters (P2.x slots its modes in here).
    pub deinterlace: String,
    /// The picture's colour adjustment filters.
    pub adjust: String,
    /// The turn filter, from [`turn_flip_for`].
    pub turn: String,
    /// The flip filter, from [`turn_flip_for`].
    pub flip: String,
}

impl FilterChain {
    /// The chain as mpv's `vf` value: the non-empty parts, comma-joined.
    pub fn to_vf(&self) -> String {
        [
            self.deinterlace.as_str(),
            self.adjust.as_str(),
            self.turn.as_str(),
            self.flip.as_str(),
        ]
        .iter()
        .filter(|part| !part.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(",")
    }

    /// The same chain with a turn/flip pair filled in.
    pub fn with_turn_flip(&self, turn_flip: TurnFlip) -> Self {
        let filters: Vec<&str> = turn_flip.filters().collect();

        Self {
            deinterlace: self.deinterlace.clone(),
            adjust: self.adjust.clone(),
            turn: filters.first().copied().unwrap_or_default().to_owned(),
            flip: filters.get(1).copied().unwrap_or_default().to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_with_nothing_to_do_needs_no_filter() {
        let turn_flip = turn_flip_for(Some(VideoTransform::None), Some(VideoTransform::None));
        assert_eq!(turn_flip, TurnFlip { degrees: 0, flip: None });
        assert!(turn_flip.is_identity());
        assert_eq!(turn_flip.filters().count(), 0);
    }

    #[test]
    fn a_quarter_turn_is_a_transpose_filter() {
        let turn_flip = turn_flip_for(None, Some(VideoTransform::Rotate90));
        assert_eq!(turn_filter(turn_flip.degrees), Some("lavfi=[transpose=clock]"));
        assert_eq!(turn_flip.flip, None);
    }

    #[test]
    fn a_half_turn_is_a_pair_of_flips() {
        let turn_flip = turn_flip_for(None, Some(VideoTransform::Rotate180));
        assert_eq!(turn_filter(turn_flip.degrees), Some("lavfi=[hflip,vflip]"));
    }

    #[test]
    fn the_file_and_the_user_turn_add_up() {
        let turn_flip = turn_flip_for(
            Some(VideoTransform::Rotate90),
            Some(VideoTransform::Rotate270),
        );
        assert_eq!(turn_flip.degrees, 0, "(90 + 270) % 360");
        assert!(turn_flip.is_identity());

        let turn_flip = turn_flip_for(
            Some(VideoTransform::Rotate90),
            Some(VideoTransform::Rotate90),
        );
        assert_eq!(turn_flip.degrees, 180);
    }

    #[test]
    fn transpose_is_a_quarter_turn_and_a_horizontal_mirror() {
        let turn_flip = turn_flip_for(None, Some(VideoTransform::Transpose));
        assert_eq!(turn_flip.degrees, 90);
        assert_eq!(turn_flip.flip, Some((true, false)));
        assert_eq!(
            turn_flip.filters().collect::<Vec<_>>(),
            vec!["lavfi=[transpose=clock]", "lavfi=[hflip]"]
        );

        let turn_flip = turn_flip_for(None, Some(VideoTransform::Antitranspose));
        assert_eq!(turn_flip.degrees, 90);
        assert_eq!(turn_flip.flip, Some((false, true)));
    }

    #[test]
    fn a_flip_of_a_file_on_its_side_swaps_the_pair() {
        // A phone video turned 90: a horizontal flip of the shown picture is a
        // vertical one of the stored frame.
        assert_eq!(
            shown_flip(Some(VideoTransform::Hflip), true),
            Some((false, true))
        );
        assert_eq!(
            shown_flip(Some(VideoTransform::Hflip), false),
            Some((true, false))
        );
        // A file on its side and the user's transpose: the paint flip swaps too.
        assert_eq!(
            shown_flip(Some(VideoTransform::Transpose), true),
            Some((false, true))
        );
    }

    #[test]
    fn both_flips_at_once_is_no_filter() {
        assert_eq!(flip_filter((false, false)), None);
        assert_eq!(flip_filter((true, true)), None);
        assert_eq!(flip_filter((true, false)), Some("lavfi=[hflip]"));
        assert_eq!(flip_filter((false, true)), Some("lavfi=[vflip]"));
    }

    #[test]
    fn the_chain_keeps_upstreams_order_and_skips_empties() {
        let turn_flip = turn_flip_for(None, Some(VideoTransform::Rotate90));

        let mut chain = FilterChain {
            deinterlace: "lavfi=[yadif]".to_owned(),
            adjust: String::new(),
            turn: String::new(),
            flip: String::new(),
        };
        chain = chain.with_turn_flip(turn_flip);

        assert_eq!(chain.to_vf(), "lavfi=[yadif],lavfi=[transpose=clock]");

        let plain = FilterChain {
            deinterlace: String::new(),
            adjust: "lavfi=[eq=contrast=1.1]".to_owned(),
            turn: String::new(),
            flip: String::new(),
        };
        assert_eq!(plain.to_vf(), "lavfi=[eq=contrast=1.1]");
        assert_eq!(FilterChain::default().to_vf(), "");
    }

    #[test]
    fn a_turn_and_a_flip_are_two_chain_entries() {
        let turn_flip = turn_flip_for(None, Some(VideoTransform::Antitranspose));
        let chain = FilterChain::default().with_turn_flip(turn_flip);

        assert_eq!(chain.turn, "lavfi=[transpose=clock]");
        assert_eq!(chain.flip, "lavfi=[vflip]");
        assert_eq!(chain.to_vf(), "lavfi=[transpose=clock],lavfi=[vflip]");
    }

    #[test]
    fn every_transform_turns_and_flips_as_upstream_says() {
        // The whole table, so a wrong entry is a failing test, not a mirrored
        // picture with upside-down subtitles.
        let expected = [
            (VideoTransform::None, 0, None),
            (VideoTransform::Rotate90, 90, None),
            (VideoTransform::Rotate180, 180, None),
            (VideoTransform::Rotate270, 270, None),
            (VideoTransform::Hflip, 0, Some((true, false))),
            (VideoTransform::Vflip, 0, Some((false, true))),
            (VideoTransform::Transpose, 90, Some((true, false))),
            (VideoTransform::Antitranspose, 90, Some((false, true))),
        ];

        for (transform, degrees, flip) in expected {
            let turn_flip = turn_flip_for(Some(VideoTransform::None), Some(transform));
            assert_eq!(turn_flip.degrees, degrees, "{transform}");
            assert_eq!(turn_flip.flip, flip, "{transform}");
        }
    }
}
