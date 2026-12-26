//! Grid templates and structure editing against the upstream golden oracle
//! (P3.2, issue #26).
//!
//! `tests/fixtures/grid_templates/grid_templates_oracle.json` is upstream
//! GridPlayer at commit `0d39520`, run as pure Python by the prepared generator
//! (see the README beside it). It is **not** hand-written and it is **not**
//! regenerated here: this file asserts its SHA-256 first, then replays every
//! case against the production controller — the same
//! [`GridTemplatesController`](player_core::grid_templates::controller::GridTemplatesController)
//! the nshm bridge and the shell call, so there is no shadow copy of any rule.
//!
//! Counts (each asserted, never sliced):
//!
//! | bucket | cases |
//! |---|---|
//! | `static_template_cases` | 6 |
//! | `template_geometry_cases` | 200 (`fits` 27 true / 173 false) |
//! | `own_templates_cases` | 45 |
//! | `template_manager_cases` | 51 (48 normal + 3 `multi_save` chains, 10 steps) |
//! | `structure_cases` | 685 (8 action kinds) |
//! | `structure_sequence_cases` | 200 sequences, 1,200 steps |
//!
//! # The one mapping this replay does
//!
//! Upstream is Python, so `OwnGridTemplates.model_validate` raises
//! `ValidationError`, `menu_generator_*` returns a Qt icon object, and a prompt
//! is consumed from a list. Here a refusal is `Err`, the icon is a string the
//! store's recorder writes, and the confirm answers are a `VecDeque` pushed to
//! exactly the way the generator pushed them, so prompt consumption across a
//! sequence's steps stays identical. Everything else — every cell, size, event
//! and prompt string — is compared field for field.

use std::collections::VecDeque;

use player_core::grid_templates::controller::{
    CommandOutcome, ConfirmPrompt, ConfirmReply, GridPorts, GridTemplatesController, PlayValue,
    TraceEvent,
};
use player_core::grid_templates::own_templates::{
    OwnGridTemplate, OwnGridTemplates,
};
use player_core::grid_templates::template::{GridTemplate, built_in, grid_templates};
use player_core::layout::grid::{GridCell, GridLayout};
use serde_json::{Value, json};

const ORACLE_TEXT: &str =
    include_str!("fixtures/grid_templates/grid_templates_oracle.json");

/// The oracle's SHA-256, as the generator wrote it (see the fixture README).
const ORACLE_SHA256: &str = "2a0683c248188e387e9114161dbfd57ec480782d8c692bb0c83752a9ac261a54";

// ---------------------------------------------------------------------------
// A self-contained SHA-256, so the fixture's provenance is checked without a
// new crate (FIPS 180-4, as `tests/freetiles_oracle.rs` has it).
// ---------------------------------------------------------------------------

const K: [u32; 64] = [
    0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5, 0x3956_c25b, 0x59f1_11f1, 0x923f_82a4,
    0xab1c_5ed5, 0xd807_aa98, 0x1283_5b01, 0x2431_85be, 0x550c_7dc3, 0x72be_5d74, 0x80de_b1fe,
    0x9bdc_06a7, 0xc19b_f174, 0xe49b_69c1, 0xefbe_4786, 0x0fc1_9dc6, 0x240c_a1cc, 0x2de9_2c6f,
    0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da, 0x983e_5152, 0xa831_c66d, 0xb003_27c8, 0xbf59_7fc7,
    0xc6e0_0bf3, 0xd5a7_9147, 0x06ca_6351, 0x1429_2967, 0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc,
    0x5338_0d13, 0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85, 0xa2bf_e8a1, 0xa81a_664b,
    0xc24b_8b70, 0xc76c_51a3, 0xd192_e819, 0xd699_0624, 0xf40e_3585, 0x106a_a070, 0x19a4_c116,
    0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5, 0x391c_0cb3, 0x4ed8_aa4a, 0x5b9c_ca4f, 0x682e_6ff3,
    0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208, 0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7,
    0xc671_78f2,
];

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h: [u32; 8] = [
        0x6a09_e667, 0xbb67_ae85, 0x3c6e_f372, 0xa54f_f53a, 0x510e_527f, 0x9b05_688c, 0x1f83_d9ab,
        0x5be0_cd19,
    ];
    let mut message = bytes.to_vec();
    let bit_len = (bytes.len() as u64) * 8;
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in message.chunks(64) {
        let mut w = [0u32; 64];
        for at in 0..16 {
            w[at] = u32::from_be_bytes([
                chunk[at * 4],
                chunk[at * 4 + 1],
                chunk[at * 4 + 2],
                chunk[at * 4 + 3],
            ]);
        }
        for at in 16..64 {
            let s0 = w[at - 15].rotate_right(7) ^ w[at - 15].rotate_right(18) ^ (w[at - 15] >> 3);
            let s1 = w[at - 2].rotate_right(17) ^ w[at - 2].rotate_right(19) ^ (w[at - 2] >> 10);
            w[at] = w[at - 16]
                .wrapping_add(s0)
                .wrapping_add(w[at - 7])
                .wrapping_add(s1);
        }
        let mut v = h;
        for at in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let temp1 = v[7]
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[at])
                .wrapping_add(w[at]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let temp2 = s0.wrapping_add(maj);
            v[7] = v[6];
            v[6] = v[5];
            v[5] = v[4];
            v[4] = v[3].wrapping_add(temp1);
            v[3] = v[2];
            v[2] = v[1];
            v[1] = v[0];
            v[0] = temp1.wrapping_add(temp2);
        }
        for at in 0..8 {
            h[at] = h[at].wrapping_add(v[at]);
        }
    }

    h.iter().map(|word| format!("{word:08x}")).collect()
}

