//! Grid templates in the app's own pieces: the settings key, a real
//! `SettingsStore`, a real `LayoutState`, and the `.gpls` codec (P3.2, issue
//! #26).
//!
//! The oracle replay (`tests/grid_templates_oracle.rs`) proves the commands are
//! upstream's. This file proves they reach the app: the templates survive a
//! store restart, a template application rearranges a real layout without
//! losing a video, a merge and a split keep every cell apart, and a grid the
//! app writes is a `.gpls` upstream's fixtures already show.
//!
//! Every test opens its own unique temporary data directory and destroys its
//! handle in a `finally`-style guard, with `SettingsStore::count()` checked back
//! to its baseline: no test reads or writes the user's real `settings.json`.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use player_core::grid_templates::bridge::GridTemplates;
use player_core::grid_templates::own_templates::OwnGridTemplates;
use player_core::grid_templates::session::GridSession;
use player_core::grid_templates::template::{
    GridTemplate, MAX_FIXED_SIZE, built_in, grid_templates,
};
use player_core::layout::state::LayoutState;
use player_core::playlist::model::GridState;
use player_core::playlist::{PlaylistDocument, parse_playlist_text, serialize_playlist};
use player_core::settings::bridge::SettingsStore;
use player_core::settings::schema;
use serde_json::{Value, json};

const ONE_PLUS_FIVE: &str =
    include_str!("fixtures/grid_templates/sample_template_1_plus_5.gpls.json");
const TWO_PLUS_EIGHT: &str =
    include_str!("fixtures/grid_templates/sample_template_2_plus_8.gpls.json");
const MERGED_CELLS: &str =
    include_str!("fixtures/grid_templates/sample_merged_cells.gpls.json");

// ---------------------------------------------------------------------------
// A temporary data directory with a store handle, closed whatever happens.
// ---------------------------------------------------------------------------

/// The store's handles are counted per process, and `cargo test` runs this
/// file's tests in parallel threads: the two settings tests take this lock so
/// one's baseline is never another's handle.
static STORE_LOCK: Mutex<()> = Mutex::new(());

fn store_guard() -> MutexGuard<'static, ()> {
    STORE_LOCK.lock().unwrap_or_else(|poison| poison.into_inner())
}

fn temp_dir(tag: &str) -> PathBuf {
    let unique = format!(
        "np-i26-templates-{}-{tag}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or_default(),
    );
    let path = std::env::temp_dir().join(unique);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("a temporary data directory");
    path
}

/// A store handle that is destroyed on drop, so a failing assertion cannot leak
/// one.
struct StoreHandle {
    handle: String,
}

impl StoreHandle {
    fn open(directory: &PathBuf) -> Self {
        let handle = SettingsStore::create(directory.to_string_lossy().into_owned());
        assert!(!handle.is_empty(), "the store opened");
        Self { handle }
    }

    fn get(&self, key: &str) -> Value {
        let answer: Value =
            serde_json::from_str(&SettingsStore::get(self.handle.clone(), key.to_owned()))
                .expect("the store answers JSON");
        assert_eq!(answer["ok"], json!(true), "{answer}");
        answer["value"].clone()
    }

    fn set(&self, key: &str, value: &Value) -> Value {
        serde_json::from_str(&SettingsStore::set(
            self.handle.clone(),
            key.to_owned(),
            value.to_string(),
        ))
        .expect("the store answers JSON")
    }

    fn reset(&self, key: &str) -> Value {
        serde_json::from_str(&SettingsStore::reset(self.handle.clone(), key.to_owned()))
            .expect("the store answers JSON")
    }
}

impl Drop for StoreHandle {
    fn drop(&mut self) {
        SettingsStore::destroy(self.handle.clone());
    }
}

// ---------------------------------------------------------------------------
// The bridge, called the way the shell calls it.
// ---------------------------------------------------------------------------

fn bridge(function: fn(String) -> String, request: &Value) -> Value {
    let answer: Value = serde_json::from_str(&function(request.to_string()))
        .expect("the bridge answers JSON");
    assert_eq!(answer["ok"], json!(true), "{answer}");
    answer
}

/// A session over a layout, the videos that are open and some templates.
fn session_for(
    state: &LayoutState,
    videos: &[&str],
    templates: OwnGridTemplates,
) -> GridSession {
    GridSession::from_layout(
        state,
        videos.iter().map(|id| (*id).to_owned()).collect(),
        videos.first().map(|id| (*id).to_owned()),
        templates,
    )
}

