//! The upstream golden oracle for the grid layout engine (P1.4, issue #10).
//!
//! `tests/fixtures/layout/upstream_oracle.json` was produced by **running
//! upstream GridPlayer's pure-Python layout modules** at commit `0d39520`
//! (`gridplayer/utils/layout/{boxes,flow_layout,grid_layout,lines,strip}.py`
//! and `utils/drop_zone.py`); see the fixture's `README.md`. Nothing here is
//! hand-computed, and no Python runs at test time.
//!
//! Tolerances, exactly as issue #10 allows:
//!
//! - normalized `Box` edges: `|actual - expected| <= 1e-9`;
//! - pixel rectangles: `|actual - expected| <= 1 pt` (in practice exact, as
//!   `box_rect` uses Python's half-to-even rounding);
//! - line positions: `<= 1 pt`; weights: `<= 1e-9`.
//!
//! The `auto_shapes_reference_cases` section is the Fit Shapes reference:
//! P1.4 lays a `.gpls` `auto_shapes` file out with upstream's line choice and
//! justified tiles, but the hand-set sizes and the reordering P2.3 adds are
//! out of scope (`docs/decisions/0007-grid-layout-and-drag.md`). Its cases
//! run here so a regression in the lines or tiles shows up now.

use std::collections::BTreeMap;

use player_core::layout::boxes::{Box, Weights, box_rect, grid_box, line_edges};
use player_core::layout::drop_zone::DropZone;
use player_core::layout::flow::{FlowLayout, FlowMode};
use player_core::layout::grid::{Direction, GridCell, GridLayout};
use player_core::layout::lines::{GridLines, Line, LineDrag, LinesCell, SnapKind};
use player_core::layout::strip::strip_layout;
use player_core::layout::state::{LayoutAction, LayoutState};
use player_core::playlist::enums::StripSide;
use serde_json::Value;

const ORACLE: &str = include_str!("fixtures/layout/upstream_oracle.json");

fn oracle() -> Value {
    serde_json::from_str(ORACLE).expect("the oracle fixture is valid JSON")
}

fn sections(value: &Value) -> &serde_json::Map<String, Value> {
    value.as_object().expect("the oracle is an object")
}

fn as_f64(value: &Value) -> f64 {
    value.as_f64().expect("a number")
}

fn as_usize(value: &Value) -> usize {
    value.as_u64().expect("a non-negative integer") as usize
}

fn boxes_of(value: &Value) -> Vec<f64> {
    value
        .as_array()
        .expect("an array")
        .iter()
        .map(as_f64)
        .collect()
}

fn weights_of(value: &Value) -> Weights {
    Weights {
        cols: boxes_of(&value["cols"]),
        rows: boxes_of(&value["rows"]),
        lines: value["lines"]
            .as_array()
            .map(|lines| lines.iter().map(boxes_of).collect())
            .unwrap_or_default(),
    }
}

fn assert_box(actual: Box, expected: &Value, context: &str) {
    let values = boxes_of(expected);
    let actual = [actual.left, actual.top, actual.right, actual.bottom];
    for (index, (a, e)) in actual.iter().zip(values.iter()).enumerate() {
        assert!(
            (a - e).abs() <= 1e-9,
            "{context}: box edge {index}: {a} != {e} (diff {})",
            (a - e).abs()
        );
    }
}

fn assert_px(actual: (i64, i64, i64, i64), expected: &Value, context: &str) {
    let values: Vec<i64> = expected
        .as_array()
        .expect("an array")
        .iter()
        .map(|value| value.as_i64().expect("an integer"))
        .collect();
    let actual = [actual.0, actual.1, actual.2, actual.3];
    for (index, (a, e)) in actual.iter().zip(values.iter()).enumerate() {
        assert!(
            (a - e).abs() <= 1,
            "{context}: px {index}: {a} != {e} (diff {})",
            (a - e).abs()
        );
    }
}

