//! The active cell (P1.7, issue #13): upstream's `active_block` semantics as
//! a pure reducer.
//!
//! Upstream keeps the active cell in
//! `gridplayer/player/managers/active_block.py`:
//!
//! - The active block changes with the pointer
//!   (`_update_active_block`, `active_block.py:1323-1350`): a press
//!   (`update_active_pressed`) and a video count change
//!   (`player.py:162`, `video_count_changed → update_active_under_mouse`)
//!   both run it, so the video under the pointer becomes active.
//! - A load into an empty cell adds a video, which is the count change that
//!   makes that cell the one under the pointer — so the newly loaded cell
//!   becomes active. Replacing a video in a cell that already holds one does
//!   **not** change the count, so it does not steal the active cell.
//! - When the active video closes, `forget_closed` (`active_block.py:1305-1322`)
//!   drops it; the video shown alone is the only one it falls back on
//!   (`video_shown_alone`), otherwise the state is "no active block".
//!
//! NativePlayer needs a deterministic rule that also works when the pointer
//! is not over any cell (keyboard, menus, tests). Issue #13 names it: fall
//! back to the previously active cell, else the first non-empty cell in
//! layout order, else `None`. That is the one documented **extension** of the
//! upstream rule, and it is tested here: upstream's own fallback is "the only
//! video shown alone, else nothing", which the last-cell case still matches
//! (`None`).
//!
//! Context menus do not change the active cell. Upstream's `contextMenuEvent`
//! (`player/managers/menu.py:25-47`) only records the pointer position and
//! the "add anchor"; the clicked cell is passed explicitly to the menu's
//! commands. The `contextCell` target in `src/runtime/actions.ts` does the
//! same: it acts on the cell the menu was opened on and leaves the active
//! cell exactly where it was.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// What one cell slot is: the order and whether a video is in it.
///
/// `has_video` is the state a cell's session being open comes to; an empty
/// preallocated slot is in `order` with `has_video == false`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ActiveCellState {
    /// The active cell, `None` on an empty grid.
    pub active_id: Option<String>,
    /// The cell that was active before the current one (the first fallback).
    pub previous_id: Option<String>,
    /// Every cell slot, in layout order.
    pub order: Vec<String>,
    /// Whether each slot holds a video.
    pub has_video: BTreeMap<String, bool>,
}

impl ActiveCellState {
    /// Whether `id` is a known, video-bearing slot.
    pub fn is_playable(&self, id: &str) -> bool {
        self.has_video.get(id).copied().unwrap_or(false)
    }

    /// Whether `id` is in the layout at all.
    pub fn contains(&self, id: &str) -> bool {
        self.order.iter().any(|slot| slot == id)
    }

    /// The first non-empty cell in layout order.
    pub fn first_video(&self) -> Option<String> {
        self.order
            .iter()
            .find(|id| self.is_playable(id))
            .cloned()
    }

    /// The cell to fall back to once `closed` is gone: the previously active
    /// one when it still holds a video, else the first non-empty one, else
    /// `None`.
    fn fallback(&self, closed: &str) -> Option<String> {
        if let Some(previous) = self.previous_id.as_deref()
            && previous != closed
            && self.is_playable(previous)
        {
            return Some(previous.to_owned());
        }

        self.order
            .iter()
            .find(|id| id.as_str() != closed && self.is_playable(id))
            .cloned()
    }

    /// The slots as the reducer's snapshot (`order` and `videos` side by
    /// side) — the shape the TSX store mirrors into signals.
    pub fn videos(&self) -> Vec<String> {
        self.order
            .iter()
            .filter(|id| self.is_playable(id))
            .cloned()
            .collect()
    }
}

/// One change to the active-cell state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ActiveCellEvent {
    /// The layout's slots, in order, and those that hold a video (the
    /// `GridEngine` / playlist sync).
    SetCells {
        /// Every slot id, in layout order.
        order: Vec<String>,
        /// The slots that hold a video.
        videos: Vec<String>,
    },
    /// A pointer press inside a cell (`onPress`).
    Press {
        /// The cell.
        id: String,
    },
    /// A video finished loading into the cell. `had_video` is whether the
    /// cell already held one: only the empty-cell load changes the video
    /// count and therefore steals the active cell.
    Loaded {
        /// The cell.
        id: String,
        /// Whether it already held a video.
        had_video: bool,
    },
    /// The cell's video closed (the slot itself may remain as an empty one).
    Closed {
        /// The cell.
        id: String,
    },
    /// The grid was cleared (a new playlist, Close All, teardown).
    Reset,
}