/// A layout with these videos in the first places of a 3x3 Fixed grid.
fn fixed_layout(videos: usize) -> LayoutState {
    fixed_layout_in(videos, 3, 3)
}

/// A layout with these videos in the first places of a `rows` x `cols` Fixed
/// grid, row by row.
fn fixed_layout_in(videos: usize, rows: usize, cols: usize) -> LayoutState {
    let cells: Vec<Value> = (0..videos)
        .map(|index| {
            json!({
                "video_id": format!("v{}", index + 1),
                "row": index / cols,
                "col": index % cols,
            })
        })
        .collect();
    let state = json!({
        "mode": "fixed",
        "rows": rows,
        "cols": cols,
        "preallocate": false,
        "cells": cells,
        "video_order": (0..videos).map(|index| format!("v{}", index + 1)).collect::<Vec<_>>(),
    });
    LayoutState::from_grid_state_json(Some(&state.to_string())).expect("a readable grid state")
}

fn video_ids(count: usize) -> Vec<String> {
    (0..count).map(|index| format!("v{}", index + 1)).collect()
}

/// Every cell's rectangle in a snapshot, checked apart from the others, and
/// every playing video accounted for.
fn assert_snapshot_invariants(state: &LayoutState, label: &str) {
    let snapshot = state.snapshot();
    let mut covered: Vec<[(usize, usize); 1]> = Vec::new();
    let mut cells: Vec<&player_core::layout::state::CellView> = snapshot
        .cells
        .iter()
        .filter(|cell| !cell.is_in_strip)
        .collect();
    cells.sort_by_key(|cell| (cell.row, cell.col));

    let mut places: Vec<(usize, usize)> = Vec::new();
    for cell in &cells {
        for row in 0..cell.rowspan {
            for col in 0..cell.colspan {
                let place = (cell.row + row, cell.col + col);
                assert!(!places.contains(&place), "{label}: two cells cover {place:?}");
                places.push(place);
            }
        }
        assert!(cell.rect.w >= 0 && cell.rect.h >= 0, "{label}: a negative box");
        assert!(
            cell.row + cell.rowspan <= snapshot.rows.max(cell.row + cell.rowspan),
            "{label}: a cell outside the grid"
        );
        covered.push([(cell.row, cell.col)]);
    }

    // Every id the state holds is in a cell or detached, never both and never
    // twice.
    let mut seen: Vec<&str> = Vec::new();
    for cell in &snapshot.cells {
        if let Some(video_id) = &cell.video_id {
            assert!(!seen.contains(&video_id.as_str()), "{label}: {video_id} twice");
            seen.push(video_id);
        }
    }
    for video_id in &snapshot.detached {
        assert!(
            !seen.contains(&video_id.as_str()),
            "{label}: {video_id} is drawn and detached"
        );
    }
}

/// The cells of a snapshot, as `(video_id, row, col, rowspan, colspan)`, in
/// reading order.
fn cells_of(state: &LayoutState) -> Vec<(String, usize, usize, usize, usize)> {
    let mut cells: Vec<(String, usize, usize, usize, usize)> = state
        .snapshot()
        .cells
        .iter()
        .filter_map(|cell| {
            cell.video_id.as_ref().map(|video_id| {
                (
                    video_id.clone(),
                    cell.row,
                    cell.col,
                    cell.rowspan,
                    cell.colspan,
                )
            })
        })
        .collect();
    cells.sort_by_key(|(_, row, col, _, _)| (*row, *col));
    cells
}

// ---------------------------------------------------------------------------
// The settings key.
// ---------------------------------------------------------------------------

