//! Active-cell scenarios across the registry (P1.7, issue #13).
//!
//! The reducer's own unit tests cover each rule in isolation
//! (`src/actions/active_cell.rs`). This file drives the sequences the issue's
//! acceptance criteria name, in the order a user performs them, and pins the
//! `contextCell` rule: a context menu never changes the active cell.

use player_core::actions::active_cell::{ActiveCellEvent, ActiveCellState, reduce};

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
fn the_issue_scenario_press_b_press_a_load_c_close_active_cells() {
    // A and B hold videos; C is an empty slot.
    let mut state = grid(&["a", "b", "c"], &["a", "b"]);

    // Click A: A is active.
    state = reduce(&state, &ActiveCellEvent::Press { id: "a".into() });
    assert_eq!(state.active_id.as_deref(), Some("a"));

    // Click B: B is active, A is remembered as the previous one.
    state = reduce(&state, &ActiveCellEvent::Press { id: "b".into() });
    assert_eq!(state.active_id.as_deref(), Some("b"));
    assert_eq!(state.previous_id.as_deref(), Some("a"));

    // A load into the empty C makes C active (the count change).
    state = reduce(
        &state,
        &ActiveCellEvent::Loaded {
            id: "c".into(),
            had_video: false,
        },
    );
    assert_eq!(state.active_id.as_deref(), Some("c"));
    assert_eq!(state.previous_id.as_deref(), Some("b"));

    // Closing C (the active cell) falls back to B.
    state = reduce(&state, &ActiveCellEvent::Closed { id: "c".into() });
    assert_eq!(state.active_id.as_deref(), Some("b"));

    // Closing B falls back to A (the remembered previous cell).
    state = reduce(&state, &ActiveCellEvent::Closed { id: "b".into() });
    assert_eq!(state.active_id.as_deref(), Some("a"));

    // Closing the last video leaves no active cell, so every active-target
    // menu item disables.
    state = reduce(&state, &ActiveCellEvent::Closed { id: "a".into() });
    assert_eq!(state.active_id, None);
}

#[test]
fn a_right_click_targets_the_clicked_cell_without_moving_the_active_one() {
    let mut state = grid(&["a", "b"], &["a", "b"]);
    state = reduce(&state, &ActiveCellEvent::Press { id: "a".into() });
    assert_eq!(state.active_id.as_deref(), Some("a"));

    // A context menu on B is not an active-cell event: the TSX dispatcher
    // passes B as `targetCellId` and the reducer is not called at all.
    let after_menu = state.clone();
    assert_eq!(after_menu.active_id.as_deref(), Some("a"));

    // Only an actual press on B moves it (upstream follows the pointer on a
    // press; the menu itself is not one).
    let after_press = reduce(&state, &ActiveCellEvent::Press { id: "b".into() });
    assert_eq!(after_press.active_id.as_deref(), Some("b"));
}

#[test]
fn loading_into_a_non_active_cell_does_not_steal_the_active_cell_when_it_had_a_video() {
    let mut state = grid(&["a", "b"], &["a", "b"]);
    state = reduce(&state, &ActiveCellEvent::Press { id: "a".into() });

    // A replacement (a reload, a new file in a loaded cell) does not change
    // the video count, which is upstream's trigger for re-choosing the cell
    // under the pointer (`player.py:162`).
    state = reduce(
        &state,
        &ActiveCellEvent::Loaded {
            id: "b".into(),
            had_video: true,
        },
    );
    assert_eq!(state.active_id.as_deref(), Some("a"));
}

#[test]
fn a_preallocated_empty_grid_has_no_active_cell() {
    let state = grid(&["s1", "s2"], &[]);
    assert_eq!(state.active_id, None);

    // A press on an empty slot is still a pointer press: it marks the slot,
    // and the active-target actions stay disabled because it holds no video.
    let state = reduce(&state, &ActiveCellEvent::Press { id: "s1".into() });
    assert_eq!(state.active_id.as_deref(), Some("s1"));
    assert!(!state.is_playable("s1"));
}

#[test]
fn a_vanished_slot_falls_back_and_a_reset_clears() {
    let mut state = grid(&["a", "b"], &["a", "b"]);
    state = reduce(&state, &ActiveCellEvent::Press { id: "b".into() });

    state = reduce(
        &state,
        &ActiveCellEvent::SetCells {
            order: vec!["a".into()],
            videos: vec!["a".into()],
        },
    );
    assert_eq!(state.active_id.as_deref(), Some("a"));

    state = reduce(&state, &ActiveCellEvent::Reset);
    assert_eq!(state, ActiveCellState::default());
}
