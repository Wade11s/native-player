//! Where a tile landed, and how that reads as an action: the pure part of
//! upstream GridPlayer's `gridplayer/utils/drop_zone.py` (commit `0d39520`),
//! GPL-3.0-or-later.
//!
//! [`zone_at`] classifies a point inside a target's rectangle into one of the
//! five [`DropZone`]s, exactly as upstream does for each grid mode:
//!
//! - a Fixed grid splits the rectangle into a middle quarter (all four sides
//!   `0.25` in) and four edge bands, the nearest edge winning;
//! - Free Tiles takes every drop in the middle (a tile dropped on takes the
//!   video dropped, wherever on it);
//! - every Auto mode splits along one axis into thirds: before the first
//!   third, after the last, in the middle otherwise. Rows First goes across
//!   the width; Columns First goes down the height.
//!
//! [`insert_index`] is the list insertion point for a zone: after the target
//! for [`DropZone::After`], at it for everything else.

use crate::playlist::enums::GridMode;

/// Which part of a target a drop landed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DropZone {
    /// Before it (its left side, Rows First; its top, Columns First).
    Before,
    /// On it: swap the videos (or add to its list).
    Center,
    /// After it.
    After,
    /// Above it (a Fixed grid only).
    Above,
    /// Below it (a Fixed grid only).
    Below,
}

impl DropZone {
    /// The `.gpls`-style lowercase name, used in the action JSON.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Before => "before",
            Self::Center => "center",
            Self::After => "after",
            Self::Above => "above",
            Self::Below => "below",
        }
    }

    /// The zone a name names, if it is one of ours.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "before" => Some(Self::Before),
            "center" => Some(Self::Center),
            "after" => Some(Self::After),
            "above" => Some(Self::Above),
            "below" => Some(Self::Below),
            _ => None,
        }
    }

    /// Upstream auto mode's three-band rule along one axis: the first third
    /// is before, the last after, the middle on it.
    pub fn from_fraction(t: f64) -> Self {
        if t < 1.0 / 3.0 {
            Self::Before
        } else if t > 2.0 / 3.0 {
            Self::After
        } else {
            Self::Center
        }
    }
}

/// The drop zone of a point inside a block of this size, or `None` when the
/// point is outside it (upstream `zone_at`).
pub fn zone_at(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    grid_mode: GridMode,
) -> Option<DropZone> {
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    if !(0.0..=width).contains(&x) || !(0.0..=height).contains(&y) {
        return None;
    }

    match grid_mode {
        GridMode::Fixed => Some(zone_at_fixed(x, y, width, height)),
        // A tile dropped on takes the video dropped, wherever on it.
        GridMode::Free => Some(DropZone::Center),
        // Rows First goes across the width, Columns First down the height
        // (`GridMode::AutoCols` is `FlowMode::COLS`).
        mode => {
            let t = if mode == GridMode::AutoCols {
                y / height
            } else {
                x / width
            };
            Some(DropZone::from_fraction(t))
        }
    }
}

/// The Fixed grid's classification: a middle square of `0.25..0.75` in both
/// directions, else the nearest band (upstream `_zone_at_fixed`).
fn zone_at_fixed(x: f64, y: f64, width: f64, height: f64) -> DropZone {
    let nx = x / width;
    let ny = y / height;
    let inner = 0.25;

    if (inner..=1.0 - inner).contains(&nx) && (inner..=1.0 - inner).contains(&ny) {
        return DropZone::Center;
    }

    let dist_left = inner - nx;
    let dist_right = nx - (1.0 - inner);
    let dist_top = inner - ny;
    let dist_bottom = ny - (1.0 - inner);
    // Upstream `max` over the pairs keyed by distance: the first of equal
    // distances wins, in this order.
    let mut best = (dist_left, DropZone::Before);
    for candidate in [
        (dist_right, DropZone::After),
        (dist_top, DropZone::Above),
        (dist_bottom, DropZone::Below),
    ] {
        if candidate.0 > best.0 {
            best = candidate;
        }
    }
    best.1
}

/// The list insertion point for a drop on the item at `dst_index`.
pub fn insert_index(dst_index: usize, zone: DropZone) -> usize {
    if zone == DropZone::After {
        dst_index + 1
    } else {
        dst_index
    }
}