// ---------------------------------------------------------------------------
// Reading the oracle.
// ---------------------------------------------------------------------------

fn oracle() -> Value {
    serde_json::from_str(ORACLE_TEXT).expect("the oracle is valid JSON")
}

fn bucket<'a>(oracle: &'a Value, key: &str) -> &'a Vec<Value> {
    oracle
        .get("buckets")
        .and_then(|buckets| buckets.get(key))
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("buckets.{key} is a list"))
}

fn non_vacuity(oracle: &Value, key: &str) -> i64 {
    oracle
        .get("non_vacuity")
        .and_then(|value| value.get(key))
        .and_then(Value::as_i64)
        .unwrap_or_else(|| panic!("non_vacuity.{key} is a number"))
}

fn int(value: &Value, key: &str) -> i64 {
    value
        .get(key)
        .and_then(Value::as_i64)
        .unwrap_or_else(|| panic!("{key}: a whole number in {value}"))
}

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("{key}: text in {value}"))
        .to_owned()
}

fn strings(value: &Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("{key}: a list of ids in {value}"))
        .iter()
        .map(|item| item.as_str().expect("an id").to_owned())
        .collect()
}

fn cell_of(value: &Value) -> GridCell {
    GridCell::spanning(
        text(value, "video_id"),
        int(value, "row") as usize,
        int(value, "col") as usize,
        int(value, "rowspan") as usize,
        int(value, "colspan") as usize,
    )
}

fn cell_json(cell: &GridCell) -> Value {
    json!({
        "video_id": cell.video_id,
        "row": cell.row,
        "col": cell.col,
        "rowspan": cell.rowspan,
        "colspan": cell.colspan,
    })
}

fn template_of(value: &Value) -> GridTemplate {
    let big: Vec<[i64; 4]> = value
        .get("big")
        .and_then(Value::as_array)
        .unwrap_or(&Vec::new())
        .iter()
        .map(|cell| {
            let parts = cell.as_array().expect("a big cell is an array");
            assert_eq!(parts.len(), 4, "a big cell is four numbers: {cell}");
            [
                parts[0].as_i64().expect("row"),
                parts[1].as_i64().expect("col"),
                parts[2].as_i64().expect("rowspan"),
                parts[3].as_i64().expect("colspan"),
            ]
        })
        .collect();
    GridTemplate::new(int(value, "cols"), int(value, "rows"), big)
}

fn own_of(value: &Value) -> OwnGridTemplate {
    OwnGridTemplate::new(
        text(value, "name"),
        int(value, "cols"),
        int(value, "rows"),
        template_of(value).big,
    )
}

fn own_json(templates: &OwnGridTemplates) -> Value {
    Value::Array(templates.to_json())
}

/// The first place two values differ, with its path — a failure that says what
/// is wrong instead of printing two 400-line documents.
fn difference(actual: &Value, expected: &Value, path: &str) -> Option<String> {
    match (actual, expected) {
        (Value::Object(left), Value::Object(right)) => {
            for (key, expected_value) in right {
                match left.get(key) {
                    Some(actual_value) => {
                        if let Some(found) =
                            difference(actual_value, expected_value, &format!("{path}.{key}"))
                        {
                            return Some(found);
                        }
                    }
                    None => return Some(format!("{path}.{key}: missing (expected {expected_value})")),
                }
            }
            for key in left.keys() {
                if !right.contains_key(key) {
                    return Some(format!("{path}.{key}: unexpected (is {})", left[key]));
                }
            }
            None
        }
        (Value::Array(left), Value::Array(right)) => {
            if left.len() != right.len() {
                return Some(format!(
                    "{path}: {} entries, expected {} ({actual} vs {expected})",
                    left.len(),
                    right.len()
                ));
            }
            for (index, (actual_value, expected_value)) in left.iter().zip(right).enumerate() {
                if let Some(found) = difference(
                    actual_value,
                    expected_value,
                    &format!("{path}[{index}]"),
                ) {
                    return Some(found);
                }
            }
            None
        }
        (actual, expected) if actual == expected => None,
        (actual, expected) => Some(format!("{path}: {actual} instead of {expected}")),
    }
}

fn assert_same(actual: &Value, expected: &Value, label: &str) {
    if let Some(found) = difference(actual, expected, "$") {
        panic!("{label}: {found}\nexpected:\n{}", serde_json::to_string_pretty(expected).expect("json"));
    }
}

// ---------------------------------------------------------------------------
// The ports: a recorder, exactly the boundary upstream's fakes sat at.
// ---------------------------------------------------------------------------

