//! `GridEngine`: the nshm module TSX imports from `player-core` for every
//! layout computation.
//!
//! Shape: a handle to a Rust-owned [`LayoutState`], and pure synchronous
//! functions. Handles are stored in module scope behind a mutex, so a TSX hot
//! reload keeps the grid state and the weights moved by hand; nothing here
//! ever touches an NSH `Signal` or a foreign thread, which is why no reactive
//! plumbing is needed: TSX calls, gets a JSON snapshot and writes its own
//! signal.
//!
//! - `create(gridStateJson?, settingsJson?)` → a handle (`"grid-1"`).
//! - `snapshot(handle)` → the snapshot as JSON.
//! - `apply(handle, actionJson)` → `{ "snapshot": …, "changed": true }` as
//!   JSON (a refused action answers `{ "error": "…" }` instead of throwing,
//!   so a UI can show it).
//! - `stateJson(handle)` → the `.gpls` grid state to save.
//! - `destroy(handle)`.
//! - `defaults()` → the upstream settings defaults the store starts from.
//!
//! The JSON shapes are documented in `src/features/grid/types.ts`.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use nsh_core::prelude::*;

use crate::layout::state::{LayoutAction, LayoutState};

/// The `GridEngine` module's state: the layouts by handle.
struct Layouts {
    next: u64,
    by_handle: BTreeMap<String, LayoutState>,
}

fn layouts() -> &'static Mutex<Layouts> {
    static LAYOUTS: OnceLock<Mutex<Layouts>> = OnceLock::new();
    LAYOUTS.get_or_init(|| {
        Mutex::new(Layouts {
            next: 1,
            by_handle: BTreeMap::new(),
        })
    })
}

/// The video grid layout engine.
#[module]
pub struct GridEngine;

#[module]
impl GridEngine {
    /// Create a layout, from a `.gpls` `grid_state` JSON object when given
    /// (`null` for a fresh one), with settings overrides as JSON
    /// (`{"gridLineSnap":true,…}`). Returns the handle.
    ///
    /// A grid state that cannot be read does not silently become the defaults:
    /// the layout opens on them **and remembers the original text**, so the
    /// snapshot carries a `gridStateParseError` notice and `stateJson` hands the
    /// text back byte for byte until the user edits the layout (see
    /// [`LayoutState::with_load_error`]).
    pub fn create(grid_state_json: Option<String>, settings_json: Option<String>) -> String {
        let mut state = match LayoutState::from_grid_state_json(grid_state_json.as_deref()) {
            Ok(state) => state,
            Err(error) => {
                let raw = grid_state_json.unwrap_or_default();
                LayoutState::with_load_error(raw, error)
            }
        };
        if let Some(settings) = settings_json.as_deref() {
            let action = LayoutAction::SetSettings {
                settings_json: settings.to_owned(),
            };
            let _ = state.apply(&action);
        }
        let handle = {
            let mut guard = layouts().lock().unwrap_or_else(|poison| poison.into_inner());
            let handle = format!("grid-{}", guard.next);
            guard.next += 1;
            guard.by_handle.insert(handle.clone(), state);
            handle
        };
        handle
    }

    /// The layout's snapshot as JSON.
    pub fn snapshot(handle: String) -> String {
        with_state(&handle, |state| {
            serde_json::to_string(&state.snapshot()).unwrap_or_else(|error| {
                serde_json::json!({ "error": error.to_string() }).to_string()
            })
        })
        .unwrap_or_else(|| json_error("no such layout handle"))
    }

    /// Apply an action (`{"type":"setMode","mode":"auto_cols"}`); answers
    /// `{"snapshot": …, "changed": true}` or `{"error": "…"}`.
    pub fn apply(handle: String, action_json: String) -> String {
        let action: Result<LayoutAction, String> = serde_json::from_str(&action_json)
            .map_err(|error| format!("action: {error}"));
        let action = match action {
            Ok(action) => action,
            Err(error) => return json_error(&error),
        };
        with_state_mut(&handle, |state| match state.apply(&action) {
            Ok(outcome) => serde_json::json!({
                "changed": outcome.changed,
                "snapshot": state.snapshot(),
            })
            .to_string(),
            Err(error) => json_error(&error),
        })
        .unwrap_or_else(|| json_error("no such layout handle"))
    }

