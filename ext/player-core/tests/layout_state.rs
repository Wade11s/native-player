//! The layout state machine against a real `.gpls` document and the Fixed
//! grid's span rules (P1.4, issue #10).
//!
//! The oracle suite (`layout_oracle.rs`) proves the geometry against upstream
//! Python; this proves the state layer end to end: a playlist the codec parsed
//! (with merged cells) drives the same pixel rectangles the oracle does, and a
//! resize or move never lets two cells cover one place.

use std::collections::BTreeMap;
use std::path::Path;

use player_core::layout::boxes::{Box, Weights, box_rect, grid_box};
use player_core::layout::grid::GridCell;
use player_core::layout::state::{LayoutAction, LayoutState};
use player_core::playlist::parse_playlist_text;

/// Tiny files the codec's `FilePath` validation finds (as on CI, where no
/// test media exists).
fn working_dir(count: usize) -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("a temp directory");
    for index in 0..count {
        std::fs::write(directory.path().join(format!("clip-{index}.mp4")), b"not really")
            .expect("a tiny placeholder file");
    }
    directory
}

fn playlist_with_merged_cell(directory: &Path) -> String {
    let videos: Vec<String> = (0..5)
        .map(|index| format!("{{\"uri\": \"{}\"}}", directory.join(format!("clip-{index}.mp4")).display()))
        .collect();
    format!(
        r#"{{
  "format": "gridplayer-playlist",
  "version": 1,
  "videos": [{}],
  "settings": {{
    "save_state": true,
    "grid_state": {{
      "mode": "fixed",
      "rows": 3,
      "cols": 3,
      "preallocate": false,
      "cells": [
        {{"video_id": "0", "row": 0, "col": 0, "rowspan": 2, "colspan": 2}},
        {{"video_id": "1", "row": 0, "col": 2}},
        {{"video_id": "2", "row": 1, "col": 2}},
        {{"video_id": "3", "row": 2, "col": 0}},
        {{"video_id": "4", "row": 2, "col": 1}}
      ],
      "video_order": ["0", "1", "2", "3", "4"]
    }}
  }}
}}"#,
        videos.join(", ")
    )
}

#[test]
fn a_gpls_with_a_merged_cell_lays_out_the_boxes_upstream_would() {
    let directory = working_dir(5);
    let text = playlist_with_merged_cell(directory.path());
    let document = parse_playlist_text(&text, Some(directory.path())).expect("the playlist parses");
    let grid_state = document.playlist.settings.grid_state.clone();
    let file_value = grid_state
        .to_file_value()
        .expect("the file carries a grid state");

    let mut state = LayoutState::from_grid_state_json(Some(&file_value.to_string())).unwrap();
    state.apply(&LayoutAction::SetContainerSize {
        width: 1280,
        height: 720,
    }).unwrap();
    let snapshot = state.snapshot();

    assert_eq!(snapshot.mode, "fixed");
    assert_eq!(snapshot.cells.len(), 5);
    assert_eq!(snapshot.dividers.len(), 4);

    // The merged cell covers a 2x3 by 2x3 region: 853 x 480 pixels at 1280 x
    // 720, exactly what upstream's `grid_box` + `box_rect` give.
    let merged = snapshot
        .cells
        .iter()
        .find(|cell| cell.video_id.as_deref() == Some("0"))
        .expect("the merged cell is in the snapshot");
    assert_eq!(merged.rowspan, 2);
    assert_eq!(merged.colspan, 2);
    assert_eq!(merged.rect.w, 853);
    assert_eq!(merged.rect.h, 480);
    let expected: Box = grid_box(0, 0, 3, 3, 2, 2, &Weights::even());
    assert!((merged.box_[2] - expected.right).abs() < 1e-9);
    assert_eq!(
        box_rect(expected, 1280, 720),
        (merged.rect.x, merged.rect.y, merged.rect.w, merged.rect.h)
    );

    // The cell at (2, 2) is empty: the grid shows two rows of three, and the
    // last place is a hole no video covers.
    let occupied: Vec<(usize, usize)> = snapshot
        .cells
        .iter()
        .map(|cell| (cell.row, cell.col))
        .collect();
    assert!(!occupied.contains(&(2, 2)));
}

#[test]
fn a_cell_resize_never_covers_another_video() {
    let mut grid = player_core::layout::grid::GridLayout::new(
        2,
        3,
        false,
        vec![GridCell::new("a", 0, 0), GridCell::new("b", 0, 1)],
    );

    // Growing over another video is allowed only when the video it covers
    // has a free place to go to: 'a' grows over (0,1) and 'b' moves to (0,2).
    assert!(grid.can_place("a", 0, 0, 2, 2));
    assert!(grid.place("a", 0, 0, 2, 2));
    let mut seen = BTreeMap::new();
    for (cell, _box) in grid.boxes(&Weights::even()) {
        for row in cell.row..cell.row + cell.rowspan {
            for col in cell.col..cell.col + cell.colspan {
                assert!(
                    seen.insert((row, col), cell.video_id.clone()).is_none(),
                    "place ({row}, {col}) is covered twice"
                );
            }
        }
    }
    assert_eq!(grid.span_of("a"), Some((2, 2)));
    assert_eq!(grid.position_of("b"), Some((0, 2)));

    // A grid with no free place cannot grow a cell over another video.
    let full = player_core::layout::grid::GridLayout::new(
        2,
        2,
        false,
        vec![
            GridCell::new("a", 0, 0),
            GridCell::new("b", 0, 1),
            GridCell::new("c", 1, 0),
            GridCell::new("d", 1, 1),
        ],
    );
    assert!(!full.can_place("a", 0, 0, 2, 2));

    // Shrinking puts the videos it frees into the holes it leaves.
    assert!(grid.place("a", 0, 0, 1, 1));
    assert_eq!(grid.span_of("a"), Some((1, 1)));
    assert_eq!(grid.cells.len(), 2);
}

#[test]
fn single_mode_with_a_fixed_strip_holds_the_big_videos_place() {
    let mut state = LayoutState::new();
    state.apply(&LayoutAction::SetContainerSize { width: 1200, height: 800 }).unwrap();
    state.apply(&LayoutAction::SetVideos {
        video_ids: vec!["a".into(), "b".into(), "c".into()],
    }).unwrap();
    state.apply(&LayoutAction::SetStripMode { mode: "fixed".into() }).unwrap();
    state.apply(&LayoutAction::EnterSingleMode { video_id: "b".into() }).unwrap();

    let snapshot = state.snapshot();
    assert!(snapshot.single_mode.active);
    assert!(snapshot.single_mode.is_strip);
    // The big video, the two others and the held place: four views, one a
    // placeholder for the big one's strip slot.
    assert_eq!(snapshot.cells.len(), 4);
    assert_eq!(snapshot.cells.iter().filter(|cell| cell.is_main).count(), 1);
    assert_eq!(
        snapshot.cells.iter().filter(|cell| cell.is_placeholder).count(),
        1
    );
    assert!(snapshot.cells.iter().all(|cell| cell.is_in_strip || cell.is_main));

    // The strip divider is the only one to drag.
    assert_eq!(snapshot.dividers.len(), 1);
    assert_eq!(snapshot.dividers[0].label, "strip-divider");

    state.apply(&LayoutAction::ExitSingleMode).unwrap();
    assert!(!state.snapshot().single_mode.active);
    assert_eq!(state.snapshot().cells.len(), 3);
}
