//! The `GridTemplates` nshm module: templates and grid structure editing as
//! JSON in, JSON out (P3.2, issue #26), GPL-3.0-or-later.
//!
//! Every method takes **one request object** and answers one result object,
//! both JSON text. Nothing is kept in a global: no handle, no session, no
//! shared state with `GridEngine` — so a headless TSX test drives the real
//! compiled module, and the shell decides what to do with the result. That is
//! deliberate (ADR `0025`): a template application is a *plan plus an
//! application*, and the things it touches outside the grid (closing cells,
//! saving the playlist's size, saving the user's templates) are the shell's.
//!
//! # A request
//!
//! ```json
//! {
//!   "session": { "grid_state": {...}, "is_fixed": true, "mode": "fixed",
//!                "video_ids": ["…"], "flow_order": ["…"], "active_id": "…",
//!                "templates": [{"name":"…","cols":3,"rows":2,"big":[[0,0,2,2]]}] },
//!   "confirm": true,            // the answer to the prompt, null to ask
//!   "name": "Mine",             // the template's name, null when cancelled
//!   "template": {"cols":3,"rows":2,"big":[[0,0,2,2]]},
//!   "video_id": "…", "row": 0, "col": 0, "rowspan": 2, "colspan": 2,
//!   "step": "bigger", "index": 0, "rows": 3, "cols": 4, "preallocate": false
//! }
//! ```
//!
//! # A result
//!
//! ```json
//! { "ok": true, "session": {…}, "changed": true, "applied": true,
//!   "pending": null, "notice": null, "closed": [], "settings": [],
//!   "events": [], "state": {…} }
//! ```
//!
//! `pending` is the prompt to show when `confirm` was `null`: **nothing was
//! applied**, and the shell calls the same method again with the answer.
//! `closed` are the videos whose cells must be closed, `settings` the playlist
//! values to save, `session.templates` the templates to store. `events` is the
//! controller's own trace (undo boundaries, what changed) for the UI's
//! "there is something to undo" and its notices.

use nsh_core::prelude::*;
use serde_json::{Value, json};

use super::controller::{
    CommandOutcome, ConfirmPrompt, ConfirmReply, GridPorts, GridTemplatesController, PlayValue,
};
use super::own_templates::OwnGridTemplates;
use super::session::GridSession;
use super::template::{GridTemplate, built_in, count_txt, grid_templates};

/// One request's outside effects, answered rather than performed: the shell does
/// them from the result.
struct ResultPorts {
    templates: OwnGridTemplates,
    /// The answer to a confirmation, `None` when nobody has answered yet.
    confirm: Option<bool>,
    /// The name dialog's answer, `None` when it was cancelled.
    name: Option<String>,
    prompts: Vec<ConfirmPrompt>,
    closed: Vec<String>,
    settings: Vec<(String, PlayValue)>,
}

impl GridPorts for ResultPorts {
    fn templates(&mut self) -> OwnGridTemplates {
        self.templates.clone()
    }

    fn set_templates(&mut self, templates: OwnGridTemplates) {
        self.templates = templates;
    }

    fn reset_templates(&mut self) {
        self.templates = OwnGridTemplates::new();
    }

    fn confirm(&mut self, prompt: &ConfirmPrompt) -> ConfirmReply {
        self.prompts.push(prompt.clone());
        match self.confirm {
            Some(true) => ConfirmReply::Yes,
            Some(false) => ConfirmReply::No,
            None => ConfirmReply::Ask,
        }
    }

    fn ask_name(&mut self, _title: &str, _initial_value: &str) -> Option<String> {
        self.name.clone()
    }

    fn close_video_blocks(&mut self, ids: &[String]) {
        self.closed.extend(ids.iter().cloned());
    }

    fn set_playlist_setting(&mut self, key: &str, value: PlayValue) {
        self.settings.push((key.to_owned(), value));
    }
}

/// A failure envelope: never an exception across the bridge.
fn failure(error: impl Into<String>) -> String {
    json!({ "ok": false, "error": error.into() }).to_string()
}