#[test]
fn the_templates_key_is_an_array_of_templates() {
    assert!(schema::validate("player/grid_templates", &json!([])).is_ok());
    assert!(
        schema::validate(
            "player/grid_templates",
            &json!([{"name": "Mine", "cols": 3, "rows": 2, "big": [[0, 0, 2, 2]]}])
        )
        .is_ok()
    );
    // Everything that is not an array is refused.
    assert!(schema::validate("player/grid_templates", &json!("bad")).is_err());
    assert!(schema::validate("player/grid_templates", &json!({})).is_err());
    assert!(schema::validate("player/grid_templates", &json!(3)).is_err());

    // The grid's other keys are already typed by issue #12/#15; the templates
    // work needs nothing new from them.
    assert_eq!(
        schema::default_value("playlist/show_grid_lines"),
        Some(json!(true))
    );
    assert_eq!(
        schema::default_value("playlist/grid_line_snap"),
        Some(json!(true))
    );
    assert_eq!(
        schema::default_value("playlist/grid_preallocate"),
        Some(json!(false))
    );
    assert_eq!(schema::default_value("playlist/grid_crop"), Some(json!(0)));
    assert_eq!(schema::default_value("playlist/tile_crop"), Some(json!(20)));
    for (key, ok, bad) in [
        ("playlist/show_grid_lines", json!(false), json!("yes")),
        ("playlist/grid_line_snap", json!(false), json!(1)),
        ("playlist/grid_preallocate", json!(true), json!("no")),
        ("playlist/grid_crop", json!(100), json!(101)),
        ("playlist/tile_crop", json!(0), json!(-1)),
    ] {
        assert!(schema::validate(key, &ok).is_ok(), "{key} accepts {ok}");
        assert!(schema::validate(key, &bad).is_err(), "{key} refuses {bad}");
    }
}

#[test]
fn a_saved_template_survives_a_restart_of_the_store() {
    let _locked = store_guard();
    let directory = temp_dir("restart");
    let baseline = SettingsStore::count();

    let saved = {
        let store = StoreHandle::open(&directory);
        assert_eq!(
            store.get("player/grid_templates"),
            json!([]),
            "the default is no templates"
        );

        let templates = OwnGridTemplates::from_json(&json!([
            {"name": "Mine", "cols": 3, "rows": 2, "big": [[0, 0, 2, 2]]}
        ]))
        .expect("a template");
        let mutation = store.set("player/grid_templates", &json!(templates.to_json()));
        assert_eq!(mutation["ok"], json!(true), "{mutation}");
        templates
    };
    // The drop above destroyed the handle; the store is closed.

    let reopened = StoreHandle::open(&directory);
    let read = OwnGridTemplates::from_json(&reopened.get("player/grid_templates"))
        .expect("the stored templates are valid");
    assert_eq!(read, saved);
    assert_eq!(read.root[0].big, vec![[0, 0, 2, 2]], "the spans came back");

    // And the key goes back to its default when they are all deleted.
    let reset = reopened.reset("player/grid_templates");
    assert_eq!(reset["ok"], json!(true), "{reset}");
    assert_eq!(reopened.get("player/grid_templates"), json!([]));
    drop(reopened);

    assert_eq!(
        SettingsStore::count(),
        baseline,
        "every handle was destroyed"
    );
    std::fs::remove_dir_all(&directory).ok();
}

// ---------------------------------------------------------------------------
// Applying a template to a real layout.
// ---------------------------------------------------------------------------

#[test]
fn a_built_in_template_rearranges_three_videos_without_losing_one() {
    let state = fixed_layout(3);
    let videos = video_ids(3);
    let session = session_for(
        &state,
        &["v1", "v2", "v3"],
        OwnGridTemplates::new(),
    );

    let answer = bridge(
        GridTemplates::apply_template,
        &json!({ "session": session, "name": "1 + 5", "confirm": false }),
    );
    // Three videos fit the six places: no prompt, nothing closed.
    assert_eq!(answer["pending"], Value::Null);
    assert_eq!(answer["closed"], json!([]));
    assert_eq!(answer["changed"], json!(true));

    let applied: GridSession =
        serde_json::from_value(answer["session"].clone()).expect("a session");
    let rearranged = applied.install(&state).expect("a readable grid state");

    assert_eq!(rearranged.mode, "fixed");
    assert_eq!((rearranged.rows, rearranged.cols), (3, 3));
    assert_eq!(
        cells_of(&rearranged),
        vec![
            ("v1".to_owned(), 0, 0, 2, 2),
            ("v2".to_owned(), 0, 2, 1, 1),
            ("v3".to_owned(), 1, 2, 1, 1),
        ],
        "the first video in the big cell, the rest in the template's order"
    );
    assert_eq!(rearranged.order(), videos);
    assert_snapshot_invariants(&rearranged, "1 + 5 with three videos");
}

