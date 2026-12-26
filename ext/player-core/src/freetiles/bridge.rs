//! `FreeTilesEngine`: the nshm module TSX imports from `player-core` for Free
//! Tiles, Mosaic and Fit Shapes.
//!
//! Shape, as P1.4's `GridEngine` has it: a handle to a Rust-owned
//! [`FreeLayoutSession`] and pure synchronous functions, the layouts in module
//! scope behind a mutex so a TSX hot reload keeps them. Every answer is a JSON
//! envelope — `{"ok": true, …}` or `{"ok": false, "error": "…"}` — so a bad
//! call never panics across the FFI boundary and never hands JS a NaN (the
//! geometry is checked to be finite before it is written).
//!
//! Stateless functions for what a UI asks once: [`FreeTilesEngine::modesLayout`]
//! (all six grid modes), `handleAt`, `openPieces`, `givenRect` and
//! `mosaicDragTiles`.
//!
//! Drag sessions are explicit: `beginDrag` opens one, `updateDrag` queries it
//! with the **absolute** pointer, and `endDrag`/`cancelDrag` close it.
//! `activeDragCount` is the leak test's hook: it returns to the baseline as
//! soon as every session is closed.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use nsh_core::prelude::*;
use serde_json::{Value, json};

use crate::playlist::enums::{GridMode, TileOverlap, TileSnap};
use crate::playlist::model::GridState;

use super::engine::{FreeLayoutSession, ModeLayout, modes_layout};
use super::types::{Rect, handle_named};

/// The `FreeTilesEngine` module's state: the layouts by handle.
struct Layouts {
    next: u64,
    by_handle: BTreeMap<String, FreeLayoutSession>,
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

/// A failure a caller sees as `{"ok": false, "error": …}`.
type Failure = String;

fn envelope_error(error: &str) -> String {
    json!({ "ok": false, "error": error }).to_string()
}

fn envelope(ok: Value) -> String {
    json!({ "ok": true, "value": ok }).to_string()
}

fn parse_json(text: &str) -> Result<Value, Failure> {
    serde_json::from_str(text).map_err(|error| format!("json: {error}"))
}

fn number(value: &Value, key: &str) -> Result<f64, Failure> {
    value
        .get(key)
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("{key}: not a number"))
}

fn rect_of(value: &Value, key: &str) -> Result<Rect, Failure> {
    let edges = value
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{key}: not an array"))?;
    if edges.len() != 4 {
        return Err(format!("{key}: not four edges"));
    }
    let mut out = [0.0; 4];
    for (at, edge) in edges.iter().enumerate() {
        out[at] = edge
            .as_f64()
            .ok_or_else(|| format!("{key}: edge {at} is not a number"))?;
    }
    let rect = Rect::from_array(out);
    if !rect.is_finite() {
        return Err(format!("{key}: not finite"));
    }
    Ok(rect)
}

fn rect_json(rect: Rect) -> Value {
    json!([rect.left, rect.top, rect.right, rect.bottom])
}

fn boxes_json(boxes: &[(String, crate::layout::boxes::Box)]) -> Value {
    Value::Array(
        boxes
            .iter()
            .map(|(id, b)| json!([id, [b.left, b.top, b.right, b.bottom]]))
            .collect(),
    )
}

fn rects_json(rects: &[(String, Rect)]) -> Value {
    Value::Array(
        rects
            .iter()
            .map(|(id, rect)| json!([id, rect_json(*rect)]))
            .collect(),
    )
}

fn shapes_of(value: &Value) -> BTreeMap<String, f64> {
    let mut shapes = BTreeMap::new();
    if let Some(map) = value.get("shapes").and_then(Value::as_object) {
        for (id, shape) in map {
            if let Some(shape) = shape.as_f64().filter(|shape| *shape > 0.0) {
                shapes.insert(id.clone(), shape);
            }
        }
    }
    shapes
}

fn snaps_of(value: &Value) -> Vec<TileSnap> {
    let Some(items) = value.get("snaps").and_then(Value::as_array) else {
        return TileSnap::ALL.to_vec();
    };
    items
        .iter()
        .filter_map(|snap| snap.as_str().and_then(TileSnap::parse))
        .collect()
}

fn mode_of(value: &Value) -> GridMode {
    value
        .get("mode")
        .and_then(Value::as_str)
        .and_then(GridMode::parse)
        .unwrap_or(GridMode::Free)
}

