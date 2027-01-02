//! The layout state machine against a real `.gpls` document and the Fixed
//! grid's span rules (P1.4, issue #10).
//!
//! The oracle suite (`layout_oracle.rs`) proves the geometry against upstream
//! Python; this proves the state layer end to end: a playlist the codec parsed
//! (with merged cells) drives the same pixel rectangles the oracle does, and a
//! resize or move never lets two cells cover one place.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

use player_core::layout::boxes::{Box, Weights, box_rect, grid_box};
use player_core::layout::grid::GridCell;
use player_core::layout::state::{
    LayoutAction, LayoutState, MAX_GRID_DIMENSION, MAX_GRID_SIZE,
};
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
        .map(|index| {
            let uri = player_core::playlist::uri::path_to_uri(
                &directory.join(format!("clip-{index}.mp4")),
            );
            format!("{{\"uri\": \"{uri}\"}}")
        })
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

/// A hand-edited or hostile `.gpls` must not be able to make the layout iterate
/// an enormous grid: the parse boundary clamps dimensions, spans and cell
/// starts, so every cell keeps `row + rowspan <= rows` and
/// `col + colspan <= cols` and a snapshot answers at once.
#[test]
fn a_hostile_grid_state_is_clamped_at_the_parse_boundary() {
    // `1e30` for a span/dimension, `-5` for a start, `100000` for the grid:
    // each is a value a file can carry and the layout must not act on.
    let hostile = r#"{
        "mode": "fixed",
        "rows": 100000,
        "cols": 100000,
        "preallocate": true,
        "cells": [
            {"video_id": "a", "row": 0, "col": 0, "rowspan": 1000000, "colspan": 1000000},
            {"video_id": "b", "row": -5, "col": -5, "rowspan": -5, "colspan": 0},
            {"video_id": "c", "row": 1e30, "col": 1e30, "rowspan": 1e30, "colspan": 1e30},
            {"video_id": "d", "row": 63, "col": 63, "rowspan": 2, "colspan": 2}
        ],
        "video_order": ["a", "b", "c", "d"]
    }"#;

    let state = LayoutState::from_grid_state_json(Some(hostile)).expect("the file still opens");
    assert_eq!(state.rows, MAX_GRID_DIMENSION);
    assert_eq!(state.cols, MAX_GRID_DIMENSION);

    let start = Instant::now();
    let snapshot = state.snapshot();
    // A 100 000 x 100 000 grid takes minutes; a clamped one is microseconds.
    // The bound is generous so a loaded CI machine cannot make this flap.
    assert!(
        start.elapsed().as_secs() < 2,
        "the snapshot took {:?}",
        start.elapsed()
    );
    assert_eq!(state.rows, snapshot.rows);
    assert!(snapshot.rows <= MAX_GRID_DIMENSION);
    assert!(snapshot.cols <= MAX_GRID_DIMENSION);
    for cell in &snapshot.cells {
        assert!(cell.row < MAX_GRID_DIMENSION, "{cell:?}");
        assert!(cell.col < MAX_GRID_DIMENSION, "{cell:?}");
        assert!(cell.rowspan >= 1 && cell.colspan >= 1, "{cell:?}");
        assert!(cell.row + cell.rowspan <= MAX_GRID_DIMENSION, "{cell:?}");
        assert!(cell.col + cell.colspan <= MAX_GRID_DIMENSION, "{cell:?}");
        assert!(cell.rect.w >= 0 && cell.rect.h >= 0, "{cell:?}");
    }
    // The four videos are still there, cut to the grid as `resize` would cut
    // them: the huge span takes the rest of the grid from its start.
    let a = snapshot
        .cells
        .iter()
        .find(|cell| cell.video_id.as_deref() == Some("a"))
        .expect("the first cell survives");
    assert_eq!((a.rowspan, a.colspan), (64, 64));
    let d = snapshot
        .cells
        .iter()
        .find(|cell| cell.video_id.as_deref() == Some("d"))
        .expect("the last cell survives");
    assert_eq!((d.row, d.col, d.rowspan, d.colspan), (63, 63, 1, 1));

    // The same file re-saves inside the bounds, never with the hostile values.
    let saved: serde_json::Value =
        serde_json::from_str(&state.to_grid_state_json()).expect("valid JSON");
    assert_eq!(saved["rows"], 64);
    assert_eq!(saved["cols"], 64);
}