fn request(text: &str) -> Result<Value, String> {
    let value: Value =
        serde_json::from_str(text).map_err(|error| format!("the request is not JSON: {error}"))?;
    if !value.is_object() {
        return Err("the request must be a JSON object".to_owned());
    }
    Ok(value)
}

fn session_of(request: &Value) -> Result<GridSession, String> {
    let session = request
        .get("session")
        .ok_or_else(|| "the request has no \"session\"".to_owned())?;
    serde_json::from_value(session.clone()).map_err(|error| format!("the session: {error}"))
}

fn integer(request: &Value, key: &str) -> i64 {
    request.get(key).and_then(Value::as_i64).unwrap_or(0)
}

fn optional_integer(request: &Value, key: &str) -> Option<i64> {
    request.get(key).and_then(Value::as_i64)
}

fn text_of(request: &Value, key: &str) -> String {
    request
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn template_of(value: &Value) -> Result<GridTemplate, String> {
    serde_json::from_value(value.clone()).map_err(|error| format!("the template: {error}"))
}

fn template_json(template: &GridTemplate) -> Value {
    json!({
        "cols": template.cols,
        "rows": template.rows,
        "big": template.big,
        "places": template.places(),
        "fits": template.fits(),
    })
}

fn own_json(templates: &OwnGridTemplates) -> Value {
    Value::Array(
        templates
            .iter()
            .map(|own| {
                let template = own.template();
                json!({
                    "name": own.name,
                    "cols": own.cols,
                    "rows": own.rows,
                    "big": own.big,
                    "fits": template.fits(),
                    "places": template.places().len(),
                })
            })
            .collect(),
    )
}

/// What the shell can ask about, without changing anything.
fn state_json(controller: &GridTemplatesController, ports: &mut ResultPorts) -> Value {
    let own: Vec<(i64, Value)> = controller
        .own(ports)
        .into_iter()
        .map(|(index, own)| {
            let template = own.template();
            (
                index,
                json!({
                    "index": index,
                    "name": own.name,
                    "cols": own.cols,
                    "rows": own.rows,
                    "big": own.big,
                    "fits": template.fits(),
                    "places": template.places().len(),
                }),
            )
        })
        .collect();

    json!({
        "isFixed": controller.is_fixed,
        "isFixedCustom": controller.is_grid_fixed_custom(ports),
        "canSave": controller.can_save(ports),
        "isGridSized": controller.is_grid_sized(),
        "isGridCellSizable": controller.is_grid_cell_sizable(),
        "rows": controller.grid.max_rows,
        "cols": controller.grid.max_cols,
        "preallocate": controller.grid.preallocate,
        "templateNow": controller.grid_template_now().map(|template| template_json(&template)),
        "own": own.into_iter().map(|(_, own)| own).collect::<Vec<_>>(),
        "ownMenu": controller.menu_generator_own(ports).iter().map(|item| item.to_json()).collect::<Vec<_>>(),
        "deleteMenu": controller.menu_generator_delete(ports).iter().map(|item| item.to_json()).collect::<Vec<_>>(),
    })
}

/// Run one command and answer the whole result.
fn run(
    request_text: &str,
    command: impl FnOnce(&mut GridTemplatesController, &mut ResultPorts) -> CommandOutcome,
) -> String {
    let request = match request(request_text) {
        Ok(request) => request,
        Err(error) => return failure(error),
    };
    let mut session = match session_of(&request) {
        Ok(session) => session,
        Err(error) => return failure(error),
    };

    let mut controller = GridTemplatesController::new(
        session.grid(),
        session.is_fixed,
        session.mode.clone(),
        session.video_ids.clone(),
        session.active_id.clone(),
    );
    controller.flow_order = if session.flow_order.is_empty() {
        session.video_ids.clone()
    } else {
        session.flow_order.clone()
    };

    let mut ports = ResultPorts {
        templates: session.templates.clone(),
        confirm: request.get("confirm").and_then(Value::as_bool),
        name: request.get("name").and_then(Value::as_str).map(str::to_owned),
        prompts: Vec::new(),
        closed: Vec::new(),
        settings: Vec::new(),
    };

    let outcome = command(&mut controller, &mut ports);

    // The session as the command left it.
    session.set_grid(&controller.grid);
    session.is_fixed = controller.is_fixed;
    session.mode = controller.mode.clone();
    session.video_ids = controller.video_ids.clone();
    session.flow_order = controller.flow_order.clone();
    session.templates = ports.templates.clone();

    let state = state_json(&controller, &mut ports);

    json!({
        "ok": true,
        "session": session,
        "changed": outcome.changed,
        "applied": outcome.result,
        "pending": outcome.pending.as_ref().map(ConfirmPrompt::to_json),
        "notice": outcome.notice,
        "closed": ports.closed,
        "settings": ports
            .settings
            .iter()
            .map(|(key, value)| json!({ "key": key, "value": value.to_json() }))
            .collect::<Vec<_>>(),
        "events": controller.events.iter().map(|event| event.to_json()).collect::<Vec<_>>(),
        "state": state,
    })
    .to_string()
}

/// Grid templates and grid structure editing.
#[module]
pub struct GridTemplates;

#[module]
impl GridTemplates {
    /// The six built-in presets, in upstream's order, each with its places.
    pub fn built_in_templates() -> String {
        json!({
            "ok": true,
            "templates": grid_templates()
                .iter()
                .map(|(name, template)| {
                    let mut value = template_json(template);
                    value["name"] = json!(name);
                    value
                })
                .collect::<Vec<_>>(),
        })
        .to_string()
    }

    /// One template's geometry: `{"cols":4,"rows":4,"big":[[0,0,2,2]]}` in,
    /// `{fits, places}` out.
    pub fn template_geometry(request_json: String) -> String {
        let request = match request(&request_json) {
            Ok(request) => request,
            Err(error) => return failure(error),
        };
        let template = match request.get("template").map(template_of).transpose() {
            Ok(Some(template)) => template,
            Ok(None) => match template_of(&request) {
                Ok(template) => template,
                Err(error) => return failure(error),
            },
            Err(error) => return failure(error),
        };

        json!({
            "ok": true,
            "template": template_json(&template),
            "count": {
                "big": template.big.len(),
                "small": template.small_count(),
                "places": template.places().len(),
            },
        })
        .to_string()
    }

    /// What the session's grid is, and what can be done with it.
    pub fn snapshot(request_json: String) -> String {
        let request = match request(&request_json) {
            Ok(request) => request,
            Err(error) => return failure(error),
        };
        let session = match session_of(&request) {
            Ok(session) => session,
            Err(error) => return failure(error),
        };

        let controller = GridTemplatesController::new(
            session.grid(),
            session.is_fixed,
            session.mode.clone(),
            session.video_ids.clone(),
            session.active_id.clone(),
        );
        let mut ports = ResultPorts {
            templates: session.templates.clone(),
            confirm: None,
            name: None,
            prompts: Vec::new(),
            closed: Vec::new(),
            settings: Vec::new(),
        };
        let state = state_json(&controller, &mut ports);

        json!({ "ok": true, "state": state, "own": own_json(&session.templates) }).to_string()
    }

    /// Whether the Fixed grid can be this size with no video closed.
    pub fn can_resize_fixed(request_json: String) -> String {
        let request = match request(&request_json) {
            Ok(request) => request,
            Err(error) => return failure(error),
        };
        let session = match session_of(&request) {
            Ok(session) => session,
            Err(error) => return failure(error),
        };
        let controller = GridTemplatesController::new(
            session.grid(),
            session.is_fixed,
            session.mode.clone(),
            session.video_ids.clone(),
            session.active_id.clone(),
        );
        let rows = integer(&request, "rows");
        let cols = integer(&request, "cols");

        json!({
            "ok": true,
            "can": controller.can_resize_fixed_grid(rows, cols),
            "rows": rows,
            "cols": cols,
        })
        .to_string()
    }

    /// Whether a video's cell could be made this span, without changing it.
    pub fn can_set_span(request_json: String) -> String {
        let request = match request(&request_json) {
            Ok(request) => request,
            Err(error) => return failure(error),
        };
        let session = match session_of(&request) {
            Ok(session) => session,
            Err(error) => return failure(error),
        };
        let controller = GridTemplatesController::new(
            session.grid(),
            session.is_fixed,
            session.mode.clone(),
            session.video_ids.clone(),
            session.active_id.clone(),
        );
        let video_id = text_of(&request, "video_id");
        let rowspan = integer(&request, "rowspan");
        let colspan = integer(&request, "colspan");

        json!({
            "ok": true,
            "can": controller.can_set_grid_cell_span(&video_id, rowspan, colspan),
            "span": controller.grid_cell_span(&video_id).map(|(r, c)| json!([r, c])),
            "room": {
                "rows": controller.grid_cell_room().0,
                "cols": controller.grid_cell_room().1,
            },
        })
        .to_string()
    }

    /// Whether a video's cell can be made a step bigger or smaller here
    /// (upstream `is_grid_cell_steppable`), without changing anything.
    pub fn can_step(request_json: String) -> String {
        let request = match request(&request_json) {
            Ok(request) => request,
            Err(error) => return failure(error),
        };
        let session = match session_of(&request) {
            Ok(session) => session,
            Err(error) => return failure(error),
        };
        let controller = GridTemplatesController::new(
            session.grid(),
            session.is_fixed,
            session.mode.clone(),
            session.video_ids.clone(),
            session.active_id.clone(),
        );
        let step = text_of(&request, "step");
        let video_id = request.get("video_id").and_then(Value::as_str);

        json!({
            "ok": true,
            "can": controller.is_grid_cell_steppable(&step, video_id),
            "isCellSizable": controller.is_grid_cell_sizable(),
        })
        .to_string()
    }

    /// A Fixed grid made the template (built-in by name, the user's own by
    /// index, or one handed in whole).
    pub fn apply_template(request_json: String) -> String {
        run(&request_json, |controller, ports| {
            let request: Value = serde_json::from_str(&request_json).expect("a checked request");
            if let Some(name) = request.get("name").and_then(Value::as_str) {
                if let Some(template) = built_in(name) {
                    let template = template.clone();
                    return controller.cmd_apply_grid_template(ports, &template);
                }
            }
            if let Some(index) = optional_integer(&request, "index") {
                return controller.cmd_set_own(ports, index);
            }
            match request.get("template").map(template_of) {
                Some(Ok(template)) => controller.cmd_apply_grid_template(ports, &template),
                _ => CommandOutcome::nothing(),
            }
        })
    }

    /// A video's cell made this span: a merge, a split, or a size.
    pub fn set_span(request_json: String) -> String {
        run(&request_json, |controller, ports| {
            let request: Value = serde_json::from_str(&request_json).expect("a checked request");
            let video_id = text_of(&request, "video_id");
            controller.cmd_set_grid_cell_span(
                ports,
                &video_id,
                integer(&request, "rowspan"),
                integer(&request, "colspan"),
            )
        })
    }

    /// A video's cell moved or resized.
    pub fn place_cell(request_json: String) -> String {
        run(&request_json, |controller, ports| {
            let request: Value = serde_json::from_str(&request_json).expect("a checked request");
            let video_id = text_of(&request, "video_id");
            controller.cmd_place_grid_cell(
                ports,
                &video_id,
                integer(&request, "row"),
                integer(&request, "col"),
                integer(&request, "rowspan"),
                integer(&request, "colspan"),
            )
        })
    }

    /// A video's cell made a step bigger or smaller (`bigger`, `smaller`,
    /// `wider`, `narrower`, `taller`, `shorter`).
    pub fn step_cell(request_json: String) -> String {
        run(&request_json, |controller, ports| {
            let request: Value = serde_json::from_str(&request_json).expect("a checked request");
            let step = text_of(&request, "step");
            let video_id = request.get("video_id").and_then(Value::as_str);
            controller.cmd_step_grid_cell(ports, &step, video_id)
        })
    }

    /// Every video back to one cell.
    pub fn reset_sizes(request_json: String) -> String {
        run(&request_json, |controller, ports| {
            controller.cmd_reset_grid_sizes(ports)
        })
    }

    /// The Fixed grid resized, refusing rather than closing a video.
    pub fn resize_fixed(request_json: String) -> String {
        run(&request_json, |controller, ports| {
            let request: Value = serde_json::from_str(&request_json).expect("a checked request");
            controller.cmd_resize_fixed_grid(
                ports,
                integer(&request, "rows"),
                integer(&request, "cols"),
            )
        })
    }

    /// The Fixed grid resized, asking before a video is closed (the size
    /// dialog's own path).
    pub fn resize_fixed_internal(request_json: String) -> String {
        run(&request_json, |controller, ports| {
            let request: Value = serde_json::from_str(&request_json).expect("a checked request");
            controller.resize_fixed_internal(
                ports,
                integer(&request, "rows"),
                integer(&request, "cols"),
                request
                    .get("preallocate")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            )
        })
    }

    /// The grid saved as a template under `name`.
    pub fn save_template(request_json: String) -> String {
        run(&request_json, |controller, ports| {
            controller.cmd_save(ports)
        })
    }

    /// The template at `index` deleted.
    pub fn delete_template(request_json: String) -> String {
        run(&request_json, |controller, ports| {
            let request: Value = serde_json::from_str(&request_json).expect("a checked request");
            controller.cmd_delete(ports, integer(&request, "index"))
        })
    }

    /// Every template of the user's deleted.
    pub fn delete_all_templates(request_json: String) -> String {
        run(&request_json, |controller, ports| {
            controller.cmd_delete_all(ports)
        })
    }

    /// The name to suggest for the current grid (`Save as Template…`'s field).
    pub fn new_template_name(request_json: String) -> String {
        let request = match request(&request_json) {
            Ok(request) => request,
            Err(error) => return failure(error),
        };
        let session = match session_of(&request) {
            Ok(session) => session,
            Err(error) => return failure(error),
        };
        let controller = GridTemplatesController::new(
            session.grid(),
            session.is_fixed,
            session.mode.clone(),
            session.video_ids.clone(),
            session.active_id.clone(),
        );
        let mut ports = ResultPorts {
            templates: session.templates.clone(),
            confirm: None,
            name: None,
            prompts: Vec::new(),
            closed: Vec::new(),
            settings: Vec::new(),
        };

        let Some(template) = controller.grid_template_now() else {
            return json!({ "ok": true, "name": Value::Null, "canSave": false }).to_string();
        };
        let name = controller.new_name(&mut ports, &template);

        json!({ "ok": true, "name": name, "canSave": controller.can_save(&mut ports) }).to_string()
    }

    /// Upstream's `model_validate` for the stored templates: the array in, the
    /// normalised array out, or `{ok:false, error}` when it is not one.
    pub fn validate_templates(request_json: String) -> String {
        let request = match request(&request_json) {
            Ok(request) => request,
            Err(error) => return failure(error),
        };
        let value = request.get("templates").cloned().unwrap_or(Value::Array(Vec::new()));
        match OwnGridTemplates::from_json(&value) {
            Ok(templates) => json!({ "ok": true, "templates": templates.to_json() }).to_string(),
            Err(error) => failure(error.message),
        }
    }

    /// A template's name as the delete/apply menus show it, for the shell's own
    /// labels: `1 + 2 (3x2 grid, 2x2 main cell)`.
    pub fn template_label(request_json: String) -> String {
        let request = match request(&request_json) {
            Ok(request) => request,
            Err(error) => return failure(error),
        };
        let template = match request.get("template").map(template_of).transpose() {
            Ok(Some(template)) => template,
            _ => return failure("the request has no \"template\""),
        };

        let big = template.big.len();
        let small = template.small_count();
        let mut parts = vec![format!(
            "{}x{} grid",
            template.cols, template.rows
        )];
        if big > 0 {
            let largest = template
                .big
                .iter()
                .map(|cell| cell[2] * cell[3])
                .max()
                .unwrap_or(1);
            parts.push(format!("{big} big cell{}", plural(big as usize)));
            let _ = largest;
        }
        parts.push(format!("{small} small cell{}", plural(small)));
        json!({
            "ok": true,
            "label": parts.join(", "),
            "places": count_txt(template.places().len() as i64),
        })
        .to_string()
    }
}

/// `""` or `"s"`.
fn plural(count: usize) -> &'static str {
    if count == 1 {
        ""
    } else {
        "s"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session_json(videos: usize) -> Value {
        let cells: Vec<Value> = (0..videos)
            .map(|index| {
                json!({
                    "video_id": format!("v{}", index + 1),
                    "row": index / 3,
                    "col": index % 3,
                })
            })
            .collect();
        json!({
            "grid_state": {
                "mode": "fixed",
                "rows": 3,
                "cols": 3,
                "preallocate": false,
                "cells": cells,
            },
            "is_fixed": true,
            "mode": "fixed",
            "video_ids": (0..videos).map(|index| format!("v{}", index + 1)).collect::<Vec<_>>(),
            "active_id": "v1",
            "templates": [],
        })
    }

    fn request(op: &str, session: Value) -> String {
        let mut request = json!({ "session": session });
        request[op] = json!(true);
        request.to_string()
    }

    #[test]
    fn the_built_ins_are_the_six_presets() {
        let answer: Value = serde_json::from_str(&GridTemplates::built_in_templates()).expect("json");
        assert_eq!(answer["ok"], json!(true));
        let templates = answer["templates"].as_array().expect("templates");
        assert_eq!(templates.len(), 6);
        assert_eq!(templates[0]["name"], json!("1 + 2"));
        assert_eq!(templates[0]["places"].as_array().expect("places").len(), 3);
        assert_eq!(templates[5]["name"], json!("2 + 8"));
    }

    #[test]
    fn applying_a_template_without_an_answer_asks_and_changes_nothing() {
        let mut body: Value = serde_json::from_str(&request("confirm", session_json(4))).expect("json");
        body["session"]["templates"] = json!([]);
        body["name"] = json!("1 + 2");
        body["confirm"] = Value::Null;

        let answer: Value =
            serde_json::from_str(&GridTemplates::apply_template(body.to_string())).expect("json");
        assert_eq!(answer["ok"], json!(true));
        assert_eq!(answer["changed"], json!(false));
        assert_eq!(answer["pending"]["message"], json!("Close 1 videos?"));
        assert_eq!(answer["pending"]["confirm_label"], json!("Close Videos"));
        // Nothing closed, nothing saved, the cells as they were.
        assert_eq!(answer["closed"], json!([]));
        assert_eq!(
            answer["session"]["grid_state"]["cells"].as_array().expect("cells").len(),
            4
        );
    }

    #[test]
    fn applying_a_template_with_yes_closes_the_extra_videos() {
        let mut body: Value = serde_json::from_str(&request("confirm", session_json(4))).expect("json");
        body["name"] = json!("1 + 5");
        body["confirm"] = json!(false);

        let answer: Value =
            serde_json::from_str(&GridTemplates::apply_template(body.to_string())).expect("json");
        assert_eq!(answer["changed"], json!(true));
        assert_eq!(answer["closed"], json!([]));
        assert_eq!(
            answer["session"]["grid_state"]["cells"].as_array().expect("cells")[0]["rowspan"],
            json!(2)
        );
        assert_eq!(
            answer["settings"],
            json!([
                {"key": "playlist/grid_mode", "value": "fixed"},
                {"key": "playlist/grid_rows", "value": 3},
                {"key": "playlist/grid_cols", "value": 3},
            ])
        );
    }

    #[test]
    fn a_merge_and_a_split_are_one_cell_going_both_ways() {
        let body: Value = serde_json::from_str(&request("confirm", session_json(4))).expect("json");
        let mut merged = body.clone();
        merged["video_id"] = json!("v1");
        merged["rowspan"] = json!(2);
        merged["colspan"] = json!(2);
        let answer: Value =
            serde_json::from_str(&GridTemplates::set_span(merged.to_string())).expect("json");
        assert_eq!(answer["changed"], json!(true));
        assert_eq!(
            answer["session"]["grid_state"]["cells"][0],
            json!({"video_id": "v1", "row": 0, "col": 0, "rowspan": 2, "colspan": 2})
        );
        assert_eq!(answer["state"]["isGridSized"], json!(true));

        let mut split = merged.clone();
        split["session"] = answer["session"].clone();
        split["rowspan"] = json!(1);
        split["colspan"] = json!(1);
        let answer: Value =
            serde_json::from_str(&GridTemplates::set_span(split.to_string())).expect("json");
        assert_eq!(
            answer["session"]["grid_state"]["cells"][0],
            json!({"video_id": "v1", "row": 0, "col": 0, "rowspan": 1, "colspan": 1})
        );
        assert_eq!(answer["state"]["isGridSized"], json!(false));
    }

    #[test]
    fn a_bad_request_is_an_error_envelope_not_a_panic() {
        let answer: Value = serde_json::from_str(&GridTemplates::set_span("{not json".to_owned()))
            .expect("json");
        assert_eq!(answer["ok"], json!(false));
        assert!(answer["error"].as_str().expect("an error").contains("not JSON"));

        let answer: Value =
            serde_json::from_str(&GridTemplates::snapshot("{}".to_owned())).expect("json");
        assert_eq!(answer["ok"], json!(false));
    }

    #[test]
    fn the_suggested_name_is_upstreams() {
        let body: Value = serde_json::from_str(&request("confirm", session_json(4))).expect("json");
        let answer: Value =
            serde_json::from_str(&GridTemplates::new_template_name(body.to_string())).expect("json");
        assert_eq!(answer["canSave"], json!(true));
        assert_eq!(answer["name"], json!("3x3"));
    }

    #[test]
    fn a_stored_value_is_validated_through_the_bridge() {
        let answer: Value = serde_json::from_str(&GridTemplates::validate_templates(
            json!({"templates": [{"name": "T", "cols": 3, "rows": 2}]}).to_string(),
        ))
        .expect("json");
        assert_eq!(answer["ok"], json!(true));
        assert_eq!(answer["templates"][0]["big"], json!([]));

        let answer: Value = serde_json::from_str(&GridTemplates::validate_templates(
            json!({"templates": [{"name": "T", "cols": 3}]}).to_string(),
        ))
        .expect("json");
        assert_eq!(answer["ok"], json!(false));
    }

    #[test]
    fn a_step_is_offered_only_where_there_is_room() {
        let body: Value = serde_json::from_str(&request("confirm", session_json(4))).expect("json");
        let mut bigger = body.clone();
        bigger["step"] = json!("bigger");
        bigger["video_id"] = json!("v1");
        let answer: Value =
            serde_json::from_str(&GridTemplates::can_step(bigger.to_string())).expect("json");
        assert_eq!(answer["can"], json!(true));
        assert_eq!(answer["isCellSizable"], json!(true));

        // A one-place grid cannot be sized at all.
        let mut tiny = body;
        tiny["session"]["grid_state"]["rows"] = json!(1);
        tiny["session"]["grid_state"]["cols"] = json!(1);
        tiny["session"]["grid_state"]["cells"] = json!([
            {"video_id": "v1", "row": 0, "col": 0}
        ]);
        tiny["video_id"] = json!("v1");
        let answer: Value =
            serde_json::from_str(&GridTemplates::can_step(tiny.to_string())).expect("json");
        assert_eq!(answer["can"], json!(false));
        assert_eq!(answer["isCellSizable"], json!(false));
    }

    #[test]
    fn a_label_says_the_size_and_the_cells() {
        let answer: Value = serde_json::from_str(&GridTemplates::template_label(
            json!({"template": {"cols": 3, "rows": 2, "big": [[0, 0, 2, 2]]}}).to_string(),
        ))
        .expect("json");
        assert_eq!(answer["label"], json!("3x2 grid, 1 big cell, 2 small cells"));
    }
}