#[derive(Default)]
struct ReplayPorts {
    templates: OwnGridTemplates,
    answers: VecDeque<bool>,
    prompts: Vec<Value>,
    text_input_calls: Vec<Value>,
    /// One queued name per `ask_name` call, `None` for "the dialog was
    /// cancelled"; the generator's `input_name` for every call.
    names: VecDeque<Option<String>>,
    closed: Vec<String>,
    settings: Vec<(String, PlayValue)>,
}

impl ReplayPorts {
    fn with_templates(templates: OwnGridTemplates) -> Self {
        Self {
            templates,
            ..Self::default()
        }
    }
}

impl GridPorts for ReplayPorts {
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
        self.prompts.push(prompt.to_json());
        // The generator's `QCustomMessageBox`: the next scripted answer, and
        // `False` when none was left.
        if self.answers.pop_front().unwrap_or(false) {
            ConfirmReply::Yes
        } else {
            ConfirmReply::No
        }
    }

    fn ask_name(&mut self, title: &str, initial_value: &str) -> Option<String> {
        self.text_input_calls.push(json!({
            "title": title,
            "initial_value": initial_value,
        }));
        self.names.pop_front().flatten()
    }

    fn close_video_blocks(&mut self, ids: &[String]) {
        self.closed.extend(ids.iter().cloned());
    }

    fn set_playlist_setting(&mut self, key: &str, value: PlayValue) {
        self.settings.push((key.to_owned(), value));
    }
}

// ---------------------------------------------------------------------------
// A case's state, and its output, in the oracle's own shape.
// ---------------------------------------------------------------------------

fn controller_of(spec: &Value) -> GridTemplatesController {
    let cells: Vec<GridCell> = spec
        .get("cells")
        .and_then(Value::as_array)
        .expect("cells")
        .iter()
        .map(cell_of)
        .collect();
    let grid = GridLayout::new(
        int(spec, "max_rows") as usize,
        int(spec, "max_cols") as usize,
        spec.get("preallocate")
            .and_then(Value::as_bool)
            .expect("preallocate"),
        cells,
    );
    let active_id = spec
        .get("active_id")
        .and_then(Value::as_str)
        .map(str::to_owned);

    GridTemplatesController::new(
        grid,
        spec.get("is_fixed")
            .and_then(Value::as_bool)
            .expect("is_fixed"),
        text(spec, "mode"),
        strings(spec, "video_ids"),
        active_id,
    )
}

/// The generator's `base_spec()`: a 3x3 Fixed grid, four videos in its top-left
/// 2x2, nothing preallocated, `v1` active, no templates. It is what the
/// `multi_save` chains start every step from.
fn base_spec() -> Value {
    json!({
        "video_ids": ["v1", "v2", "v3", "v4"],
        "max_rows": 3,
        "max_cols": 3,
        "preallocate": false,
        "is_fixed": true,
        "mode": "fixed",
        "active_id": "v1",
        "initial_own": [],
        "cells": [
            {"video_id": "v1", "row": 0, "col": 0, "rowspan": 1, "colspan": 1},
            {"video_id": "v2", "row": 0, "col": 1, "rowspan": 1, "colspan": 1},
            {"video_id": "v3", "row": 1, "col": 0, "rowspan": 1, "colspan": 1},
            {"video_id": "v4", "row": 1, "col": 1, "rowspan": 1, "colspan": 1},
        ],
    })
}

fn initial_templates(spec: &Value) -> OwnGridTemplates {
    let initial = spec
        .get("initial_own")
        .cloned()
        .unwrap_or_else(|| json!([]));
    OwnGridTemplates::from_json(&initial).expect("the spec's templates are valid")
}

fn events_json(events: &[TraceEvent]) -> Value {
    Value::Array(events.iter().map(TraceEvent::to_json).collect())
}

fn output(
    controller: &GridTemplatesController,
    ports: &ReplayPorts,
    return_value: Value,
    events: &[TraceEvent],
) -> Value {
    json!({
        "return_value": return_value,
        "cells": controller.grid.cells.iter().map(cell_json).collect::<Vec<_>>(),
        "max_rows": controller.grid.max_rows,
        "max_cols": controller.grid.max_cols,
        "mode": controller.mode,
        "open_video_ids": controller.video_ids,
        "own_json": own_json(&ports.templates),
        "own_count": ports.templates.len(),
        "prompts": ports.prompts,
        "text_input_calls": ports.text_input_calls,
        "events": events_json(events),
    })
}