/// A `.gpls` span bigger than the grid is cut exactly as `GridLayout::resize`
/// cuts it, so the invariant holds for every cell the layout sees.
#[test]
fn an_oversized_cell_span_is_cut_to_the_grid() {
    let state = LayoutState::from_grid_state_json(Some(
        r#"{"mode":"fixed","rows":2,"cols":2,"cells":[{"video_id":"a","row":1,"col":1,"rowspan":9,"colspan":9}]}"#,
    ))
    .unwrap();
    let snapshot = state.snapshot();
    assert_eq!(snapshot.cells.len(), 1);
    let cell = &snapshot.cells[0];
    assert_eq!((cell.row, cell.col, cell.rowspan, cell.colspan), (1, 1, 1, 1));
}

/// An action carrying an index that is not a divider, a row or a cell answers a
/// typed error and leaves the state exactly as it was: `apply` is a public
/// boundary, so a stale or hostile action must never panic.
#[test]
fn out_of_range_action_indices_are_refused_without_panicking() {
    let mut state = LayoutState::new();
    state.apply(&LayoutAction::SetVideos {
        video_ids: vec!["a".into(), "b".into(), "c".into(), "d".into()],
    })
    .unwrap();
    let before = state.to_grid_state_json();

    for action in [
        LayoutAction::StartDividerDrag {
            is_column: true,
            index: 999,
            own: None,
        },
        LayoutAction::StartDividerDrag {
            is_column: true,
            index: usize::MAX,
            own: None,
        },
        LayoutAction::StartDividerDrag {
            is_column: false,
            index: 1,
            own: Some(999),
        },
        LayoutAction::SetLineWeights {
            line: 1_000_000_000,
            weights: vec![1.0],
        },
        LayoutAction::SetLineWeights {
            line: usize::MAX,
            weights: vec![1.0],
        },
        LayoutAction::DropTile {
            src_id: "a".into(),
            dst_id: None,
            row: Some(999),
            col: Some(0),
            zone: Some("center".into()),
            is_replace: None,
        },
        LayoutAction::DropFiles {
            video_ids: vec!["new".into()],
            dst_id: None,
            row: Some(0),
            col: Some(999),
            zone: Some("center".into()),
        },
    ] {
        let answer = state.apply(&action);
        assert!(answer.is_err(), "{action:?} must be refused");
        assert_eq!(
            state.to_grid_state_json(),
            before,
            "{action:?}: a refused action changes nothing"
        );
    }

    // A line the layout can draw still sets its weights.
    state
        .apply(&LayoutAction::SetLineWeights {
            line: 0,
            weights: vec![1.0, 3.0],
        })
        .unwrap();
    assert_eq!(state.line_weights, vec![vec![1.0, 3.0]]);
}

/// A hand-set Fixed size is clamped to the largest grid as well, so an action
/// can never make the layout draw an enormous canvas.
#[test]
fn a_hand_set_fixed_size_is_clamped() {
    let mut state = LayoutState::new();
    state
        .apply(&LayoutAction::SetFixedRowsCols {
            rows: 100_000,
            cols: 100_000,
        })
        .unwrap();
    assert_eq!(state.rows, MAX_GRID_DIMENSION);
    assert_eq!(state.cols, MAX_GRID_DIMENSION);
    let snapshot = state.snapshot();
    assert_eq!(snapshot.rows, MAX_GRID_DIMENSION);
}

/// The Auto line size keeps its special `0` (Auto) and is bounded like every
/// other count: a file cannot ask the flow layout to consider a huge line.
#[test]
fn the_auto_line_size_keeps_its_zero_and_is_bounded() {
    let auto =
        LayoutState::from_grid_state_json(Some(r#"{"mode":"auto_rows","size":0}"#)).unwrap();
    assert_eq!(auto.size, 0, "zero is Auto, not one video per line");
    assert!(auto.to_grid_state_json().contains("\"size\":0"));

    let huge =
        LayoutState::from_grid_state_json(Some(r#"{"mode":"auto_rows","size":1e9}"#)).unwrap();
    assert_eq!(huge.size, MAX_GRID_SIZE);
    // ...and a negative size is Auto rather than a wrapped count.
    let negative =
        LayoutState::from_grid_state_json(Some(r#"{"mode":"auto_rows","size":-5}"#)).unwrap();
    assert_eq!(negative.size, 0);
}