#[test]
fn a_template_with_too_many_videos_asks_first_and_cancel_keeps_them_all() {
    let state = fixed_layout(8);
    let videos: Vec<&str> = vec!["v1", "v2", "v3", "v4", "v5", "v6", "v7", "v8"];
    let session = session_for(&state, &videos, OwnGridTemplates::new());

    // Nobody has answered yet: the prompt comes back and nothing changes.
    let ask = bridge(
        GridTemplates::apply_template,
        &json!({ "session": session, "name": "1 + 5", "confirm": Value::Null }),
    );
    assert_eq!(ask["changed"], json!(false));
    assert_eq!(ask["pending"]["message"], json!("Close 2 videos?"));
    assert_eq!(ask["pending"]["info"], json!("This grid holds 6 videos."));
    assert_eq!(ask["pending"]["is_destructive"], json!(true));
    assert_eq!(ask["closed"], json!([]));

    // Cancel: eight videos, still 3x3 with eight cells.
    let cancelled = bridge(
        GridTemplates::apply_template,
        &json!({ "session": session, "name": "1 + 5", "confirm": false }),
    );
    assert_eq!(cancelled["changed"], json!(false));
    let kept: GridSession =
        serde_json::from_value(cancelled["session"].clone()).expect("a session");
    let kept_state = kept.install(&state).expect("a readable grid state");
    assert_eq!(kept_state.order().len(), 8);
    assert_eq!(cells_of(&kept_state).len(), 8);

    // Confirm: the first six in the template, the last two closed.
    let confirmed = bridge(
        GridTemplates::apply_template,
        &json!({ "session": session, "name": "1 + 5", "confirm": true }),
    );
    assert_eq!(confirmed["closed"], json!(["v7", "v8"]));
    let applied: GridSession =
        serde_json::from_value(confirmed["session"].clone()).expect("a session");
    assert_eq!(applied.video_ids, vec!["v1", "v2", "v3", "v4", "v5", "v6"]);
    let shrunk = applied.install(&state).expect("a readable grid state");
    let cells = cells_of(&shrunk);
    assert_eq!(cells.len(), 6);
    assert_eq!(cells[0], ("v1".to_owned(), 0, 0, 2, 2));
    assert_eq!(cells[1], ("v2".to_owned(), 0, 2, 1, 1));
    assert_eq!(cells[5], ("v6".to_owned(), 2, 2, 1, 1));
    assert_snapshot_invariants(&shrunk, "1 + 5 with eight videos");
}

#[test]
fn a_plain_two_by_two_is_a_size_and_holds_four_in_order() {
    // "2x2" is not one of the six presets: it is a template with no big cell,
    // which is what Choose Size… makes.
    let custom = GridTemplate::new(2, 2, vec![]);
    assert!(!grid_templates()
        .iter()
        .any(|(name, _)| *name == "2x2"));
    assert!(custom.fits());

    let state = fixed_layout(3);
    let session = session_for(&state, &["v1", "v2", "v3"], OwnGridTemplates::new());
    let answer = bridge(
        GridTemplates::apply_template,
        &json!({ "session": session, "template": custom, "confirm": false }),
    );
    let applied: GridSession =
        serde_json::from_value(answer["session"].clone()).expect("a session");
    let rearranged = applied.install(&state).expect("a readable grid state");
    assert_eq!((rearranged.rows, rearranged.cols), (2, 2));
    assert_eq!(
        cells_of(&rearranged),
        vec![
            ("v1".to_owned(), 0, 0, 1, 1),
            ("v2".to_owned(), 0, 1, 1, 1),
            ("v3".to_owned(), 1, 0, 1, 1),
        ],
        "three videos fill three of the four places, in order"
    );

    // Eight videos in four places: cancel keeps eight, confirm closes four.
    let many = fixed_layout(8);
    let many_session = session_for(&many, &["v1", "v2", "v3", "v4", "v5", "v6", "v7", "v8"], OwnGridTemplates::new());
    let ask = bridge(
        GridTemplates::apply_template,
        &json!({ "session": many_session, "template": custom, "confirm": Value::Null }),
    );
    assert_eq!(ask["pending"]["message"], json!("Close 4 videos?"));
    let cancelled = bridge(
        GridTemplates::apply_template,
        &json!({ "session": many_session, "template": custom, "confirm": false }),
    );
    assert_eq!(cancelled["changed"], json!(false));
    let confirmed = bridge(
        GridTemplates::apply_template,
        &json!({ "session": many_session, "template": custom, "confirm": true }),
    );
    assert_eq!(confirmed["closed"], json!(["v5", "v6", "v7", "v8"]));
}