/// What the drop indicator draws (upstream `DropIndicator`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropIndicator {
    /// Nothing.
    None,
    /// An arrow to the left.
    ArrowLeft,
    /// An arrow to the right.
    ArrowRight,
    /// An arrow up.
    ArrowUp,
    /// An arrow down.
    ArrowDown,
    /// A swap mark.
    Swap,
    /// A dot (files dropped into a cell).
    Dot,
    /// A replace mark.
    Replace,
    /// Add to the cell's list.
    AddToList,
}

impl DropIndicator {
    /// The lowercase name the TSX overlay switches on.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::ArrowLeft => "arrow_left",
            Self::ArrowRight => "arrow_right",
            Self::ArrowUp => "arrow_up",
            Self::ArrowDown => "arrow_down",
            Self::Swap => "swap",
            Self::Dot => "dot",
            Self::Replace => "replace",
            Self::AddToList => "add_to_list",
        }
    }
}

/// Which indicator a drop shows (upstream `indicator_for`).
pub fn indicator_for(
    zone: Option<DropZone>,
    is_internal: bool,
    grid_mode: GridMode,
    is_replace: bool,
    is_add_to_list: bool,
) -> DropIndicator {
    if is_replace && zone.is_some() {
        return DropIndicator::Replace;
    }
    match zone {
        Some(DropZone::Center) if is_add_to_list => DropIndicator::AddToList,
        Some(DropZone::Center) => {
            if is_internal {
                DropIndicator::Swap
            } else {
                DropIndicator::Dot
            }
        }
        Some(DropZone::Above) => DropIndicator::ArrowUp,
        Some(DropZone::Below) => DropIndicator::ArrowDown,
        Some(DropZone::Before) => {
            if grid_mode == GridMode::AutoCols {
                DropIndicator::ArrowUp
            } else {
                DropIndicator::ArrowLeft
            }
        }
        Some(DropZone::After) => {
            if grid_mode == GridMode::AutoCols {
                DropIndicator::ArrowDown
            } else {
                DropIndicator::ArrowRight
            }
        }
        None => DropIndicator::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_rows_splits_across_the_width_in_thirds() {
        let mode = GridMode::AutoRows;
        assert_eq!(zone_at(10.0, 50.0, 300.0, 100.0, mode), Some(DropZone::Before));
        assert_eq!(zone_at(150.0, 50.0, 300.0, 100.0, mode), Some(DropZone::Center));
        assert_eq!(zone_at(290.0, 50.0, 300.0, 100.0, mode), Some(DropZone::After));
        // The same point in Columns First goes by the height.
        assert_eq!(
            zone_at(10.0, 50.0, 300.0, 100.0, GridMode::AutoCols),
            Some(DropZone::Center)
        );
        assert_eq!(
            zone_at(10.0, 10.0, 300.0, 100.0, GridMode::AutoCols),
            Some(DropZone::Before)
        );
    }

    #[test]
    fn a_point_outside_is_no_zone() {
        let mode = GridMode::AutoRows;
        assert_eq!(zone_at(-1.0, 10.0, 300.0, 100.0, mode), None);
        assert_eq!(zone_at(10.0, 101.0, 300.0, 100.0, mode), None);
        assert_eq!(zone_at(10.0, 10.0, 0.0, 100.0, mode), None);
    }

    #[test]
    fn a_fixed_grid_has_a_middle_and_four_bands() {
        let mode = GridMode::Fixed;
        assert_eq!(zone_at(50.0, 50.0, 100.0, 100.0, mode), Some(DropZone::Center));
        assert_eq!(zone_at(5.0, 50.0, 100.0, 100.0, mode), Some(DropZone::Before));
        assert_eq!(zone_at(95.0, 50.0, 100.0, 100.0, mode), Some(DropZone::After));
        assert_eq!(zone_at(50.0, 5.0, 100.0, 100.0, mode), Some(DropZone::Above));
        assert_eq!(zone_at(50.0, 95.0, 100.0, 100.0, mode), Some(DropZone::Below));
    }

    #[test]
    fn free_tiles_take_every_drop_in_the_middle() {
        assert_eq!(
            zone_at(1.0, 1.0, 100.0, 100.0, GridMode::Free),
            Some(DropZone::Center)
        );
    }

    #[test]
    fn insertion_goes_after_the_target_only_for_after() {
        assert_eq!(insert_index(3, DropZone::After), 4);
        assert_eq!(insert_index(3, DropZone::Before), 3);
        assert_eq!(insert_index(3, DropZone::Center), 3);
    }
}