/// The invariants the generator asserted on every single case, kept here too:
/// no two cells over each other, every span at least one, every cell inside
/// the grid from a non-negative place, no video twice, and every cell's video
/// one of the open ones.
fn assert_invariants(controller: &GridTemplatesController, label: &str) {
    let mut covered: Vec<Vec<(usize, usize)>> = Vec::new();
    let mut ids: Vec<&str> = Vec::new();
    for cell in &controller.grid.cells {
        assert!(cell.rowspan >= 1 && cell.colspan >= 1, "{label}: bad span");
        assert!(
            cell.row + cell.rowspan <= controller.grid.max_rows
                && cell.col + cell.colspan <= controller.grid.max_cols,
            "{label}: a cell outside the grid: {cell:?}"
        );
        let mut area = Vec::new();
        for row in 0..cell.rowspan {
            for col in 0..cell.colspan {
                area.push((cell.row + row, cell.col + col));
            }
        }
        for previous in &covered {
            assert!(
                area.iter().all(|place| !previous.contains(place)),
                "{label}: overlapping cells"
            );
        }
        covered.push(area);
        if !cell.video_id.is_empty() {
            assert!(
                !ids.contains(&cell.video_id.as_str()),
                "{label}: a video in two cells"
            );
            ids.push(&cell.video_id);
            assert!(
                controller.video_ids.iter().any(|id| id == &cell.video_id),
                "{label}: a cell for a video that is not open"
            );
        }
    }

    // No video lost between the grid and the open list.
    for video_id in &controller.video_ids {
        assert!(
            ids.contains(&video_id.as_str()),
            "{label}: an open video with no cell ({video_id})"
        );
    }
}

// ---------------------------------------------------------------------------
// 1. Static templates (6) and 2. geometry (200).
// ---------------------------------------------------------------------------

#[test]
fn the_oracle_is_the_one_that_was_pinned() {
    assert_eq!(
        sha256_hex(ORACLE_TEXT.as_bytes()),
        ORACLE_SHA256,
        "the committed oracle is not the pinned one"
    );
}

#[test]
fn the_six_built_in_templates_are_upstreams() {
    let oracle = oracle();
    let cases = bucket(&oracle, "static_template_cases");
    assert_eq!(cases.len(), 6);
    assert_eq!(cases.len() as i64, non_vacuity(&oracle, "static_template_cases"));

    // The names and their order are upstream's dict.
    assert_eq!(grid_templates().len(), cases.len());
    for (case, (name, template)) in cases.iter().zip(grid_templates()) {
        let label = text(case, "name");
        assert_eq!(*name, label, "the built-in templates are in upstream's order");
        assert_eq!(template.cols, int(case, "cols"), "{label}: cols");
        assert_eq!(template.rows, int(case, "rows"), "{label}: rows");
        assert_eq!(
            Value::Array(template.big.iter().map(|cell| json!(cell)).collect()),
            case["big"],
            "{label}: big cells"
        );
        assert_eq!(template.fits(), case["expected_fits"], "{label}: fits");
        assert_eq!(
            Value::Array(
                template
                    .places()
                    .iter()
                    .map(|place| json!(place))
                    .collect()
            ),
            case["expected_places"],
            "{label}: places"
        );
    }

    // The provenance table says the same thing.
    let built_ins = oracle["provenance"]["built_in_templates"]
        .as_object()
        .expect("built_in_templates");
    assert_eq!(built_ins.len(), cases.len());
    for (name, template) in grid_templates() {
        let recorded = &built_ins[*name];
        assert_eq!(template.cols, int(recorded, "cols"), "{name}: cols");
        assert_eq!(template.rows, int(recorded, "rows"), "{name}: rows");
        assert_eq!(template.big.len(), recorded["big"].as_array().expect("big").len());
        assert_eq!(template.fits(), recorded["fits"], "{name}: fits");
    }
}

#[test]
fn template_geometry_is_upstreams_on_every_case() {
    let oracle = oracle();
    let cases = bucket(&oracle, "template_geometry_cases");
    assert_eq!(cases.len(), 200);
    assert_eq!(
        cases.len() as i64,
        non_vacuity(&oracle, "template_geometry_cases")
    );

    let mut fits_true = 0;
    for (index, case) in cases.iter().enumerate() {
        let template = template_of(case);
        let fits = template.fits();
        if fits {
            fits_true += 1;
        }
        assert_eq!(
            fits, case["expected_fits"],
            "case {index}: {template:?} fits"
        );
        assert_eq!(
            Value::Array(template.places().iter().map(|place| json!(place)).collect()),
            case["expected_places"],
            "case {index}: {template:?} places"
        );
    }

    assert_eq!(
        fits_true as i64,
        non_vacuity(&oracle, "template_geometry_fits_true")
    );
    assert_eq!(
        (cases.len() - fits_true) as i64,
        non_vacuity(&oracle, "template_geometry_fits_false")
    );
}

// ---------------------------------------------------------------------------
// 3. The templates of one's own (45).
// ---------------------------------------------------------------------------

