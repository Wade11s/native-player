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
    pub fn create(grid_state_json: Option<String>, settings_json: Option<String>) -> String {
        let mut state =
            LayoutState::from_grid_state_json(grid_state_json.as_deref()).unwrap_or_default();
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
}