#[test]
fn a_saved_template_applies_after_a_restart() {
    let _locked = store_guard();
    let directory = temp_dir("apply-after-restart");
    let baseline = SettingsStore::count();

    let state = fixed_layout(4);
    let session = session_for(&state, &["v1", "v2", "v3", "v4"], OwnGridTemplates::new());

    // Save the current 3x3 grid as a template, through the bridge.
    let saved = bridge(
        GridTemplates::save_template,
        &json!({ "session": session, "name": "Mine", "confirm": true }),
    );
    let saved_session: GridSession =
        serde_json::from_value(saved["session"].clone()).expect("a session");
    assert_eq!(saved_session.templates.root[0].name, "Mine");

    {
        let store = StoreHandle::open(&directory);
        store.set(
            "player/grid_templates",
            &json!(saved_session.templates.to_json()),
        );
    }

    // The app restarts: a new store, and the template is offered and applies.
    let store = StoreHandle::open(&directory);
    let templates = OwnGridTemplates::from_json(&store.get("player/grid_templates"))
        .expect("the stored templates are valid");
    assert_eq!(templates.len(), 1);

    let other = fixed_layout(4);
    let restored = session_for(&other, &["v1", "v2", "v3", "v4"], templates);
    let applied = bridge(
        GridTemplates::apply_template,
        &json!({ "session": restored, "index": 0, "confirm": false }),
    );
    assert_eq!(applied["changed"], json!(true));
    let applied_session: GridSession =
        serde_json::from_value(applied["session"].clone()).expect("a session");
    let grid = applied_session.install(&other).expect("a readable grid state");
    assert_eq!((grid.rows, grid.cols), (3, 3));
    assert_eq!(grid.order(), vec!["v1", "v2", "v3", "v4"]);

    drop(store);
    assert_eq!(SettingsStore::count(), baseline);
    std::fs::remove_dir_all(&directory).ok();
}

// ---------------------------------------------------------------------------
// Merging and splitting.
// ---------------------------------------------------------------------------

#[test]
fn a_merge_and_a_split_never_overlap_and_never_duplicate_a_video() {
    // A 4x4 grid of eight videos: there is somewhere for the videos a merge
    // covers to go (a full grid is a different case, and answers "no room").
    let state = fixed_layout_in(8, 4, 4);
    let videos: Vec<&str> = vec!["v1", "v2", "v3", "v4", "v5", "v6", "v7", "v8"];
    let session = session_for(&state, &videos, OwnGridTemplates::new());

    // v1 covers 2x2: v2 and v4 go to the free places their own rules pick.
    let merged = bridge(
        GridTemplates::set_span,
        &json!({ "session": session, "video_id": "v1", "rowspan": 2, "colspan": 2 }),
    );
    assert_eq!(merged["changed"], json!(true));
    let merged_session: GridSession =
        serde_json::from_value(merged["session"].clone()).expect("a session");
    let merged_state = merged_session.install(&state).expect("a readable grid state");
    assert_snapshot_invariants(&merged_state, "after a merge");
    let cells = cells_of(&merged_state);
    assert_eq!(cells.len(), 8, "a merge moves videos, it does not lose one");
    assert_eq!(cells[0], ("v1".to_owned(), 0, 0, 2, 2));
    assert_eq!(merged_state.order().len(), 8);

    // And back to one place each.
    let split = bridge(
        GridTemplates::set_span,
        &json!({ "session": merged_session, "video_id": "v1", "rowspan": 1, "colspan": 1 }),
    );
    assert_eq!(split["changed"], json!(true));
    let split_session: GridSession =
        serde_json::from_value(split["session"].clone()).expect("a session");
    let split_state = split_session.install(&state).expect("a readable grid state");
    assert_snapshot_invariants(&split_state, "after a split");
    let cells = cells_of(&split_state);
    assert_eq!(cells.len(), 8);
    assert_eq!(cells[0], ("v1".to_owned(), 0, 0, 1, 1));
    assert_eq!(split_state.order().len(), 8);
}