#[test]
fn the_own_templates_model_is_upstreams_on_every_case() {
    let oracle = oracle();
    let cases = bucket(&oracle, "own_templates_cases");
    assert_eq!(cases.len(), 45);
    assert_eq!(
        cases.len() as i64,
        non_vacuity(&oracle, "own_templates_cases")
    );

    let mut added = 0;
    let mut removed = 0;
    let mut validated = 0;

    for (index, case) in cases.iter().enumerate() {
        match text(case, "op").as_str() {
            "added" => {
                added += 1;
                let initial = OwnGridTemplates::from_json(&case["initial"])
                    .expect("the case's starting templates are valid");
                let template = own_of(&case["template"]);
                assert_eq!(
                    own_json(&initial.added(template)),
                    case["expected_json"],
                    "case {index}: added"
                );
            }
            "removed" => {
                removed += 1;
                let initial = OwnGridTemplates::from_json(&case["initial"])
                    .expect("the case's starting templates are valid");
                let at = int(case, "index");
                assert_eq!(
                    own_json(&initial.removed(at)),
                    case["expected_json"],
                    "case {index}: removed({at})"
                );
            }
            "validate" => {
                validated += 1;
                // Upstream records the Python exception's name; here a refusal
                // is `Err`, so the comparison is "did it refuse, and if not,
                // what did it make of it".
                let raises = !case["raises"].is_null();
                let validated_value = OwnGridTemplates::from_json(&case["input_json"]);
                assert_eq!(
                    validated_value.is_err(),
                    raises,
                    "case {index}: {:?} should {} validate",
                    case["input_json"],
                    if raises { "not" } else { "" }
                );
                if let Ok(model) = validated_value {
                    assert_eq!(
                        own_json(&model),
                        case["normalized_json"],
                        "case {index}: normalized"
                    );
                }
            }
            other => panic!("case {index}: unknown op {other}"),
        }
    }

    // Every op is exercised: a vacuous bucket would pass the loop above.
    assert!(added > 0 && removed > 0 && validated > 0);
    assert_eq!(added + removed + validated, cases.len());
}

// ---------------------------------------------------------------------------
// 4. The template manager (51: 48 normal + 3 `multi_save` chains).
// ---------------------------------------------------------------------------

/// One template-manager action, on one controller, with one scripted port set.
fn run_manager_case(case: &Value) -> Value {
    let mut controller = controller_of(&case["spec"]);
    let mut ports = ReplayPorts::with_templates(initial_templates(&case["spec"]));

    let answers: Vec<bool> = case
        .get("confirm_answers")
        .and_then(Value::as_array)
        .expect("confirm_answers")
        .iter()
        .map(|answer| answer.as_bool().expect("an answer"))
        .collect();
    ports.answers.extend(answers);

    let name = case.get("input_name").cloned().unwrap_or(Value::Null);
    ports.names.push_back(name.as_str().map(str::to_owned));

    let action = &case["action"];
    let return_value = match action {
        Value::String(action) => match action.as_str() {
            // `save_none` is the generator's name for the same command with a
            // cancelled name dialog; the name itself comes from `input_name`.
            "save" | "save_none" => {
                controller.cmd_save(&mut ports);
                Value::Null
            }
            "delete_all" => {
                controller.cmd_delete_all(&mut ports);
                Value::Null
            }
            "menus" => json!({
                "own_menu": controller
                    .menu_generator_own(&mut ports)
                    .iter()
                    .map(|item| item.to_json())
                    .collect::<Vec<_>>(),
                "delete_menu": controller
                    .menu_generator_delete(&mut ports)
                    .iter()
                    .map(|item| item.to_json())
                    .collect::<Vec<_>>(),
            }),
            "can_save" => json!(controller.can_save(&mut ports)),
            "is_fixed_custom" => json!(controller.is_grid_fixed_custom(&mut ports)),
            other => panic!("unknown template-manager action {other}"),
        },
        Value::Array(parts) => {
            let action = parts[0].as_str().expect("an action name");
            let index = parts[1].as_i64().expect("an index");
            match action {
                "is_own" => json!(controller.is_own(&mut ports, index)),
                "set_own" => {
                    controller.cmd_set_own(&mut ports, index);
                    Value::Null
                }
                "delete" => {
                    controller.cmd_delete(&mut ports, index);
                    Value::Null
                }
                other => panic!("unknown template-manager action {other}"),
            }
        }
        other => panic!("unknown template-manager action form {other}"),
    };

    assert_invariants(&controller, &text(case, "label"));
    output(&controller, &ports, return_value, &controller.events)
}