fn assert_weights_close(actual: &Weights, expected: &Weights, context: &str) {
    let close = |a: &[f64], e: &[f64]| {
        a.len() == e.len() && a.iter().zip(e).all(|(a, e)| (a - e).abs() <= 1e-9)
    };
    assert!(
        close(&actual.cols, &expected.cols),
        "{context}: cols {:?} != {:?}",
        actual.cols,
        expected.cols
    );
    assert!(
        close(&actual.rows, &expected.rows),
        "{context}: rows {:?} != {:?}",
        actual.rows,
        expected.rows
    );
    assert_eq!(
        actual.lines.len(),
        expected.lines.len(),
        "{context}: line weight rows"
    );
    for (index, (a, e)) in actual.lines.iter().zip(&expected.lines).enumerate() {
        assert!(close(a, e), "{context}: line {index}");
    }
}

fn shape_map(ids: &[String], is_third_wide: bool) -> BTreeMap<String, f64> {
    ids.iter()
        .enumerate()
        .map(|(index, id)| {
            let ratio = if is_third_wide && index % 3 == 2 {
                4.0 / 3.0
            } else {
                16.0 / 9.0
            };
            (id.clone(), ratio)
        })
        .collect()
}

/// Proves every case of a section ran and none was skipped by accident.
fn expect_count(section: &[Value], expected: usize, name: &str) {
    assert_eq!(section.len(), expected, "{name}: case count");
}

#[test]
fn boxes_section_matches_upstream_exactly() {
    let oracle = oracle();
    let cases = oracle["boxes_cases"].as_array().unwrap();
    expect_count(cases, 16, "boxes_cases");

    let mut line_edges_cases = 0;
    let mut grid_box_cases = 0;
    for (index, case) in cases.iter().enumerate() {
        match case["kind"].as_str().unwrap() {
            "line_edges" => {
                line_edges_cases += 1;
                let count = as_usize(&case["count"]);
                let weights = boxes_of(&case["weights"]);
                let expected = boxes_of(&case["edges"]);
                let actual = line_edges(count, &weights);
                assert_eq!(actual.len(), expected.len(), "case {index}: edge count");
                for (edge, (a, e)) in actual.iter().zip(&expected).enumerate() {
                    assert!(
                        (a - e).abs() <= 1e-9,
                        "case {index}: edge {edge}: {a} != {e}"
                    );
                }
                assert_eq!(*actual.last().unwrap(), 1.0, "case {index}: ends at one");
            }
            "grid_box" => {
                grid_box_cases += 1;
                let actual = grid_box(
                    as_usize(&case["row"]),
                    as_usize(&case["col"]),
                    as_usize(&case["rows"]),
                    as_usize(&case["cols"]),
                    as_usize(&case["rowspan"]),
                    as_usize(&case["colspan"]),
                    &weights_of(&case["weights"]),
                );
                assert_box(actual, &case["box"], &format!("grid_box case {index}"));
                assert_px(
                    box_rect(actual, 1280, 720),
                    &case["px_1280_720"],
                    &format!("grid_box px case {index}"),
                );
            }
            other => panic!("case {index}: unknown kind {other}"),
        }
    }
    assert_eq!(line_edges_cases, 6);
    assert_eq!(grid_box_cases, 10);
}

fn flow_of_case(case: &Value) -> (FlowLayout, Vec<String>) {
    let mode = match case["mode_name"].as_str().expect("a mode name") {
        "ROWS" => FlowMode::Rows,
        "COLS" => FlowMode::Cols,
        "SHAPES" => FlowMode::Shapes,
        other => panic!("unknown flow mode {other}"),
    };
    let mut flow = FlowLayout::new(mode);
    flow.size = case["size_input"].as_i64().expect("a size") as i64;
    flow.is_fit = case["is_fit"].as_bool().expect("is_fit");
    let count = as_usize(&case["count"]);
    let ids: Vec<String> = (0..count).map(|index| format!("v{index}")).collect();
    flow.add(&ids);
    (flow, ids)
}