    /// The layout's `.gpls` grid state as JSON, the original mode string and
    /// unknown fields included.
    pub fn state_json(handle: String) -> String {
        with_state(&handle, LayoutState::to_grid_state_json)
            .unwrap_or_else(|| json_error("no such layout handle"))
    }

    /// Forget a layout. `true` when it was there.
    pub fn destroy(handle: String) -> bool {
        let mut guard = layouts().lock().unwrap_or_else(|poison| poison.into_inner());
        guard.by_handle.remove(&handle).is_some()
    }

    /// How many layouts exist (a test hook; TSX needs no exact count).
    pub fn count() -> u32 {
        let guard = layouts().lock().unwrap_or_else(|poison| poison.into_inner());
        guard.by_handle.len() as u32
    }

    /// The drop zone of a point inside a block of this size, by grid mode:
    /// `before`, `center`, `after`, `above`, `below`, or `none` for a point
    /// outside it or a block with no size. The pure `utils/drop_zone.py`
    /// rule TSX's drag overlay uses; the parity test compares the two.
    pub fn zone_at(x: f64, y: f64, width: f64, height: f64, grid_mode: String) -> String {
        let mode = crate::playlist::enums::GridMode::parse(&grid_mode)
            .unwrap_or(crate::playlist::enums::GridMode::AutoRows);
        match crate::layout::drop_zone::zone_at(x, y, width, height, mode) {
            Some(zone) => zone.as_str().to_owned(),
            None => "none".to_owned(),
        }
    }

    /// The upstream settings defaults the store starts from
    /// (`gridplayer/settings.py:151-170, 231, 243-247`).
    pub fn defaults() -> String {
        serde_json::json!({
            "gridMode": "auto_rows",
            "gridFit": true,
            "gridMatchShapes": true,
            "gridLink": true,
            "gridSize": 0,
            "gridRows": 3,
            "gridCols": 3,
            "gridPreallocate": false,
            "gridLineSnap": true,
            "showGridLines": true,
            "dropActionInternal": "insert",
            "singleModeStrip": "off",
            "singleModeStripSide": "auto",
            "singleModeCrop": 20,
        })
        .to_string()
    }
}

fn with_state<T>(handle: &str, f: impl FnOnce(&LayoutState) -> T) -> Option<T> {
    let guard = layouts().lock().unwrap_or_else(|poison| poison.into_inner());
    guard.by_handle.get(handle).map(f)
}

fn with_state_mut<T>(handle: &str, f: impl FnOnce(&mut LayoutState) -> T) -> Option<T> {
    let mut guard = layouts().lock().unwrap_or_else(|poison| poison.into_inner());
    guard.by_handle.get_mut(handle).map(f)
}