#[test]
fn the_template_manager_is_upstreams_on_every_case() {
    let oracle = oracle();
    let cases = bucket(&oracle, "template_manager_cases");
    assert_eq!(cases.len(), 51);
    assert_eq!(
        cases.len() as i64,
        non_vacuity(&oracle, "template_manager_cases")
    );

    let mut normal = 0;
    let mut chains = 0;
    let mut chain_steps = 0;
    let mut with_settings_set = 0;
    let mut with_settings_reset = 0;

    for case in cases {
        if case.get("multi_save").and_then(Value::as_bool) == Some(true) {
            chains += 1;
            let names: Vec<Option<String>> = case["names_seq"]
                .as_array()
                .expect("names_seq")
                .iter()
                .map(|name| name.as_str().map(str::to_owned))
                .collect();
            let answers: Vec<bool> = case["conf_seq"]
                .as_array()
                .expect("conf_seq")
                .iter()
                .map(|answer| answer.as_bool().expect("an answer"))
                .collect();
            let steps = case["steps_out"].as_array().expect("steps_out");
            assert_eq!(steps.len(), names.len());
            assert_eq!(steps.len(), answers.len());

            // Each step starts from the templates the one before it left, on
            // the generator's own `make_spec()` grid (a 3x3 Fixed grid with
            // four videos in its top-left 2x2): a `multi_save` case carries no
            // `spec`, by the generator's design.
            let mut templates = OwnGridTemplates::new();
            let mut chain_json = Vec::new();
            for (step, (name, answer)) in names.iter().zip(&answers).enumerate() {
                let mut spec = base_spec();
                spec["initial_own"] = own_json(&templates);

                let mut controller = controller_of(&spec);
                let mut ports = ReplayPorts::with_templates(templates.clone());
                ports.answers.push_back(*answer);
                ports.names.push_back(name.clone());

                controller.cmd_save(&mut ports);
                assert_invariants(&controller, &format!("{} step {step}", text(case, "label")));
                let actual = output(&controller, &ports, Value::Null, &controller.events);

                assert_same(
                    &actual,
                    &steps[step],
                    &format!("{} step {step}", text(case, "label")),
                );
                chain_steps += 1;
                // The oracle's own counters include the chains' steps.
                if controller
                    .events
                    .iter()
                    .any(|event| matches!(event, TraceEvent::SettingsSet(_)))
                {
                    with_settings_set += 1;
                }
                if controller
                    .events
                    .iter()
                    .any(|event| matches!(event, TraceEvent::SettingsReset))
                {
                    with_settings_reset += 1;
                }
                templates = ports.templates.clone();
                chain_json.push(own_json(&templates));
            }
            assert_eq!(
                Value::Array(chain_json),
                case["expected_chain"],
                "{}: the chain's own templates",
                text(case, "label")
            );
        } else {
            normal += 1;
            let actual = run_manager_case(case);
            let expected = &case["expected"];
            assert_same(&actual, expected, &text(case, "label"));
            if expected["events"]
                .as_array()
                .expect("events")
                .iter()
                .any(|event| event["event"] == json!("settings_set"))
            {
                with_settings_set += 1;
            }
            if expected["events"]
                .as_array()
                .expect("events")
                .iter()
                .any(|event| event["event"] == json!("settings_reset"))
            {
                with_settings_reset += 1;
            }
        }
    }

    assert_eq!(normal, 48);
    assert_eq!(chains, 3);
    assert_eq!(chain_steps, 10);
    assert_eq!(
        with_settings_set as i64,
        non_vacuity(&oracle, "tm_cases_with_settings_set")
    );
    assert_eq!(
        with_settings_reset as i64,
        non_vacuity(&oracle, "tm_cases_with_settings_reset")
    );
}

// ---------------------------------------------------------------------------
// 5. The structure commands (685).
// ---------------------------------------------------------------------------

/// One structure action of a case, with the confirm answer(s) the case
/// scripts. Returns the command's own return value.
fn run_structure_action(
    controller: &mut GridTemplatesController,
    ports: &mut ReplayPorts,
    action: &Value,
) -> CommandOutcome {
    match text(action, "kind").as_str() {
        "set_grid_template_name" => {
            controller.cmd_set_grid_template(ports, &text(action, "name"))
        }
        "apply_template" => {
            let template = template_of(&action["template"]);
            controller.cmd_apply_grid_template(ports, &template)
        }
        "resize_fixed_grid" => {
            let rows = int(action, "rows");
            let cols = int(action, "cols");
            controller.cmd_resize_fixed_grid(ports, rows, cols)
        }
        "resize_fixed_internal" => {
            let rows = int(action, "rows");
            let cols = int(action, "cols");
            let preallocate = action["preallocate"].as_bool().expect("preallocate");
            controller.resize_fixed_internal(ports, rows, cols, preallocate)
        }
        "set_span" => controller.cmd_set_grid_cell_span(
            ports,
            &text(action, "video_id"),
            int(action, "rowspan"),
            int(action, "colspan"),
        ),
        "place_cell" => controller.cmd_place_grid_cell(
            ports,
            &text(action, "video_id"),
            int(action, "row"),
            int(action, "col"),
            int(action, "rowspan"),
            int(action, "colspan"),
        ),
        "step_cell" => {
            let video_id = action["video_id"].as_str();
            controller.cmd_step_grid_cell(ports, &text(action, "step"), video_id)
        }
        "reset_grid_sizes" => controller.cmd_reset_grid_sizes(ports),
        other => panic!("unknown structure action {other}"),
    }
}