#[test]
fn flow_section_matches_upstream() {
    let oracle = oracle();
    let cases = oracle["flow_cases"].as_array().unwrap();
    expect_count(cases, 156, "flow_cases");

    let mut checked = 0;
    for (index, case) in cases.iter().enumerate() {
        let (mut flow, ids) = flow_of_case(case);
        let width = case["width"].as_u64().unwrap() as u32;
        let height = case["height"].as_u64().unwrap() as u32;
        flow.fit_to(width, height, &shape_map(&ids, true));

        assert_eq!(
            flow.line_size(),
            as_usize(&case["line_size"]),
            "case {index}: line size"
        );
        assert_eq!(
            flow.is_columns(),
            case["is_columns"].as_bool().unwrap(),
            "case {index}: is_columns"
        );
        assert_eq!(
            flow.lines().lengths,
            case["lines"]
                .as_array()
                .unwrap()
                .iter()
                .map(as_usize)
                .collect::<Vec<_>>(),
            "case {index}: lines"
        );
        let (dw, dh) = flow.displayed_size();
        assert_eq!(
            [dw, dh],
            [
                as_usize(&case["displayed_size"][0]),
                as_usize(&case["displayed_size"][1])
            ],
            "case {index}: displayed size"
        );
        assert_eq!(
            flow.order(),
            case["order"]
                .as_array()
                .unwrap()
                .iter()
                .map(|id| id.as_str().unwrap().to_owned())
                .collect::<Vec<_>>(),
            "case {index}: order"
        );

        let actual = flow.boxes(&Weights::even());
        // Every expected entry must be produced: a layout that silently
        // returned fewer boxes would otherwise pass the id lookup below.
        assert_eq!(
            actual.len(),
            case["boxes"].as_array().unwrap().len(),
            "case {index}: box count"
        );
        for (id, box_) in &actual {
            let entry = case["boxes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["id"].as_str() == Some(id.as_str()))
                .unwrap_or_else(|| panic!("case {index}: no expected box for {id}"));
            assert_box(*box_, &entry["box"], &format!("case {index} {id}"));
            assert_px(
                box_rect(*box_, dw as u32, dh as u32),
                &entry["px"],
                &format!("case {index} {id} px"),
            );
        }
        checked += 1;
    }
    assert_eq!(checked, 156);
}

#[test]
fn flow_weights_cases_apply_the_given_weights() {
    let oracle = oracle();
    let cases = oracle["flow_weight_cases"].as_array().unwrap();
    expect_count(cases, 3, "flow_weight_cases");

    for (index, case) in cases.iter().enumerate() {
        let ids: Vec<String> = ["a", "b", "c", "d", "e"]
            .iter()
            .map(|id| (*id).to_owned())
            .collect();
        let mode = match case["mode_name"].as_str().unwrap() {
            "ROWS" => FlowMode::Rows,
            _ => FlowMode::Cols,
        };
        let mut flow = FlowLayout::new(mode);
        flow.size = case["size_input"].as_i64().unwrap() as i64;
        flow.is_fit = true;
        flow.add(&ids);
        flow.fit_to(
            case["width"].as_u64().unwrap() as u32,
            case["height"].as_u64().unwrap() as u32,
            &shape_map(&ids, false),
        );
        let weights = weights_of(&case["weights"]);
        let (dw, dh) = flow.displayed_size();
        let actual = flow.boxes(&weights);
        assert_eq!(
            actual.len(),
            case["boxes"].as_array().unwrap().len(),
            "weight case {index}: box count"
        );
        for (id, box_) in actual {
            let entry = case["boxes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["id"].as_str() == Some(id.as_str()))
                .unwrap_or_else(|| panic!("case {index}: no expected box for {id}"));
            assert_box(box_, &entry["box"], &format!("weight case {index} {id}"));
            assert_px(
                box_rect(box_, dw as u32, dh as u32),
                &entry["px"],
                &format!("weight case {index} {id} px"),
            );
        }
    }
}

#[test]
fn auto_shapes_reference_cases_match_upstream() {
    let oracle = oracle();
    let cases = oracle["auto_shapes_reference_cases"].as_array().unwrap();
    expect_count(cases, 7, "auto_shapes_reference_cases");

    for (index, case) in cases.iter().enumerate() {
        let count = as_usize(&case["count"]);
        let ids: Vec<String> = (0..count).map(|index| format!("v{index}")).collect();
        let mut shapes = BTreeMap::new();
        for (id, ratio) in case["shapes"].as_object().unwrap() {
            shapes.insert(id.clone(), as_f64(ratio));
        }
        let mut flow = FlowLayout::new(FlowMode::Shapes);
        flow.size = 0;
        flow.is_fit = true;
        flow.is_match_shapes = true;
        flow.add(&ids);
        flow.fit_to(
            case["width"].as_u64().unwrap() as u32,
            case["height"].as_u64().unwrap() as u32,
            &shapes,
        );

        assert_eq!(
            flow.line_size(),
            as_usize(&case["line_size"]),
            "shapes case {index}: line size"
        );
        assert_eq!(
            flow.lines().lengths,
            case["lines"]
                .as_array()
                .unwrap()
                .iter()
                .map(as_usize)
                .collect::<Vec<_>>(),
            "shapes case {index}: lines"
        );
        let (dw, dh) = flow.displayed_size();
        assert_eq!(
            [dw, dh],
            [
                as_usize(&case["displayed_size"][0]),
                as_usize(&case["displayed_size"][1])
            ],
            "shapes case {index}: displayed size"
        );
        let actual = flow.boxes(&Weights::even());
        assert_eq!(
            actual.len(),
            case["boxes"].as_array().unwrap().len(),
            "shapes case {index}: box count"
        );
        for (id, box_) in actual {
            let entry = case["boxes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["id"].as_str() == Some(id.as_str()))
                .unwrap_or_else(|| panic!("shapes case {index}: no expected box for {id}"));
            assert_box(box_, &entry["box"], &format!("shapes case {index} {id}"));
        }
    }
}

#[test]
fn flow_drop_cases_reorder_exactly() {
    let oracle = oracle();
    let cases = oracle["flow_drop_cases"].as_array().unwrap();
    expect_count(cases, 20, "flow_drop_cases");

    for (index, case) in cases.iter().enumerate() {
        let ids: Vec<String> = ["a", "b", "c", "d", "e"]
            .iter()
            .map(|id| (*id).to_owned())
            .collect();
        let mut flow = FlowLayout::new(FlowMode::Rows);
        flow.size = 3;
        flow.is_fit = true;
        flow.add(&ids);
        let zone = zone_of(&case["zone"]);
        let leftover = flow.drop(
            &[],
            None,
            None,
            Some(zone),
            case["is_replace"].as_bool().unwrap(),
            Some(case["src_id"].as_str().unwrap()),
            Some(case["dst_id"].as_str().unwrap()),
        );
        let expected_leftover: Vec<String> = case["returned"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .map(|id| id.as_str().unwrap().to_owned())
                    .collect()
            })
            .unwrap_or_default();
        assert_eq!(leftover, expected_leftover, "drop case {index}: leftover");
        assert_eq!(
            flow.order(),
            case["after_order"]
                .as_array()
                .unwrap()
                .iter()
                .map(|id| id.as_str().unwrap().to_owned())
                .collect::<Vec<_>>(),
            "drop case {index}: order"
        );
    }
}

/// The oracle names its zones by enum member (`BEFORE`, `CENTER`, ...).
fn zone_of(value: &Value) -> DropZone {
    match value.as_str().expect("a zone name") {
        "BEFORE" => DropZone::Before,
        "CENTER" => DropZone::Center,
        "AFTER" => DropZone::After,
        "ABOVE" => DropZone::Above,
        "BELOW" => DropZone::Below,
        other => panic!("unknown zone {other}"),
    }
}

fn cell_of(value: &Value) -> GridCell {
    GridCell::spanning(
        value["video_id"].as_str().expect("a video id"),
        as_usize(&value["row"]),
        as_usize(&value["col"]),
        as_usize(&value["rowspan"]),
        as_usize(&value["colspan"]),
    )
}

fn cells_of(value: &Value) -> Vec<GridCell> {
    value
        .as_array()
        .expect("cells")
        .iter()
        .map(|cell| {
            GridCell::spanning(
                cell["video_id"].as_str().expect("a video id"),
                as_usize(&cell["row"]),
                as_usize(&cell["col"]),
                as_usize(&cell["rowspan"]),
                as_usize(&cell["colspan"]),
            )
        })
        .collect()
}

fn assert_cells(actual: &[GridCell], expected: &Value, context: &str) {
    let expected = cells_of(expected);
    assert_eq!(actual.len(), expected.len(), "{context}: cell count");
    for (index, (a, e)) in actual.iter().zip(&expected).enumerate() {
        assert_eq!(a, e, "{context}: cell {index}");
    }
}

#[test]
fn fixed_grid_cases_match_upstream() {
    let oracle = oracle();
    let cases = oracle["grid_fixed_cases"].as_array().unwrap();
    expect_count(cases, 8, "grid_fixed_cases");

    for (index, case) in cases.iter().enumerate() {
        let mut grid = GridLayout::new(
            as_usize(&case["max_rows"]),
            as_usize(&case["max_cols"]),
            case["preallocate"].as_bool().unwrap(),
            cells_of(&case["input_cells"]),
        );
        grid.preallocate = case["preallocate"].as_bool().unwrap();
        let actual = grid.boxes(&weights_of(&case["weights"]));
        assert_eq!(
            actual.len(),
            case["boxes"].as_array().unwrap().len(),
            "case {index}: box count"
        );
        for (cell, box_) in actual {
            let entry = case["boxes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["cell"]["video_id"].as_str() == Some(cell.video_id.as_str()))
                .unwrap_or_else(|| panic!("case {index}: no expected box for {}", cell.video_id));
            assert_eq!(cell, cell_of(&entry["cell"]), "case {index}: cell");
            assert_box(box_, &entry["box"], &format!("case {index} {}", cell.video_id));
            assert_px(
                box_rect(box_, 1280, 720),
                &entry["px"],
                &format!("case {index} px"),
            );
        }
    }
}

fn six_cells() -> Vec<GridCell> {
    ["a", "b", "c", "d", "e", "f"]
        .iter()
        .zip([(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2)])
        .map(|(id, (row, col))| GridCell::new(*id, row, col))
        .collect()
}

#[test]
fn fixed_grid_drop_cases_match_upstream() {
    let oracle = oracle();
    let cases = oracle["grid_drop_cases"].as_array().unwrap();
    expect_count(cases, 30, "grid_drop_cases");

    for (index, case) in cases.iter().enumerate() {
        let mut grid = GridLayout::new(2, 3, false, six_cells());
        let zone = zone_of(&case["zone"]);
        let leftover = grid.drop(
            &[],
            None,
            None,
            Some(zone),
            case["is_replace"].as_bool().unwrap(),
            Some(case["src"].as_str().unwrap()),
            Some(case["dst"].as_str().unwrap()),
        );
        let expected_leftover: Vec<String> = case["returned"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .map(|id| id.as_str().unwrap().to_owned())
                    .collect()
            })
            .unwrap_or_default();
        assert_eq!(leftover, expected_leftover, "drop case {index}: leftover");
        let after: Vec<GridCell> = grid.boxes(&Weights::even()).into_iter().map(|(cell, _)| cell).collect();
        assert_cells(&after, &case["after_cells"], &format!("drop case {index}"));
    }
}

#[test]
fn fixed_grid_swap_cases_match_upstream() {
    let oracle = oracle();
    let cases = oracle["grid_swap_cases"].as_array().unwrap();
    expect_count(cases, 2, "grid_swap_cases");

    for (index, case) in cases.iter().enumerate() {
        let mut grid = GridLayout::new(2, 3, false, six_cells());
        grid.swap_videos(
            case["a"].as_str().unwrap(),
            case["b"].as_str().unwrap(),
        );
        let after: Vec<GridCell> = grid.boxes(&Weights::even()).into_iter().map(|(cell, _)| cell).collect();
        assert_cells(&after, &case["after_cells"], &format!("swap case {index}"));
    }
}

#[test]
fn drop_into_an_exact_slot_matches_upstream() {
    let oracle = oracle();
    let cases = oracle["slot_drop_cases"].as_array().unwrap();
    expect_count(cases, 3, "slot_drop_cases");

    for (index, case) in cases.iter().enumerate() {
        // A case with an `error` is an input upstream refuses: the action
        // layer must answer a typed `Err` for it (which the engine turns into
        // `{"error": …}`), leave the layout exactly as it was, and never
        // panic. The check runs the same path the UI's drop takes, so a future
        // refusal case exercises the real reducer instead of a helper.
        if let Some(error) = case.get("error") {
            let grid_state = serde_json::json!({
                "mode": "fixed",
                "rows": as_usize(&case["max_rows"]),
                "cols": as_usize(&case["max_cols"]),
                "preallocate": case["preallocate"].as_bool().unwrap(),
            })
            .to_string();
            let mut state = LayoutState::from_grid_state_json(Some(&grid_state)).unwrap();
            let before = state.to_grid_state_json();
            let vids: Vec<String> = case["vids"]
                .as_array()
                .unwrap()
                .iter()
                .map(|id| id.as_str().unwrap().to_owned())
                .collect();
            let applied = state.apply(&LayoutAction::DropFiles {
                video_ids: vids,
                dst_id: None,
                row: Some(as_usize(&case["drop_row"])),
                col: Some(as_usize(&case["drop_col"])),
                zone: None,
            });
            assert!(
                applied.is_err(),
                "slot case {index}: upstream error {error} must be refused, not panicked"
            );
            assert_eq!(
                state.to_grid_state_json(),
                before,
                "slot case {index}: a refused drop must change nothing"
            );
            continue;
        }

        let slots = case["slots_before"].as_array().unwrap();
        let cells: Vec<GridCell> = slots
            .iter()
            .enumerate()
            .map(|(cell_index, slot)| {
                GridCell::new(
                    format!("v{cell_index}"),
                    as_usize(&slot[0]),
                    as_usize(&slot[1]),
                )
            })
            .collect();
        let mut grid = GridLayout::new(
            as_usize(&case["max_rows"]),
            as_usize(&case["max_cols"]),
            case["preallocate"].as_bool().unwrap(),
            cells,
        );
        let vids: Vec<String> = case["vids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| id.as_str().unwrap().to_owned())
            .collect();
        let leftover = grid.drop(
            &vids,
            Some(as_usize(&case["drop_row"])),
            Some(as_usize(&case["drop_col"])),
            None,
            false,
            None,
            None,
        );
        let expected_leftover: Vec<String> = case["returned"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .map(|id| id.as_str().unwrap().to_owned())
                    .collect()
            })
            .unwrap_or_default();
        assert_eq!(leftover, expected_leftover, "slot case {index}: leftover");
        let after: Vec<GridCell> = grid.boxes(&Weights::even()).into_iter().map(|(cell, _)| cell).collect();
        assert_cells(&after, &case["after_cells"], &format!("slot case {index}"));
    }
}

fn line_cells() -> Vec<LinesCell> {
    let weights = Weights::even();
    let mut cells = Vec::new();
    for row in 0..2 {
        for col in 0..3 {
            cells.push(LinesCell::new(
                grid_box(row, col, 2, 3, 1, 1, &weights),
                Some(16.0 / 9.0),
            ));
        }
    }
    cells
}

#[test]
fn line_drag_cases_match_upstream() {
    let oracle = oracle();
    let cases = oracle["line_drag_cases"].as_array().unwrap();
    expect_count(cases, 54, "line_drag_cases");

    let weights = Weights {
        cols: vec![1.0, 1.0, 1.0],
        rows: vec![1.0, 1.0],
        lines: Vec::new(),
    };
    let lines = GridLines::new(
        &line_cells(),
        3,
        2,
        &weights,
        1200,
        800,
        &BTreeMap::new(),
        false,
    );

    let mut checked = 0;
    for (index, case) in cases.iter().enumerate() {
        let line = Line::grid(
            case["is_column"].as_bool().unwrap(),
            as_usize(&case["index"]),
        );
        let start = lines.position(line, None);
        assert_eq!(
            start,
            case["start_pos_px"].as_i64().unwrap(),
            "case {index}: start position"
        );
        let mut drag = LineDrag::new(line, &lines);
        let moved = drag.moved(&lines, as_f64(&case["position_px"]), case["is_snapping"].as_bool().unwrap());
        let position = drag.position(&lines, &moved);
        assert!(
            (position - case["result_pos_px"].as_i64().unwrap()).abs() <= 1,
            "case {index}: result position {position} != {}",
            case["result_pos_px"]
        );
        assert_weights_close(
            &moved,
            &weights_of(&case["weights"]),
            &format!("line case {index}"),
        );
        checked += 1;
    }
    assert_eq!(checked, 54);
}

#[test]
fn strip_cases_match_upstream() {
    let oracle = oracle();
    let cases = oracle["strip_cases"].as_array().unwrap();
    expect_count(cases, 60, "strip_cases");

    for (index, case) in cases.iter().enumerate() {
        let side = StripSide::parse(case["side"].as_str().unwrap()).unwrap();
        let strip = strip_layout(
            as_usize(&case["count"]),
            case["width"].as_u64().unwrap() as u32,
            case["height"].as_u64().unwrap() as u32,
            as_f64(&case["shape"]),
            case["share_input"].as_f64(),
            side,
        );
        assert_box(strip.main, &case["main"], &format!("strip case {index}: main"));
        assert!(
            (strip.share - as_f64(&case["share"])).abs() <= 1e-9,
            "strip case {index}: share {} != {}",
            strip.share,
            case["share"]
        );
        assert_eq!(
            strip.is_side,
            case["is_side"].as_bool().unwrap(),
            "strip case {index}: is_side"
        );
        assert_eq!(
            strip.is_before,
            case["is_before"].as_bool().unwrap(),
            "strip case {index}: is_before"
        );
        let expected = case["boxes"].as_array().unwrap();
        assert_eq!(strip.boxes.len(), expected.len(), "strip case {index}: box count");
        for (box_index, (actual, expected)) in strip.boxes.iter().zip(expected).enumerate() {
            assert_box(
                *actual,
                expected,
                &format!("strip case {index}: box {box_index}"),
            );
        }
        let (is_side, is_before) = player_core::layout::strip::strip_place(
            side,
            case["width"].as_u64().unwrap() as u32,
            case["height"].as_u64().unwrap() as u32,
        );
        assert_eq!(
            [is_side, is_before],
            [
                case["place"][0].as_bool().unwrap(),
                case["place"][1].as_bool().unwrap()
            ],
            "strip case {index}: place"
        );
    }
}

#[test]
fn every_section_of_the_oracle_runs() {
    let oracle = oracle();
    let sections = sections(&oracle);
    for (name, count) in [
        ("boxes_cases", 16),
        ("flow_cases", 156),
        ("flow_weight_cases", 3),
        ("auto_shapes_reference_cases", 7),
        ("flow_drop_cases", 20),
        ("grid_fixed_cases", 8),
        ("grid_drop_cases", 30),
        ("grid_swap_cases", 2),
        ("slot_drop_cases", 3),
        ("line_drag_cases", 54),
        ("strip_cases", 60),
    ] {
        let cases = sections
            .get(name)
            .unwrap_or_else(|| panic!("the oracle has no {name}"))
            .as_array()
            .unwrap_or_else(|| panic!("{name} is not an array"));
        assert_eq!(cases.len(), count, "{name}: case count");
    }
    assert_eq!(
        oracle["upstream_commit"].as_str().unwrap(),
        "0d395209d6a59a98c64019ab0fbe92d147602f83"
    );

    // The oracle's identity metadata: its enum member tables name Python enum
    // members and give their 1-based declaration order. The tests above map
    // the names to our Rust variants and match cases by name, so nothing is
    // load-bearing on the numbers -- checking them here, once, proves the
    // generated tables agree with the enums they name (and with the name
    // mapping the tests use), instead of sitting unverified.
    assert_member_table(
        &oracle["flow_mode_members"],
        &[
            ("ROWS", FlowMode::Rows as usize + 1),
            ("COLS", FlowMode::Cols as usize + 1),
            ("SHAPES", FlowMode::Shapes as usize + 1),
        ],
    );
    assert_member_table(
        &oracle["drop_zone_members"],
        &[
            ("BEFORE", DropZone::Before as usize + 1),
            ("CENTER", DropZone::Center as usize + 1),
            ("AFTER", DropZone::After as usize + 1),
            ("ABOVE", DropZone::Above as usize + 1),
            ("BELOW", DropZone::Below as usize + 1),
        ],
    );
    assert_member_table(
        &oracle["direction_members"],
        &[
            ("LEFT", Direction::Left as usize + 1),
            ("RIGHT", Direction::Right as usize + 1),
            ("UP", Direction::Up as usize + 1),
            ("DOWN", Direction::Down as usize + 1),
        ],
    );
    assert_member_table(
        &oracle["snap_kind_members"],
        &[
            ("FITS", SnapKind::Fits as usize + 1),
            ("ALIGNED", SnapKind::Aligned as usize + 1),
            ("EVEN", SnapKind::Even as usize + 1),
        ],
    );
    // The strip sides are named by their `.gpls` strings, not by a number.
    let sides = sections
        .get("strip_side_members")
        .and_then(serde_json::Value::as_object)
        .expect("strip_side_members");
    for (member, side) in [
        ("AUTO", StripSide::Auto),
        ("RIGHT", StripSide::Right),
        ("LEFT", StripSide::Left),
        ("BOTTOM", StripSide::Bottom),
        ("TOP", StripSide::Top),
    ] {
        assert_eq!(
            sides.get(member).and_then(serde_json::Value::as_str),
            Some(side.as_str()),
            "strip side {member}"
        );
    }
    assert_eq!(sides.len(), 5, "strip side member count");
    let note = oracle["convention_note"].as_str().unwrap();
    assert!(note.contains("FlowMode.ROWS (1)"), "the convention note names Rows");
    assert!(note.contains("FlowMode.COLS (2)"), "the convention note names Cols");
    assert!(
        note.contains("[left, top, right, bottom]"),
        "the convention note names the box order"
    );
}

/// Every member of a generated enum table, with the oracle's 1-based number
/// (the Python enum's declaration order): the table must hold exactly these
/// and no others.
fn assert_member_table(value: &serde_json::Value, expected: &[(&str, usize)]) {
    let table = value.as_object().expect("a member table");
    assert_eq!(table.len(), expected.len(), "member count");
    for (member, number) in expected {
        assert_eq!(
            table.get(*member).and_then(serde_json::Value::as_u64),
            Some(*number as u64),
            "member {member}"
        );
    }
}