fn json_error(message: &str) -> String {
    serde_json::json!({ "error": message }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layout_is_created_applied_and_destroyed() {
        let handle = GridEngine::create(None, None);
        assert!(handle.starts_with("grid-"));

        let snapshot: serde_json::Value =
            serde_json::from_str(&GridEngine::snapshot(handle.clone())).unwrap();
        assert_eq!(snapshot["mode"], "auto_rows");
        assert_eq!(snapshot["cells"].as_array().unwrap().len(), 0);

        let applied: serde_json::Value = serde_json::from_str(&GridEngine::apply(
            handle.clone(),
            r#"{"type":"setVideos","videoIds":["a","b","c"]}"#.to_owned(),
        ))
        .unwrap();
        assert_eq!(applied["changed"], true);
        assert_eq!(
            applied["snapshot"]["cells"].as_array().unwrap().len(),
            3
        );

        let state_json: serde_json::Value =
            serde_json::from_str(&GridEngine::state_json(handle.clone())).unwrap();
        assert_eq!(state_json["video_order"][2], "c");

        assert!(GridEngine::destroy(handle.clone()));
        assert!(!GridEngine::destroy(handle));
    }

    #[test]
    fn a_refused_action_answers_an_error_not_a_panic() {
        let handle = GridEngine::create(None, None);
        let applied: serde_json::Value = serde_json::from_str(&GridEngine::apply(
            handle.clone(),
            r#"{"type":"setStripMode","mode":"nonsense"}"#.to_owned(),
        ))
        .unwrap();
        assert!(applied["error"].as_str().unwrap().contains("strip mode"));

        let parsed: serde_json::Value =
            serde_json::from_str(&GridEngine::apply(handle.clone(), "not json".to_owned()))
                .unwrap();
        assert!(parsed["error"].as_str().unwrap().contains("action"));
        GridEngine::destroy(handle);
    }

    #[test]
    fn an_unknown_handle_answers_an_error() {
        let value: serde_json::Value =
            serde_json::from_str(&GridEngine::snapshot("grid-0".to_owned())).unwrap();
        assert!(value["error"].as_str().unwrap().contains("handle"));
    }

    #[test]
    fn the_defaults_are_the_upstream_settings() {
        let defaults: serde_json::Value =
            serde_json::from_str(&GridEngine::defaults()).unwrap();
        assert_eq!(defaults["gridRows"], 3);
        assert_eq!(defaults["gridLineSnap"], true);
        assert_eq!(defaults["dropActionInternal"], "insert");
        assert_eq!(defaults["singleModeStrip"], "off");
    }

    /// A malformed grid state must not be overwritten by this build's
    /// defaults: it is preserved byte for byte, announced, and only dropped by
    /// an explicit layout edit that succeeds.
    #[test]
    fn a_grid_state_that_cannot_be_read_is_preserved_and_announced() {
        for (raw, expected) in [
            ("{{{ not json".to_owned(), "grid state:"),
            ("[]".to_owned(), "not an object"),
            (r#"{"mode":5}"#.to_owned(), "'mode' is not a string"),
            (r#"{"rows":"many"}"#.to_owned(), "'rows' is not a number"),
        ] {
            let handle = GridEngine::create(Some(raw.clone()), None);
            let snapshot: serde_json::Value =
                serde_json::from_str(&GridEngine::snapshot(handle.clone())).unwrap();
            assert_eq!(snapshot["mode"], "auto_rows");
            let notices = snapshot["notices"].as_array().unwrap();
            let notice = notices
                .iter()
                .find(|notice| notice["code"] == "grid_state_parse_error")
                .unwrap_or_else(|| panic!("{raw}: no parse-error notice"));
            assert!(
                notice["message"].as_str().unwrap().contains(expected),
                "{raw}: notice {:?} does not say {expected}",
                notice["message"]
            );

            // Saved back byte for byte, however often the snapshot is read.
            GridEngine::snapshot(handle.clone());
            assert_eq!(GridEngine::state_json(handle.clone()), raw);

            // A refused action keeps it...
            let refused: serde_json::Value = serde_json::from_str(&GridEngine::apply(
                handle.clone(),
                r#"{"type":"setStripMode","mode":"nonsense"}"#.to_owned(),
            ))
            .unwrap();
            assert!(refused["error"].is_string());
            assert_eq!(GridEngine::state_json(handle.clone()), raw);

            // ...and the first layout edit that succeeds drops it.
            let applied: serde_json::Value = serde_json::from_str(&GridEngine::apply(
                handle.clone(),
                r#"{"type":"setMode","mode":"auto_cols"}"#.to_owned(),
            ))
            .unwrap();
            assert_eq!(applied["changed"], true);
            assert!(applied["snapshot"]["notices"]
                .as_array()
                .unwrap()
                .iter()
                .all(|notice| notice["code"] != "grid_state_parse_error"));
            let saved: serde_json::Value =
                serde_json::from_str(&GridEngine::state_json(handle.clone())).unwrap();
            assert_eq!(saved["mode"], "auto_cols");
            GridEngine::destroy(handle);
        }
    }

    /// A fresh layout reads and writes its grid state; nothing is preserved.
    #[test]
    fn a_fresh_layout_is_not_a_preserved_one() {
        let handle = GridEngine::create(None, None);
        let state: serde_json::Value =
            serde_json::from_str(&GridEngine::state_json(handle.clone())).unwrap();
        assert_eq!(state["mode"], "auto_rows");
        assert_eq!(state["rows"], 3);
        GridEngine::destroy(handle);
    }

    /// An out-of-range divider index (or an own row that has no line set) is a
    /// typed refusal, not a panic, and leaves the layout as it was.
    #[test]
    fn an_out_of_range_divider_index_answers_an_error() {
        let handle = GridEngine::create(None, None);
        let set_up: serde_json::Value = serde_json::from_str(&GridEngine::apply(
            handle.clone(),
            r#"{"type":"setVideos","videoIds":["a","b","c","d"]}"#.to_owned(),
        ))
        .unwrap();
        let before = serde_json::to_string(&set_up["snapshot"]).unwrap();

        for action in [
            r#"{"type":"startDividerDrag","isColumn":true,"index":999,"own":null}"#,
            r#"{"type":"startDividerDrag","isColumn":true,"index":1,"own":null}"#,
            r#"{"type":"startDividerDrag","isColumn":false,"index":1,"own":999}"#,
            r#"{"type":"startDividerDrag","isColumn":true,"index":0,"own":0}"#,
        ] {
            let answer: serde_json::Value =
                serde_json::from_str(&GridEngine::apply(handle.clone(), action.to_owned()))
                    .unwrap();
            assert!(
                answer["error"].as_str().unwrap().contains("no such divider line"),
                "{action}: {answer}"
            );
            let snapshot: serde_json::Value =
                serde_json::from_str(&GridEngine::snapshot(handle.clone())).unwrap();
            assert_eq!(
                serde_json::to_string(&snapshot).unwrap(),
                before,
                "{action}: a refused action changes nothing"
            );
        }
        // The grid's own divider still starts a drag.
        let valid: serde_json::Value = serde_json::from_str(&GridEngine::apply(
            handle.clone(),
            r#"{"type":"startDividerDrag","isColumn":true,"index":0,"own":null}"#.to_owned(),
        ))
        .unwrap();
        assert!(valid["error"].is_null(), "{valid}");
        let moved: serde_json::Value = serde_json::from_str(&GridEngine::apply(
            handle.clone(),
            r#"{"type":"moveDivider","positionPx":200.0,"isSnapping":false}"#.to_owned(),
        ))
        .unwrap();
        assert_eq!(moved["changed"], true, "{moved}");
        GridEngine::destroy(handle);
    }

    /// A line index past the largest grid is a typed refusal before
    /// `Weights::with_line` can allocate anything.
    #[test]
    fn an_enormous_line_weight_index_answers_an_error() {
        let handle = GridEngine::create(None, None);
        for line in [
            "-1",
            "1000000000",
            "18446744073709551615",
        ] {
            let action =
                format!(r#"{{"type":"setLineWeights","line":{line},"weights":[1.0]}}"#);
            let answer: serde_json::Value =
                serde_json::from_str(&GridEngine::apply(handle.clone(), action.clone())).unwrap();
            assert!(answer["error"].is_string(), "{action}: {answer}");
            assert!(
                answer["snapshot"].is_null(),
                "{action}: a refused action writes no snapshot"
            );
        }
        // A line the layout can draw still works.
        let applied: serde_json::Value = serde_json::from_str(&GridEngine::apply(
            handle.clone(),
            r#"{"type":"setLineWeights","line":0,"weights":[1.0,3.0]}"#.to_owned(),
        ))
        .unwrap();
        assert!(applied["error"].is_null(), "{applied}");
        let state: serde_json::Value =
            serde_json::from_str(&GridEngine::state_json(handle.clone())).unwrap();
        assert_eq!(state["line_weights"], serde_json::json!([[1.0, 3.0]]));
        GridEngine::destroy(handle);
    }

    /// An exact slot outside the largest grid is a typed refusal: no drop, no
    /// panic, no state change.
    #[test]
    fn an_out_of_grid_slot_drop_answers_an_error() {
        let handle = GridEngine::create(None, None);
        let _ = GridEngine::apply(
            handle.clone(),
            r#"{"type":"setVideos","videoIds":["a","b"]}"#.to_owned(),
        );
        let before = GridEngine::state_json(handle.clone());
        for action in [
            r#"{"type":"dropTile","srcId":"a","dstId":null,"row":999,"col":0,"zone":"center"}"#,
            r#"{"type":"dropTile","srcId":"a","dstId":null,"row":0,"col":18446744073709551615,"zone":"center"}"#,
            r#"{"type":"dropFiles","videoIds":["c"],"row":999,"col":999,"zone":"center"}"#,
        ] {
            let answer: serde_json::Value =
                serde_json::from_str(&GridEngine::apply(handle.clone(), action.to_owned()))
                    .unwrap();
            assert!(
                answer["error"].as_str().unwrap().contains("no such grid cell"),
                "{action}: {answer}"
            );
            assert_eq!(GridEngine::state_json(handle.clone()), before, "{action}");
        }
        GridEngine::destroy(handle);
    }
}