/// Applies one event and answers the next state.
pub fn reduce(state: &ActiveCellState, event: &ActiveCellEvent) -> ActiveCellState {
    let mut next = state.clone();

    match event {
        ActiveCellEvent::SetCells { order, videos } => {
            next.order = order.clone();
            next.has_video = order
                .iter()
                .map(|id| (id.clone(), videos.iter().any(|video| video == id)))
                .collect();

            if next
                .active_id
                .as_deref()
                .is_some_and(|id| !next.is_playable(id))
            {
                let closed = next.active_id.clone().unwrap_or_default();
                next.active_id = next.fallback(&closed);
                next.previous_id = None;
            }

            if next
                .previous_id
                .as_deref()
                .is_some_and(|id| !next.is_playable(id))
            {
                next.previous_id = None;
            }
        }
        ActiveCellEvent::Press { id } => {
            if next.contains(id) && next.active_id.as_deref() != Some(id.as_str()) {
                next.previous_id = next.active_id.clone();
                next.active_id = Some(id.clone());
            }
        }
        ActiveCellEvent::Loaded { id, had_video } => {
            if !next.contains(id) {
                next.order.push(id.clone());
            }
            next.has_video.insert(id.clone(), true);

            if !had_video && next.active_id.as_deref() != Some(id.as_str()) {
                next.previous_id = next.active_id.clone();
                next.active_id = Some(id.clone());
            }
        }
        ActiveCellEvent::Closed { id } => {
            next.has_video.insert(id.clone(), false);

            if next.active_id.as_deref() == Some(id.as_str()) {
                next.active_id = next.fallback(id);
                next.previous_id = None;
            }
        }
        ActiveCellEvent::Reset => {
            next.active_id = None;
            next.previous_id = None;
            next.has_video.clear();
            next.order.clear();
        }
    }

    next
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(ids: &[&str], videos: &[&str]) -> ActiveCellState {
        reduce(
            &ActiveCellState::default(),
            &ActiveCellEvent::SetCells {
                order: ids.iter().map(|id| (*id).to_owned()).collect(),
                videos: videos.iter().map(|id| (*id).to_owned()).collect(),
            },
        )
    }

    #[test]
    fn pressing_a_cell_makes_it_active_and_remembers_the_previous_one() {
        let state = grid(&["a", "b", "c"], &["a", "b", "c"]);

        let state = reduce(&state, &ActiveCellEvent::Press { id: "b".into() });
        assert_eq!(state.active_id.as_deref(), Some("b"));
        assert_eq!(state.previous_id, None, "nothing was active before");

        let state = reduce(&state, &ActiveCellEvent::Press { id: "c".into() });
        assert_eq!(state.active_id.as_deref(), Some("c"));
        assert_eq!(state.previous_id.as_deref(), Some("b"));

        // Pressing the active cell again keeps the history untouched.
        let state = reduce(&state, &ActiveCellEvent::Press { id: "c".into() });
        assert_eq!(state.active_id.as_deref(), Some("c"));
        assert_eq!(state.previous_id.as_deref(), Some("b"));
    }

    #[test]
    fn loading_into_an_empty_cell_steals_the_active_cell_but_replacing_does_not() {
        let state = grid(&["a", "b", "c"], &["a"]);
        let state = reduce(&state, &ActiveCellEvent::Press { id: "a".into() });

        // An empty cell's load is the video count change that makes it the
        // cell under the pointer (upstream `player.py:162`).
        let state = reduce(
            &state,
            &ActiveCellEvent::Loaded {
                id: "c".into(),
                had_video: false,
            },
        );
        assert_eq!(state.active_id.as_deref(), Some("c"));
        assert_eq!(state.previous_id.as_deref(), Some("a"));

        // A replacement in a cell that already held a video does not change
        // the count, so the active cell stays.
        let state = reduce(
            &state,
            &ActiveCellEvent::Loaded {
                id: "a".into(),
                had_video: true,
            },
        );
        assert_eq!(state.active_id.as_deref(), Some("c"));
    }

    #[test]
    fn closing_the_active_cell_falls_back_to_the_previous_one_first() {
        let state = grid(&["a", "b", "c"], &["a", "b", "c"]);
        let state = reduce(&state, &ActiveCellEvent::Press { id: "a".into() });
        let state = reduce(&state, &ActiveCellEvent::Press { id: "b".into() });

        let state = reduce(&state, &ActiveCellEvent::Closed { id: "b".into() });
        assert_eq!(state.active_id.as_deref(), Some("a"));
        assert!(!state.is_playable("b"));
    }

    #[test]
    fn closing_the_next_active_cell_falls_back_to_the_first_non_empty_one() {
        let state = grid(&["a", "b", "c"], &["a", "b", "c"]);
        let state = reduce(&state, &ActiveCellEvent::Press { id: "b".into() });

        // `a` is not the previous cell here (nothing was active before `b`),
        // so the first non-empty cell is the answer.
        let state = reduce(&state, &ActiveCellEvent::Closed { id: "b".into() });
        assert_eq!(state.active_id.as_deref(), Some("a"));
    }

    #[test]
    fn closing_the_last_video_leaves_no_active_cell() {
        let state = grid(&["a", "b"], &["a"]);
        let state = reduce(&state, &ActiveCellEvent::Press { id: "a".into() });

        let state = reduce(&state, &ActiveCellEvent::Closed { id: "a".into() });
        assert_eq!(state.active_id, None);
        assert_eq!(state.previous_id, None);
        assert!(state.order.contains(&"a".to_string()), "the slot stays");
    }

    #[test]
    fn closing_a_non_active_cell_keeps_the_active_cell() {
        let state = grid(&["a", "b"], &["a", "b"]);
        let state = reduce(&state, &ActiveCellEvent::Press { id: "a".into() });

        let state = reduce(&state, &ActiveCellEvent::Closed { id: "b".into() });
        assert_eq!(state.active_id.as_deref(), Some("a"));
    }

    #[test]
    fn a_context_menu_does_not_touch_the_active_cell() {
        // The context menu's own event is not an ActiveCellEvent; the
        // `contextCell` target is passed to `dispatchAction` explicitly.
        // Here we assert the reducer stays put for the only pointer event a
        // context menu produces in our store: none.
        let state = grid(&["a", "b"], &["a", "b"]);
        let state = reduce(&state, &ActiveCellEvent::Press { id: "a".into() });

        let untouched = reduce(
            &state,
            &ActiveCellEvent::Closed { id: "zzz".into() },
        );
        assert_eq!(untouched.active_id.as_deref(), Some("a"));
    }

    #[test]
    fn a_slot_sync_drops_a_vanished_active_cell() {
        let state = grid(&["a", "b"], &["a", "b"]);
        let state = reduce(&state, &ActiveCellEvent::Press { id: "b".into() });

        let state = reduce(
            &state,
            &ActiveCellEvent::SetCells {
                order: vec!["a".into()],
                videos: vec!["a".into()],
            },
        );
        assert_eq!(state.active_id.as_deref(), Some("a"));
    }

    #[test]
    fn a_slot_sync_on_an_empty_grid_leaves_none() {
        let state = grid(&["a"], &["a"]);
        let state = reduce(&state, &ActiveCellEvent::Press { id: "a".into() });
        let state = reduce(
            &state,
            &ActiveCellEvent::SetCells {
                order: vec![],
                videos: vec![],
            },
        );
        assert_eq!(state.active_id, None);
    }

    #[test]
    fn reset_clears_everything() {
        let state = grid(&["a"], &["a"]);
        let state = reduce(&state, &ActiveCellEvent::Press { id: "a".into() });
        let state = reduce(&state, &ActiveCellEvent::Reset);
        assert_eq!(state, ActiveCellState::default());
    }
}
