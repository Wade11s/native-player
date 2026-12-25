//! The four size-adaptive overlay layouts (P1.6, issue #12), ported from
//! upstream `widgets/video_overlay.py:104-150` and `docs/findings/OVERLAY.md`
//! ("Layouts by size").
//!
//! The thresholds are in **logical points** and the switch carries a 16 px
//! slack, so dragging a grid line across a threshold does not make the layout
//! flicker: a cell only moves up a tier once it is 16 px past the tier's
//! minimum, and only moves down once it is 16 px under it. Upstream does this
//! by looking at the tier the cell *already has* ([`layout_for`]'s `current`),
//! which is why the function is not a pure function of the size alone.
//!
//! | Tier | Least size | Shows |
//! |---|---|---|
//! | Full | 560 × 300 | every part, size and tile buttons included |
//! | Compact | 300 × 160 | every part but the size buttons |
//! | Strip | 160 × 90 | title, parameters, close; play, previous/next, the bar |
//! | Mini | below | play, previous/next, close, a seek line on the bottom edge |

use serde::{Deserialize, Serialize};

/// The overlay layout a cell of this size gets (`video_overlay.py:109-122`).
///
/// The discriminant is upstream's: a higher tier is a bigger one, which is
/// what decides the direction of the slack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayTier {
    /// Play, previous/next, close, and a seek line along the bottom edge.
    Mini,
    /// The title, parameters and close; play, previous/next and the bar.
    Strip,
    /// Everything but the size buttons (and the tile button).
    Compact,
    /// Everything.
    Full,
}

impl OverlayTier {
    /// Every tier, smallest first.
    pub const ALL: [Self; 4] = [Self::Mini, Self::Strip, Self::Compact, Self::Full];

    /// The settings/debug string (`"full"`, `"compact"`, `"strip"`, `"mini"`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mini => "mini",
            Self::Strip => "strip",
            Self::Compact => "compact",
            Self::Full => "full",
        }
    }

    /// The tier a string names, or `None` for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|tier| tier.as_str() == text)
    }

    /// The tier's least size, in logical points (`video_overlay.py:125-129`).
    /// Mini has none: it is what is left below Strip's.
    pub fn min_size(self) -> Option<(f64, f64)> {
        match self {
            Self::Full => Some((560.0, 300.0)),
            Self::Compact => Some((300.0, 160.0)),
            Self::Strip => Some((160.0, 90.0)),
            Self::Mini => None,
        }
    }

    /// Where the tier sits in upstream's order (`Mini` is 0).
    pub fn rank(self) -> i32 {
        match self {
            Self::Mini => 0,
            Self::Strip => 1,
            Self::Compact => 2,
            Self::Full => 3,
        }
    }
}