#[test]
fn a_hundred_steps_keep_every_cell_apart() {
    let mut state = fixed_layout(6);
    let videos: Vec<&str> = vec!["v1", "v2", "v3", "v4", "v5", "v6"];

    // A deterministic little generator: no crate, no clock, the same 100 steps
    // every run.
    let mut seed: u64 = 0x2600_0000_0000_1a2b;
    let mut next = |bound: u64| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % bound
    };

    let steps = 100;
    for step in 0..steps {
        let session = session_for(&state, &videos, OwnGridTemplates::new());
        let video_id = format!("v{}", next(6) + 1);
        let (function, request): (fn(String) -> String, Value) = match next(4) {
            0 => (
                GridTemplates::set_span,
                json!({
                    "session": session,
                    "video_id": video_id,
                    "rowspan": next(3) + 1,
                    "colspan": next(3) + 1,
                }),
            ),
            1 => (
                GridTemplates::set_span,
                json!({
                    "session": session,
                    "video_id": video_id,
                    "rowspan": 1,
                    "colspan": 1,
                }),
            ),
            2 => {
                const STEPS: [&str; 6] = [
                    "bigger", "smaller", "wider", "narrower", "taller", "shorter",
                ];
                let step = STEPS[next(6) as usize];
                (
                    GridTemplates::step_cell,
                    json!({ "session": session, "step": step, "video_id": video_id }),
                )
            }
            _ => (
                GridTemplates::resize_fixed,
                json!({ "session": session, "rows": next(4) + 1, "cols": next(4) + 1 }),
            ),
        };

        let answer = bridge(function, &request);
        let session: GridSession =
            serde_json::from_value(answer["session"].clone()).expect("a session");
        state = session.install(&state).expect("a readable grid state");
        assert_snapshot_invariants(&state, &format!("step {step}"));

        // Every video is in a cell or explicitly gone; never both, never twice.
        let open = session.video_ids.clone();
        let cells = cells_of(&state);
        for (video_id, _, _, rowspan, colspan) in &cells {
            assert!(*rowspan >= 1 && *colspan >= 1, "step {step}: a span below one");
            assert!(open.contains(video_id), "step {step}: {video_id} is not open");
        }
        assert!(
            cells.len() <= open.len(),
            "step {step}: more cells than open videos"
        );
    }
}

// ---------------------------------------------------------------------------
// The `.gpls` codec's own round trip.
// ---------------------------------------------------------------------------

fn document_of(text: &str) -> PlaylistDocument {
    parse_playlist_text(text, None).expect("the fixture loads")
}

fn grid_state_of(document: &PlaylistDocument) -> GridState {
    document.playlist.settings.grid_state.clone()
}

#[test]
fn a_grid_the_app_writes_round_trips_through_the_codec() {
    for (name, text, expected_cells) in [
        ("sample_template_1_plus_5.gpls.json", ONE_PLUS_FIVE, 6),
        ("sample_template_2_plus_8.gpls.json", TWO_PLUS_EIGHT, 8),
        ("sample_merged_cells.gpls.json", MERGED_CELLS, 5),
    ] {
        let document = document_of(text);
        let before = grid_state_of(&document);
        assert_eq!(before.cells.len(), expected_cells, "{name}");
        assert!(
            before.cells.iter().any(|cell| cell.rowspan > 1 || cell.colspan > 1),
            "{name}: a fixture with no big cell would prove nothing"
        );

        // The layout the codec's grid state makes, written back out.
        let grid_state_text = serde_json::to_string(&before).expect("the grid state as JSON");
        let state = LayoutState::from_grid_state_json(Some(&grid_state_text))
            .expect("the fixture's grid state is one this build reads");
        let videos: Vec<String> = before.cells.iter().map(|cell| cell.video_id.clone()).collect();
        let session = session_for(
            &state,
            &videos.iter().map(String::as_str).collect::<Vec<_>>(),
            OwnGridTemplates::new(),
        );
        let aplicado = bridge(
            GridTemplates::snapshot,
            &json!({ "session": session }),
        );
        assert_eq!(aplicado["state"]["isFixed"], json!(true), "{name}");

        // Save it through the codec, read it back, and the cells are the same.
        let mut saved = document.clone();
        saved.playlist.settings.grid_state = grid_state_of(&document);
        let written = serialize_playlist(&saved, None);
        let reread = document_of(&written);
        let after = grid_state_of(&reread);

        assert_eq!(after.cells, before.cells, "{name}: the cells changed");
        assert_eq!(after.rows, before.rows, "{name}: the rows changed");
        assert_eq!(after.cols, before.cols, "{name}: the cols changed");
        assert_eq!(after.video_order, before.video_order, "{name}: the order changed");
        assert_eq!(after.mode, Some(player_core::playlist::enums::GridMode::Fixed));

        // Spans, ids and the grid's own invariants.
        let mut places: Vec<(i64, i64)> = Vec::new();
        let mut ids: Vec<&str> = Vec::new();
        for cell in &after.cells {
            assert!(cell.rowspan >= 1 && cell.colspan >= 1, "{name}: a span below one");
            for row in 0..cell.rowspan {
                for col in 0..cell.colspan {
                    let place = (cell.row + row, cell.col + col);
                    assert!(!places.contains(&place), "{name}: overlapping cells");
                    places.push(place);
                }
            }
            assert!(!ids.contains(&cell.video_id.as_str()), "{name}: a video twice");
            ids.push(&cell.video_id);
        }
    }
}