#[test]
fn the_structure_commands_are_upstreams_on_every_case() {
    let oracle = oracle();
    let cases = bucket(&oracle, "structure_cases");
    assert_eq!(cases.len(), 685);
    assert_eq!(cases.len() as i64, non_vacuity(&oracle, "structure_cases"));

    let mut kinds: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    let mut overflow_prompts = 0;
    let mut remove_blocks = 0;
    let mut warnings = 0;
    let mut layout_changed = 0;

    for case in cases {
        let label = text(case, "label");
        let action = &case["action"];
        *kinds.entry(text(action, "kind")).or_default() += 1;

        let mut controller = controller_of(&case["spec"]);
        let mut ports = ReplayPorts::with_templates(initial_templates(&case["spec"]));
        ports.answers.extend(
            case["confirm_answers"]
                .as_array()
                .expect("confirm_answers")
                .iter()
                .map(|answer| answer.as_bool().expect("an answer")),
        );

        // The two actions that answer with a pair are asked before they run.
        let before = match text(action, "kind").as_str() {
            "resize_fixed_grid" => Some(json!({
                "can": controller.can_resize_fixed_grid(int(action, "rows"), int(action, "cols")),
            })),
            "set_span" => Some(json!({
                "can": controller.can_set_grid_cell_span(
                    &text(action, "video_id"),
                    int(action, "rowspan"),
                    int(action, "colspan"),
                ),
            })),
            "place_cell" => Some(json!({
                "can": controller.can_place_grid_cell(
                    &text(action, "video_id"),
                    int(action, "row"),
                    int(action, "col"),
                    int(action, "rowspan"),
                    int(action, "colspan"),
                ),
            })),
            "step_cell" => Some(json!({
                "can": controller.is_grid_cell_steppable(
                    &text(action, "step"),
                    action["video_id"].as_str(),
                ),
            })),
            "reset_grid_sizes" => Some(json!({ "can": controller.is_grid_sized() })),
            _ => None,
        };

        let outcome = run_structure_action(&mut controller, &mut ports, action);
        assert_invariants(&controller, &label);

        let return_value = match text(action, "kind").as_str() {
            "resize_fixed_grid" => json!({
                "can": before.expect("asked")["can"],
                "result": outcome.result,
            }),
            "resize_fixed_internal" => json!(outcome.result),
            "set_span" => json!([
                before.expect("asked")["can"],
                Value::Null,
                controller
                    .grid_cell_span(&text(action, "video_id"))
                    .map(|(rowspan, colspan)| json!([rowspan, colspan])),
            ]),
            "place_cell" => json!([before.expect("asked")["can"], outcome.result]),
            "step_cell" => json!([before.expect("asked")["can"], Value::Null]),
            "reset_grid_sizes" => json!([before.expect("asked")["can"], Value::Null]),
            "set_grid_template_name" | "apply_template" => Value::Null,
            other => panic!("unknown structure action {other}"),
        };

        let actual = output(&controller, &ports, return_value, &controller.events);
        assert_same(&actual, &case["expected"], &label);

        for event in &controller.events {
            match event {
                TraceEvent::Warning(_) => warnings += 1,
                TraceEvent::LayoutChanged => layout_changed += 1,
                TraceEvent::RemoveVideoBlocks(_) => remove_blocks += 1,
                _ => {}
            }
        }
        overflow_prompts += ports
            .prompts
            .iter()
            .filter(|prompt| {
                prompt["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("Close") && message.ends_with("videos?"))
            })
            .count();
    }

    // Every action kind is exercised, and the branch counters match the
    // oracle's own: a bucket that quietly emptied itself cannot pass.
    assert_eq!(kinds.len(), 8, "every action kind is replayed: {kinds:?}");
    assert_eq!(
        overflow_prompts as i64,
        non_vacuity(&oracle, "overflow_prompt_count")
            - sequence_counters(&oracle)["overflow_prompt_count"]
    );
    assert_eq!(
        remove_blocks as i64,
        non_vacuity(&oracle, "remove_video_blocks_events")
            - sequence_counters(&oracle)["remove_video_blocks_events"]
    );
    assert_eq!(
        warnings as i64,
        non_vacuity(&oracle, "warning_events")
            - sequence_counters(&oracle)["warning_events"]
    );
    assert_eq!(
        layout_changed as i64,
        non_vacuity(&oracle, "layout_changed_events")
            - sequence_counters(&oracle)["layout_changed_events"]
    );
}

// ---------------------------------------------------------------------------
// 6. The sequences (200 sequences, 1,200 steps).
// ---------------------------------------------------------------------------

#[derive(Default)]
struct SequenceCounters {
    overflow_prompt_count: i64,
    remove_video_blocks_events: i64,
    warning_events: i64,
    layout_changed_events: i64,
}

/// The counter totals the sequences alone contribute: the oracle's non-vacuity
/// numbers cover the structure cases **and** the sequences, so the structure
/// bucket's share is the difference (replayed below as its own count).
fn sequence_counters(oracle: &Value) -> std::collections::BTreeMap<&'static str, i64> {
    let mut counters = std::collections::BTreeMap::new();
    let mut sequence = SequenceCounters::default();
    for case in bucket(oracle, "structure_sequence_cases") {
        for step in case["steps"].as_array().expect("steps") {
            for prompt in step["new_prompts"].as_array().expect("new_prompts") {
                if prompt["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("Close") && message.ends_with("videos?"))
                {
                    sequence.overflow_prompt_count += 1;
                }
            }
            for event in step["new_events"].as_array().expect("new_events") {
                match event["event"].as_str() {
                    Some("remove_video_blocks") => sequence.remove_video_blocks_events += 1,
                    Some("warning") => sequence.warning_events += 1,
                    Some("layout_changed") => sequence.layout_changed_events += 1,
                    _ => {}
                }
            }
        }
    }
    counters.insert("overflow_prompt_count", sequence.overflow_prompt_count);
    counters.insert("remove_video_blocks_events", sequence.remove_video_blocks_events);
    counters.insert("warning_events", sequence.warning_events);
    counters.insert("layout_changed_events", sequence.layout_changed_events);
    counters
}

#[test]
fn the_structure_sequences_are_upstreams_on_every_step() {
    let oracle = oracle();
    let cases = bucket(&oracle, "structure_sequence_cases");
    assert_eq!(cases.len(), 200);
    assert_eq!(
        cases.len() as i64,
        non_vacuity(&oracle, "structure_sequence_cases")
    );

    let mut steps = 0;
    let mut overflow_prompts = 0;
    let mut remove_blocks = 0;
    let mut warnings = 0;
    let mut layout_changed = 0;

    for (index, case) in cases.iter().enumerate() {
        let mut controller = controller_of(&case["spec"]);
        let mut ports = ReplayPorts::with_templates(initial_templates(&case["spec"]));

        for (step, expected) in case["steps"]
            .as_array()
            .expect("steps")
            .iter()
            .enumerate()
        {
            let action = &expected["action"];
            let label = format!("sequence {index} step {step} ({})", text(action, "kind"));

            let events_before = controller.events.len();
            let prompts_before = ports.prompts.len();

            // The generator pushed this step's answer to the shared box before
            // running the step, so an answer nobody asked for carries over to
            // the next prompt — exactly as upstream's `qcm.answers` list did.
            ports
                .answers
                .push_back(action["answer"].as_bool().unwrap_or(true));

            let outcome = run_structure_action(&mut controller, &mut ports, action);
            assert_invariants(&controller, &label);

            let return_value = match text(action, "kind").as_str() {
                "resize_fixed_grid" | "place_cell" => json!(outcome.result),
                "set_grid_template_name" | "set_span" | "step_cell" | "reset_grid_sizes" => {
                    Value::Null
                }
                other => panic!("{label}: unknown action kind {other}"),
            };

            let new_events = &controller.events[events_before..];
            let new_prompts = &ports.prompts[prompts_before..];

            let actual = json!({
                "action": action,
                "return_value": return_value,
                "cells": controller.grid.cells.iter().map(cell_json).collect::<Vec<_>>(),
                "max_rows": controller.grid.max_rows,
                "max_cols": controller.grid.max_cols,
                "open_video_ids": controller.video_ids,
                "new_prompts": new_prompts,
                "new_events": events_json(new_events),
            });
            assert_same(&actual, expected, &label);

            steps += 1;
            overflow_prompts += new_prompts
                .iter()
                .filter(|prompt| {
                    prompt["message"].as_str().is_some_and(|message| {
                        message.contains("Close") && message.ends_with("videos?")
                    })
                })
                .count();
            for event in new_events {
                match event {
                    TraceEvent::RemoveVideoBlocks(_) => remove_blocks += 1,
                    TraceEvent::Warning(_) => warnings += 1,
                    TraceEvent::LayoutChanged => layout_changed += 1,
                    _ => {}
                }
            }
        }
    }

    assert_eq!(steps, 1_200);
    assert_eq!(
        steps as i64,
        non_vacuity(&oracle, "structure_sequence_steps")
    );

    let expected = sequence_counters(&oracle);
    assert_eq!(overflow_prompts as i64, expected["overflow_prompt_count"]);
    assert_eq!(remove_blocks as i64, expected["remove_video_blocks_events"]);
    assert_eq!(warnings as i64, expected["warning_events"]);
    assert_eq!(layout_changed as i64, expected["layout_changed_events"]);
}

// ---------------------------------------------------------------------------
// The provenance the port is built on.
// ---------------------------------------------------------------------------

#[test]
fn the_port_reads_the_same_constants_the_oracle_recorded() {
    let oracle = oracle();
    let constants = &oracle["provenance"]["constants"];

    assert_eq!(
        int(constants, "MAX_FIXED_SIZE"),
        player_core::grid_templates::template::MAX_FIXED_SIZE
    );
    assert_eq!(
        text(constants, "SETTING"),
        player_core::grid_templates::template::TEMPLATE_SETTING
    );

    let steps = constants["CELL_STEPS"].as_object().expect("CELL_STEPS");
    assert_eq!(steps.len(), 6);
    for (step, rows_and_cols) in steps {
        let rows = rows_and_cols[0].as_i64().expect("rows");
        let cols = rows_and_cols[1].as_i64().expect("cols");
        assert_eq!(
            player_core::grid_templates::template::cell_step(step),
            Some((rows, cols)),
            "{step}"
        );
    }

    // Upstream's default for the key is an empty array of templates.
    assert_eq!(
        constants["settings_defaults"][
            player_core::grid_templates::template::TEMPLATE_SETTING
        ],
        json!([])
    );

    // And the built-in table is the one this port ships.
    for (name, template) in grid_templates() {
        assert_eq!(
            built_in(name).map(|found| found.cols),
            Some(template.cols),
            "{name}"
        );
    }
}