fn overlap_of(value: &Value) -> TileOverlap {
    value
        .get("overlap")
        .and_then(Value::as_str)
        .and_then(TileOverlap::parse)
        .unwrap_or(TileOverlap::Off)
}

fn ids_of(value: &Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|ids| {
            ids.iter()
                .filter_map(|id| id.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// A layout's snapshot, as TSX draws it.
fn snapshot(session: &mut FreeLayoutSession) -> Value {
    let (width, height) = session.area;
    let (columns, rows) = session.free.displayed_size();
    let guides = session.drag_guides();
    let pushed = session.drag_pushed();
    let drag = session.drag.as_ref().map(|drag| {
        json!({
            "id": drag.video_id,
            "rect": rect_json(drag.rect),
            "handle": [drag.handle.0, drag.handle.1],
            "isMove": drag.is_move(),
            "fits": drag.fits,
        })
    });
    json!({
        "mode": session.mode.as_str(),
        "area": [width, height],
        "boxes": boxes_json(&session.boxes(width, height)),
        "rects": rects_json(&session.rects()),
        "zOrder": session.free.tiles.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>(),
        "readOrder": session.free.order(),
        "lockedIds": session.free.tiles.iter().map(|(id, _)| id.clone())
            .filter(|id| session.free.is_locked(id)).collect::<Vec<_>>(),
        "guides": guides.iter().map(|guide| json!({
            "isColumn": guide.is_column,
            "position": guide.position,
            "start": guide.start,
            "end": guide.end,
            "kind": guide.kind.as_str(),
            "points": guide.points,
        })).collect::<Vec<_>>(),
        "pushed": rects_json(&pushed),
        "drag": drag,
        "undoCount": session.undo.len(),
        "displayedSize": [columns, rows],
        "gridState": serde_json::to_value(session.grid_state()).unwrap_or(Value::Null),
        "shapesBoxes": boxes_json(&session.shapes_boxes(width, height)),
        "sizes": serde_json::to_value(&session.sizes).unwrap_or(Value::Null),
    })
}

/// What a `modesLayout` call answers.
fn layout_json(layout: ModeLayout) -> Value {
    json!({
        "mode": layout.mode,
        "boxes": boxes_json(&layout.boxes),
        "isFallback": layout.is_fallback,
        "notice": layout.notice,
    })
}

/// The Free Tiles, Mosaic and Fit Shapes engine.
#[module]
pub struct FreeTilesEngine;

#[module]
impl FreeTilesEngine {
    /// The layout every one of the six grid modes computes, so the mode
    /// selector never has to fall back: `{"mode","ids","shapes","width",
    /// "height","rows","cols"}` in, `{"mode","boxes","isFallback","notice"}`
    /// out.
    pub fn modes_layout(request_json: String) -> String {
        let request = match parse_json(&request_json) {
            Ok(request) => request,
            Err(error) => return envelope_error(&error),
        };
        let (Ok(width), Ok(height)) = (number(&request, "width"), number(&request, "height")) else {
            return envelope_error("width and height are required numbers");
        };
        let ids = ids_of(&request, "ids");
        let rows = request.get("rows").and_then(Value::as_u64).unwrap_or(3) as usize;
        let cols = request.get("cols").and_then(Value::as_u64).unwrap_or(3) as usize;
        let layout = modes_layout(
            mode_of(&request),
            &ids,
            &shapes_of(&request),
            width,
            height,
            rows,
            cols,
        );
        envelope(layout_json(layout))
    }

    /// A layout of a mode, as a handle; `{"mode","width","height"}`.
    pub fn create(request_json: String) -> String {
        let request = match parse_json(&request_json) {
            Ok(request) => request,
            Err(error) => return envelope_error(&error),
        };
        let (Ok(width), Ok(height)) = (number(&request, "width"), number(&request, "height")) else {
            return envelope_error("width and height are required numbers");
        };
        if width <= 0.0 || height <= 0.0 {
            return envelope_error("width and height must be positive");
        }
        let mut session = FreeLayoutSession::new(mode_of(&request), width, height);
        session.tile_crop = request
            .get("tileCrop")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        session.is_reordered = request
            .get("isReordered")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        session.shapes = shapes_of(&request);
        let ids = ids_of(&request, "ids");
        if !ids.is_empty() {
            session.set_videos(&ids);
        }
        if let Some(state) = request.get("gridState").filter(|state| !state.is_null()) {
            match serde_json::from_value::<GridState>(state.clone()) {
                Ok(state) => session.load_grid_state(&state),
                Err(error) => return envelope_error(&format!("gridState: {error}")),
            }
        }

        let mut guard = layouts().lock().unwrap_or_else(|poison| poison.into_inner());
        let handle = format!("freetiles-{}", guard.next);
        let snapshot_value = snapshot(&mut session);
        guard.next += 1;
        guard.by_handle.insert(handle.clone(), session);
        envelope(json!({ "handle": handle, "snapshot": snapshot_value }))
    }

    /// The layout's snapshot.
    pub fn snapshot(handle: String) -> String {
        with_session(&handle, |session| envelope(snapshot(session)))
            .unwrap_or_else(|| envelope_error("no such layout handle"))
    }

    /// Apply an action; the answer carries the new snapshot.
    pub fn apply(handle: String, action_json: String) -> String {
        let action = match parse_json(&action_json) {
            Ok(action) => action,
            Err(error) => return envelope_error(&error),
        };
        with_session_mut(&handle, |session| match apply_action(session, &action) {
            Ok(()) => envelope(snapshot(session)),
            Err(error) => envelope_error(&error),
        })
        .unwrap_or_else(|| envelope_error("no such layout handle"))
    }

    /// The layout's `.gpls` `grid_state` JSON.
    pub fn state_json(handle: String) -> String {
        with_session(&handle, |session| {
            envelope(serde_json::to_value(session.grid_state()).unwrap_or(Value::Null))
        })
        .unwrap_or_else(|| envelope_error("no such layout handle"))
    }

    /// Whether a Fit Shapes step would change a video's tile: `{"id",
    /// "way"}` in, `true`/`false` out. A query: it changes nothing, so a UI
    /// can disable a step button before it is pressed (upstream
    /// `is_grid_cell_steppable`).
    pub fn shapes_size_steppable(handle: String, request_json: String) -> String {
        let request = match parse_json(&request_json) {
            Ok(request) => request,
            Err(error) => return envelope_error(&error),
        };
        let Some(video_id) = request.get("id").and_then(Value::as_str) else {
            return envelope_error("id: not a string");
        };
        let way = request.get("way").and_then(Value::as_i64).unwrap_or(1);
        with_session(&handle, |session| {
            envelope(Value::Bool(session.can_step_cell_size(video_id, way)))
        })
        .unwrap_or_else(|| envelope_error("no such layout handle"))
    }

    /// Forget a layout. `true` when it was there.
    pub fn destroy(handle: String) -> bool {
        let mut guard = layouts().lock().unwrap_or_else(|poison| poison.into_inner());
        guard.by_handle.remove(&handle).is_some()
    }

    /// How many layouts exist (a test hook).
    pub fn count() -> u32 {
        let guard = layouts().lock().unwrap_or_else(|poison| poison.into_inner());
        guard.by_handle.len() as u32
    }

    /// How many drag sessions are open, across all layouts (the leak test's
    /// hook: it must return to its baseline once every drag ended or was
    /// cancelled).
    pub fn active_drag_count() -> u32 {
        let guard = layouts().lock().unwrap_or_else(|poison| poison.into_inner());
        guard
            .by_handle
            .values()
            .filter(|session| session.drag.is_some())
            .count() as u32
    }

    /// The tile at a point and what of it is there: `{"tiles", "x", "y",
    /// "width", "height", "lockedIds", "isLockedHeld"}` in,
    /// `{"id","handle"} | null` out.
    pub fn handle_at(request_json: String) -> String {
        let request = match parse_json(&request_json) {
            Ok(request) => request,
            Err(error) => return envelope_error(&error),
        };
        let (Ok(x), Ok(y), Ok(width), Ok(height)) = (
            number(&request, "x"),
            number(&request, "y"),
            number(&request, "width"),
            number(&request, "height"),
        ) else {
            return envelope_error("x, y, width and height are required numbers");
        };
        let tiles = match tiles_of(&request) {
            Ok(tiles) => tiles,
            Err(error) => return envelope_error(&error),
        };
        let mut free = super::free_tiles::FreeTiles::new(
            tiles,
            width / height,
            ids_of(&request, "lockedIds"),
            Some(height),
            crate::playlist::enums::TileResize::Fit,
            true,
        );
        free.page_shape = width / height;
        let is_locked_held = request
            .get("isLockedHeld")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        match free.handle_at(x, y, width, height, is_locked_held) {
            Some((id, handle)) => envelope(json!({
                "id": id,
                "handle": [handle.0, handle.1],
                "handleName": super::types::handle_name(handle),
            })),
            None => envelope(Value::Null),
        }
    }

    /// The room the walls leave in pieces: `{"area":[4 edges],"walls":[[4]],
    /// "isDown"}`.
    pub fn open_pieces(request_json: String) -> String {
        let request = match parse_json(&request_json) {
            Ok(request) => request,
            Err(error) => return envelope_error(&error),
        };
        let area = match rect_of(&request, "area") {
            Ok(area) => area,
            Err(error) => return envelope_error(&error),
        };
        let mut walls = Vec::new();
        if let Some(items) = request.get("walls").and_then(Value::as_array) {
            for item in items {
                match rect_of(&json!({ "wall": item }), "wall") {
                    Ok(wall) => walls.push(wall),
                    Err(error) => return envelope_error(&error),
                }
            }
        }
        let is_down = request
            .get("isDown")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        envelope(Value::Array(
            super::arrange::open_pieces(area, &walls, is_down)
                .into_iter()
                .map(rect_json)
                .collect(),
        ))
    }

    /// A tile this much bigger or smaller: `{"rect","scale","width","height"}`.
    pub fn given_rect(request_json: String) -> String {
        let request = match parse_json(&request_json) {
            Ok(request) => request,
            Err(error) => return envelope_error(&error),
        };
        let (Ok(rect), Ok(scale), Ok(width), Ok(height)) = (
            rect_of(&request, "rect"),
            number(&request, "scale"),
            number(&request, "width"),
            number(&request, "height"),
        ) else {
            return envelope_error("rect, scale, width and height are required");
        };
        envelope(rect_json(super::arrange::given_rect(
            rect, scale, width, height,
        )))
    }

    /// The tiles a Mosaic drag sees, from all the tiles and the locked ids
    /// (upstream `tile_drag_of`'s filter): `{"tiles","hero","lockedIds"}`.
    pub fn mosaic_drag_tiles(request_json: String) -> String {
        let request = match parse_json(&request_json) {
            Ok(request) => request,
            Err(error) => return envelope_error(&error),
        };
        let tiles = match tiles_of(&request) {
            Ok(tiles) => tiles,
            Err(error) => return envelope_error(&error),
        };
        let hero = request
            .get("hero")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let mut free = super::free_tiles::FreeTiles::new(
            tiles,
            crate::layout::flow::DEFAULT_SHAPE,
            ids_of(&request, "lockedIds"),
            Some(1.0),
            crate::playlist::enums::TileResize::Fit,
            true,
        );
        free.page_shape = crate::layout::flow::DEFAULT_SHAPE;
        let filtered = super::engine::mosaic_drag_tiles(&free, &hero, &ids_of(&request, "lockedIds"));
        envelope(Value::Array(
            filtered
                .tiles
                .iter()
                .map(|(id, b)| json!([id, [b.left, b.top, b.right, b.bottom]]))
                .collect(),
        ))
    }
}

fn tiles_of(request: &Value) -> Result<Vec<(String, crate::layout::boxes::Box)>, Failure> {
    let items = request
        .get("tiles")
        .and_then(Value::as_array)
        .ok_or_else(|| "tiles: not an array".to_owned())?;
    let mut tiles = Vec::new();
    for item in items {
        let id = item
            .get("id")
            .or_else(|| item.get("videoId"))
            .and_then(Value::as_str)
            .ok_or_else(|| "tiles: an entry has no id".to_owned())?;
        let edges = item
            .get("box")
            .and_then(Value::as_array)
            .ok_or_else(|| "tiles: an entry has no box".to_owned())?;
        if edges.len() != 4 {
            return Err("tiles: a box is not four edges".to_owned());
        }
        let mut out = [0.0; 4];
        for (at, edge) in edges.iter().enumerate() {
            out[at] = edge
                .as_f64()
                .ok_or_else(|| "tiles: a box edge is not a number".to_owned())?;
        }
        if out.iter().any(|edge| !edge.is_finite()) {
            return Err("tiles: a box edge is not finite".to_owned());
        }
        tiles.push((
            id.to_owned(),
            crate::layout::boxes::Box::new(out[0], out[1], out[2], out[3]),
        ));
    }
    Ok(tiles)
}

fn apply_action(session: &mut FreeLayoutSession, action: &Value) -> Result<(), Failure> {
    let kind = action
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| "action: no type".to_owned())?;
    match kind {
        "setVideos" => {
            let ids = ids_of(action, "ids");
            session.shapes = shapes_of(action);
            session.set_videos(&ids);
            Ok(())
        }
        "setArea" => {
            let (Ok(width), Ok(height)) = (number(action, "width"), number(action, "height")) else {
                return Err("setArea: width and height are required numbers".to_owned());
            };
            if width <= 0.0 || height <= 0.0 {
                return Err("setArea: width and height must be positive".to_owned());
            }
            session.set_area(width, height);
            Ok(())
        }
        "setMode" => {
            // A drag under way is cancelled before the mode changes: its drop
            // must never land on the new mode's page.
            session.set_mode(mode_of(action));
            Ok(())
        }
        "setOptions" => {
            if let Some(crop) = action.get("tileCrop").and_then(Value::as_i64) {
                session.tile_crop = crop;
            }
            if let Some(is_reordered) = action.get("isReordered").and_then(Value::as_bool) {
                session.is_reordered = is_reordered;
            }
            if action.get("shapes").is_some() {
                session.shapes = shapes_of(action);
            }
            Ok(())
        }
        "arrange" => {
            session.arrange();
            Ok(())
        }
        "setLocked" => {
            let id = action
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "setLocked: no id".to_owned())?;
            let is_locked = action
                .get("isLocked")
                .and_then(Value::as_bool)
                .ok_or_else(|| "setLocked: no isLocked".to_owned())?;
            session.set_locked(id, is_locked);
            Ok(())
        }
        "unlockAll" => {
            session.unlock_all();
            Ok(())
        }
        "setRect" => {
            let id = action
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "setRect: no id".to_owned())?;
            let rect = rect_of(action, "rect")?;
            session.set_rect(id, rect);
            Ok(())
        }
        "beginDrag" => {
            let id = action
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "beginDrag: no id".to_owned())?;
            let handle = action
                .get("handle")
                .and_then(Value::as_str)
                .and_then(handle_named)
                .ok_or_else(|| "beginDrag: no handle".to_owned())?;
            let (Ok(x), Ok(y)) = (number(action, "x"), number(action, "y")) else {
                return Err("beginDrag: x and y are required numbers".to_owned());
            };
            let snaps = snaps_of(action);
            if !session.begin_drag(id, handle, (x, y), &snaps, overlap_of(action)) {
                return Err(format!("beginDrag: no tile {id}"));
            }
            Ok(())
        }
        "updateDrag" => {
            let (Ok(x), Ok(y)) = (number(action, "x"), number(action, "y")) else {
                return Err("updateDrag: x and y are required numbers".to_owned());
            };
            if session.drag.is_none() {
                return Err("updateDrag: no drag under way".to_owned());
            }
            let is_snapping = action
                .get("isSnapping")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let keeps_shape = action
                .get("keepsShape")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            if session.update_drag((x, y), is_snapping, keeps_shape).is_none() {
                return Err("updateDrag: no drag under way".to_owned());
            }
            Ok(())
        }
        "endDrag" => {
            if !session.end_drag() {
                return Err("endDrag: no drag under way".to_owned());
            }
            Ok(())
        }
        "cancelDrag" => {
            session.cancel_drag();
            Ok(())
        }
        "undo" => {
            if !session.undo() {
                return Err("undo: nothing to undo".to_owned());
            }
            Ok(())
        }
        "stepCellSize" => {
            let id = action
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "stepCellSize: no id".to_owned())?;
            let way = action.get("way").and_then(Value::as_i64).unwrap_or(1);
            // `None` is not an error: the step is unavailable (not Fit Shapes,
            // no gain, at the cap) and nothing changes, exactly as upstream's
            // disabled command does.
            session.step_cell_size(id, way);
            Ok(())
        }
        "loadGridState" => {
            let state = action
                .get("state")
                .ok_or_else(|| "loadGridState: no state".to_owned())?;
            let state: GridState = serde_json::from_value(state.clone())
                .map_err(|error| format!("loadGridState: {error}"))?;
            session.load_grid_state(&state);
            Ok(())
        }
        other => Err(format!("action: unknown type {other}")),
    }
}

fn with_session(handle: &str, f: impl FnOnce(&mut FreeLayoutSession) -> String) -> Option<String> {
    let mut guard = layouts().lock().unwrap_or_else(|poison| poison.into_inner());
    guard.by_handle.get_mut(handle).map(f)
}

fn with_session_mut(
    handle: &str,
    f: impl FnOnce(&mut FreeLayoutSession) -> String,
) -> Option<String> {
    let mut guard = layouts().lock().unwrap_or_else(|poison| poison.into_inner());
    guard.by_handle.get_mut(handle).map(f)
}