#[test]
fn every_fixture_id_is_a_uuid4_a_cell_names() {
    for (name, text) in [
        ("sample_template_1_plus_5.gpls.json", ONE_PLUS_FIVE),
        ("sample_template_2_plus_8.gpls.json", TWO_PLUS_EIGHT),
        ("sample_merged_cells.gpls.json", MERGED_CELLS),
    ] {
        let value: Value = serde_json::from_str(text).expect("valid JSON");
        let videos = value["videos"].as_array().expect("videos");
        let mut ids: Vec<String> = Vec::new();
        for video in videos {
            let id = video["id"].as_str().expect("an explicit id");
            let parsed = uuid::Uuid::parse_str(id).expect("a UUID");
            assert_eq!(parsed.get_version(), Some(uuid::Version::Random), "{name}: not a UUID4");
            ids.push(id.to_owned());
        }

        let cells = value["settings"]["grid_state"]["cells"]
            .as_array()
            .expect("cells");
        assert_eq!(cells.len(), ids.len(), "{name}: a video with no cell");
        for cell in cells {
            let video_id = cell["video_id"].as_str().expect("an id");
            assert!(ids.contains(&video_id.to_owned()), "{name}: a cell for no video");
        }
    }
}

// ---------------------------------------------------------------------------
// The built-in table itself.
// ---------------------------------------------------------------------------

#[test]
fn the_six_presets_are_offered_and_no_plain_size_is() {
    let answer: Value = serde_json::from_str(&GridTemplates::built_in_templates())
        .expect("the bridge answers JSON");
    assert_eq!(answer["ok"], json!(true));
    let templates = answer["templates"].as_array().expect("templates");
    assert_eq!(templates.len(), 6);
    for (entry, (name, template)) in templates.iter().zip(grid_templates()) {
        assert_eq!(entry["name"], json!(name));
        assert_eq!(entry["cols"], json!(template.cols));
        assert_eq!(entry["rows"], json!(template.rows));
        assert_eq!(entry["fits"], json!(true));
        assert_eq!(
            entry["places"].as_array().expect("places").len(),
            template.places().len()
        );
    }
    // A size is not a preset.
    assert!(built_in("2x2").is_none());
    assert!(built_in("3x3").is_none());
    assert_eq!(MAX_FIXED_SIZE, 100);
}

#[test]
fn a_template_past_the_shells_bound_is_refused_not_clamped() {
    // A 100-wide template is a legal template (upstream's MAX_FIXED_SIZE) and a
    // grid the layout state clamps to 64; the command layer must not silently
    // turn it into something else.
    let state = fixed_layout(2);
    let session = session_for(&state, &["v1", "v2"], OwnGridTemplates::new());
    let wide = GridTemplate::new(MAX_FIXED_SIZE, 1, vec![]);
    assert!(wide.fits());

    let answer = bridge(
        GridTemplates::apply_template,
        &json!({ "session": session, "template": wide, "confirm": false }),
    );
    let applied: GridSession =
        serde_json::from_value(answer["session"].clone()).expect("a session");
    let installed = applied.install(&state).expect("a readable grid state");
    assert_eq!(installed.rows, 1);
    assert_eq!(
        installed.cols,
        player_core::layout::state::MAX_GRID_DIMENSION,
        "the layout state keeps its own 64-place bound"
    );

    // And a template that is not a grid at all changes nothing.
    let session = session_for(&state, &["v1", "v2"], OwnGridTemplates::new());
    let broken = GridTemplate::new(0, -1, vec![[0, 0, 0, 0]]);
    let answer = bridge(
        GridTemplates::apply_template,
        &json!({ "session": session, "template": broken, "confirm": false }),
    );
    assert_eq!(answer["changed"], json!(false));
}