impl std::fmt::Display for OverlayTier {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A cell changes layout only this far past a size line: dragging a grid line
/// across one does not make it flicker (`video_overlay.py:132`).
pub const LAYOUT_SLACK_PX: f64 = 16.0;

/// The layout for a cell of this size, coming from the one it has
/// (`video_overlay.py:136-150`).
///
/// `current` is `None` for a cell laid out for the first time (no slack: the
/// plain minimum decides). The size is in logical points.
pub fn layout_for(width: f64, height: f64, current: Option<OverlayTier>) -> OverlayTier {
    // Upstream walks the tiers biggest first and returns the first that fits.
    for tier in [OverlayTier::Full, OverlayTier::Compact, OverlayTier::Strip] {
        let Some((least_width, least_height)) = tier.min_size() else {
            continue;
        };

        let slack = match current {
            None => 0.0,
            // Going up: the cell must be clearly past the line.
            Some(current) if tier.rank() > current.rank() => LAYOUT_SLACK_PX,
            // Staying or going down: it may be a slack under it.
            Some(_) => -LAYOUT_SLACK_PX,
        };

        if width >= least_width + slack && height >= least_height + slack {
            return tier;
        }
    }

    OverlayTier::Mini
}

/// The parts a tier shows, as upstream lays them out
/// (`video_overlay.py:1050-1075`): a smaller cell shows fewer of its controls,
/// all at once, rather than one by one as room runs out.
///
/// The caller intersects this with the playlist's `overlay_parts`; this is
/// only what the size allows. A part left out by the settings goes only over a
/// playing video (upstream `OVERLAY.md`), which is the shell's rule, not
/// this one's.
pub fn tier_parts(tier: OverlayTier) -> &'static [&'static str] {
    match tier {
        // Every part (the tile button is P1.4's layout control, not a part).
        OverlayTier::Full => &[
            "title",
            "list_place",
            "size",
            "parameters",
            "close",
            "play_pause",
            "previous_next",
            "time",
            "seek_bar",
            "volume",
        ],
        // All but the size buttons.
        OverlayTier::Compact => &[
            "title",
            "list_place",
            "parameters",
            "close",
            "play_pause",
            "previous_next",
            "time",
            "seek_bar",
            "volume",
        ],
        // The title, parameters and close; play, previous/next and the bar.
        OverlayTier::Strip => &[
            "title",
            "parameters",
            "close",
            "play_pause",
            "previous_next",
            "seek_bar",
        ],
        // Play, previous/next, close and a seek line on the bottom edge.
        OverlayTier::Mini => &["close", "play_pause", "previous_next", "seek_line"],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fit(width: f64, height: f64, current: Option<OverlayTier>) -> OverlayTier {
        layout_for(width, height, current)
    }

    #[test]
    fn a_first_layout_uses_the_plain_minimums() {
        assert_eq!(fit(560.0, 300.0, None), OverlayTier::Full);
        assert_eq!(fit(559.0, 300.0, None), OverlayTier::Compact);
        assert_eq!(fit(300.0, 160.0, None), OverlayTier::Compact);
        assert_eq!(fit(299.0, 160.0, None), OverlayTier::Strip);
        assert_eq!(fit(160.0, 90.0, None), OverlayTier::Strip);
        assert_eq!(fit(159.0, 90.0, None), OverlayTier::Mini);
    }

    #[test]
    fn going_up_needs_sixteen_points_past_the_line() {
        // A Compact cell 16 px under Full's line stays Compact…
        assert_eq!(fit(559.0, 299.0, Some(OverlayTier::Compact)), OverlayTier::Compact);
        assert_eq!(fit(572.0, 300.0, Some(OverlayTier::Compact)), OverlayTier::Compact);
        // …and one 16 px past it (576 = 560 + 16) becomes Full.
        assert_eq!(fit(576.0, 316.0, Some(OverlayTier::Compact)), OverlayTier::Full);
    }

    #[test]
    fn going_down_allows_sixteen_points_under_the_line() {
        // A Full cell may shrink 16 px under its own line and stay Full.
        assert_eq!(fit(544.0, 284.0, Some(OverlayTier::Full)), OverlayTier::Full);
        // One point further it drops to Compact.
        assert_eq!(fit(543.0, 285.0, Some(OverlayTier::Full)), OverlayTier::Compact);
    }

    #[test]
    fn a_dragged_line_across_a_threshold_does_not_flicker() {
        // 560 is Full's line: a cell hanging right on it, dragging by a pixel
        // either way, must not change tier in either direction.
        let mut tier = OverlayTier::Full;
        for width in [559.0, 560.0, 561.0, 559.0, 560.0, 545.0, 560.0] {
            let next = layout_for(width, 320.0, Some(tier));
            assert_eq!(next, OverlayTier::Full, "width {width} from {tier}");
            tier = next;
        }

        // The same at Compact's line, coming from below.
        let mut tier = OverlayTier::Strip;
        for size in [299.0, 300.0, 301.0, 299.0, 315.0, 300.0] {
            let next = layout_for(size, 159.0, Some(tier));
            assert_eq!(next, OverlayTier::Strip, "size {size} from {tier}");
            tier = next;
        }
    }

    #[test]
    fn the_issue_12_resize_walk_lands_where_upstream_says() {
        // The acceptance walk, with the current tier carried along:
        // 600×320 → 520×280 → 320×180 → 250×120 → 140×80, then back.
        let walk = [
            (600.0, 320.0),
            (520.0, 280.0),
            (320.0, 180.0),
            (250.0, 120.0),
            (140.0, 80.0),
        ];
        let mut tier = None::<OverlayTier>;
        let mut forward = Vec::new();
        for (width, height) in walk {
            tier = Some(layout_for(width, height, tier));
            forward.push(tier.expect("a tier"));
        }

        // Upstream's exact thresholds: 320×180 is still Compact (its least
        // size is 300×160 with a 16 px slack under it), so Strip starts
        // below 284×144 — see the ADR for why the issue's illustrative
        // sequence is not the arithmetic.
        assert_eq!(
            forward,
            vec![
                OverlayTier::Full,
                OverlayTier::Compact,
                OverlayTier::Compact,
                OverlayTier::Strip,
                OverlayTier::Mini
            ]
        );

        let mut back = Vec::new();
        for (width, height) in walk.iter().rev() {
            tier = Some(layout_for(*width, *height, tier));
            back.push(tier.expect("a tier"));
        }

        assert_eq!(
            back,
            vec![
                OverlayTier::Mini,
                OverlayTier::Strip,
                OverlayTier::Compact,
                OverlayTier::Compact,
                OverlayTier::Full
            ]
        );
    }

    #[test]
    fn every_tier_shows_its_upstream_parts() {
        assert_eq!(tier_parts(OverlayTier::Full).len(), 10);
        assert!(!tier_parts(OverlayTier::Compact).contains(&"size"));
        assert!(tier_parts(OverlayTier::Full).contains(&"size"));
        assert_eq!(
            tier_parts(OverlayTier::Strip).to_vec(),
            vec!["title", "parameters", "close", "play_pause", "previous_next", "seek_bar"]
        );
        assert_eq!(
            tier_parts(OverlayTier::Mini).to_vec(),
            vec!["close", "play_pause", "previous_next", "seek_line"]
        );
    }

    #[test]
    fn tier_strings_round_trip() {
        for tier in OverlayTier::ALL {
            assert_eq!(OverlayTier::parse(tier.as_str()), Some(tier));
        }
        assert_eq!(OverlayTier::parse("huge"), None);
    }
}
