//! The template and structure bridge on request bodies this module cannot trust
//! (P3.2, issue #26).
//!
//! The store is the user's own `settings.json` and the request body is whatever
//! the shell was handed, so a template can carry any `i64` at all: a place or a
//! span of `i64::MAX`, `i64::MIN`, a negative span. Upstream is Python, where
//! those are big integers; here they are `i64`, and every one of them reaches
//! `fits`/`covered`/`places` through the public `GridTemplates` bridge methods.
//!
//! These tests call those methods — the same `#[module]` functions the TSX
//! feature calls — with the hostile bodies a hand-edited store or a foreign
//! client can send, and hold them to two things: a clean JSON answer (a panic
//! fails the test) and a bounded one (each of the places the answer names is
//! one a caller could actually ask about, not `2^63`). The `Instant` bounds are
//! deliberately generous — they only fail if the walk is proportional to a span
//! instead of to the places a grid can have.
//!
//! The oracle replay (`grid_templates_oracle.rs`) proves the commands are
//! upstream's on well-formed templates; `grid_templates_integration.rs` proves
//! they reach the app. This file proves the arithmetic holds when they do not.

use std::time::{Duration, Instant};

use player_core::grid_templates::bridge::GridTemplates;
use serde_json::{Value, json};

/// Each hostile call must finish well inside this; the real cost is one place
/// walk over at most `101 * 101` places plus one store entry.
const BOUND: Duration = Duration::from_secs(1);

/// The bridge method's answer, parsed, with `ok` checked.
fn bridge(function: fn(String) -> String, body: &Value) -> Value {
    let text = function(body.to_string());
    let answer: Value = serde_json::from_str(&text).expect("the bridge answers JSON");
    assert_eq!(answer["ok"], json!(true), "{answer}");
    answer
}

/// A 3x3 Fixed grid with three videos in it and no templates of its own.
fn session_json() -> Value {
    let cells: Vec<Value> = (0..3)
        .map(|index| {
            json!({
                "video_id": format!("v{}", index + 1),
                "row": 0,
                "col": index,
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
        "video_ids": ["v1", "v2", "v3"],
        "active_id": "v1",
        "templates": [],
    })
}

// ---------------------------------------------------------------------------
// Repro 1 and 2 of the review: `row + rowspan` and the span walk.
// ---------------------------------------------------------------------------

#[test]
fn a_place_past_i64_is_not_a_grid_and_places_nothing_for_ever() {
    let started = Instant::now();

    // `row + rowspan` = `i64::MAX + 1`: an overflow in `fits` before the fix.
    let body = json!({"template": {"cols": 3, "rows": 3, "big": [[i64::MAX, 0, 1, 1]]}});
    let answer = bridge(GridTemplates::template_geometry, &body);
    assert_eq!(answer["template"]["fits"], json!(false), "{answer}");
    // Nothing is covered (the place is past every place a grid asks about),
    // so the nine small places are still offered.
    assert_eq!(answer["count"]["big"], json!(1));
    assert_eq!(answer["count"]["small"], json!(9));
    assert_eq!(answer["count"]["places"], json!(10));
    assert_eq!(
        answer["template"]["places"].as_array().expect("places").len(),
        10
    );

    // A size of `i64::MAX` on both axes is not a grid, and its places stop one
    // place past the bound instead of walking `i64::MAX` rows.
    let boundless = json!({"template": {"cols": i64::MAX, "rows": i64::MAX, "big": []}});
    let answer = bridge(GridTemplates::template_geometry, &boundless);
    assert_eq!(answer["template"]["fits"], json!(false));
    // 101 rows by 101 columns, not `i64::MAX` rows.
    assert_eq!(answer["count"]["places"], json!(10_201));

    // Extreme negatives: neither the addition nor the walk bound may wrap.
    let below = json!({"template": {"cols": i64::MIN, "rows": i64::MIN,
                                    "big": [[i64::MIN, i64::MIN, 1, 1]]}});
    let answer = bridge(GridTemplates::template_geometry, &below);
    assert_eq!(answer["template"]["fits"], json!(false));
    assert_eq!(answer["count"]["places"], json!(1));

    assert!(started.elapsed() < BOUND, "took {:?}", started.elapsed());
}

#[test]
fn a_span_past_i64_is_not_walked() {
    let started = Instant::now();

    // A `rowspan` of `i64::MAX` used to walk towards `2^63` places in any
    // profile, before the answer was ever written.
    let body = json!({"template": {"cols": 3, "rows": 3, "big": [[0, 0, i64::MAX, 1]]}});
    let answer = bridge(GridTemplates::template_geometry, &body);
    assert_eq!(answer["template"]["fits"], json!(false), "{answer}");
    // The first column is covered — every place a 3x3 grid can ask about in it
    // — and the other six places are filled row by row, as upstream's own
    // rectangle walk would.
    assert_eq!(answer["count"]["places"], json!(7));
    assert_eq!(answer["count"]["small"], json!(6));
    let places = answer["template"]["places"].as_array().expect("places");
    assert_eq!(places.len(), 7);
    assert_eq!(places[0], json!([0, 0, i64::MAX, 1]));
    assert!(places.contains(&json!([0, 1, 1, 1])));
    assert!(places.contains(&json!([2, 2, 1, 1])));
    assert!(!places.contains(&json!([0, 0, 1, 1])));

    // A huge span across both axes at once costs the same bounded walk.
    let both = json!({"template": {"cols": 3, "rows": 3, "big": [[0, 0, i64::MAX, i64::MAX]]}});
    let answer = bridge(GridTemplates::template_geometry, &both);
    assert_eq!(answer["count"]["places"], json!(1));
    assert_eq!(answer["count"]["small"], json!(0));

    assert!(started.elapsed() < BOUND, "took {:?}", started.elapsed());
}

// ---------------------------------------------------------------------------
// Repro 3: `cell[2] * cell[3]` in the label.
// ---------------------------------------------------------------------------

#[test]
fn a_span_past_i64_still_labels_as_it_did() {
    let started = Instant::now();

    // The span product that used to overflow is gone; the label is the same
    // string the same template produced before.
    let body = json!({"template": {"cols": 3, "rows": 3, "big": [[0, 0, i64::MAX, 2]]}});
    let answer = bridge(GridTemplates::template_label, &body);
    assert_eq!(answer["label"], json!("3x3 grid, 1 big cell, 3 small cells"));
    assert_eq!(answer["places"], json!("4"));

    // And the ordinary labels are untouched.
    let answer = bridge(
        GridTemplates::template_label,
        &json!({"template": {"cols": 3, "rows": 2, "big": [[0, 0, 2, 2]]}}),
    );
    assert_eq!(answer["label"], json!("3x2 grid, 1 big cell, 2 small cells"));
    assert_eq!(answer["places"], json!("3"));

    assert!(started.elapsed() < BOUND, "took {:?}", started.elapsed());
}

// ---------------------------------------------------------------------------
// Repro 4: a hostile stored template in the session.
// ---------------------------------------------------------------------------

#[test]
fn a_hostile_stored_template_never_reaches_an_unbounded_walk() {
    let started = Instant::now();
    let mut session = session_json();
    // One entry with a huge span, one with a huge size: both are what a
    // hand-edited `player/grid_templates` (or a foreign client) can carry, and
    // neither is filtered before `own_json` reads it.
    session["templates"] = json!([
        {"name": "Hostile", "cols": 3, "rows": 3, "big": [[0, 0, i64::MAX, 1]]},
        {"name": "Vast", "cols": 3, "rows": i64::MAX, "big": []},
    ]);

    let snapshot = bridge(GridTemplates::snapshot, &json!({ "session": session }));
    let own = snapshot["own"].as_array().expect("own");
    assert_eq!(own.len(), 2, "{snapshot}");
    assert_eq!(own[0]["name"], json!("Hostile"));
    assert_eq!(own[0]["fits"], json!(false));
    assert_eq!(own[0]["places"], json!(7));
    assert_eq!(own[1]["name"], json!("Vast"));
    assert_eq!(own[1]["fits"], json!(false));
    // 101 rows by 3 columns, not `i64::MAX` rows.
    assert_eq!(own[1]["places"], json!(303));
    // Neither is a grid, so neither is offered as one.
    assert_eq!(snapshot["state"]["own"], json!([]));
    assert_eq!(snapshot["state"]["ownMenu"], json!([]));
    assert_eq!(snapshot["state"]["deleteMenu"], json!([]));

    // The command path over the same stored entries: the index-based delete
    // reads the store raw, so it is the one that used to add to a hostile
    // index.
    let deleted = bridge(
        GridTemplates::delete_template,
        &json!({ "session": session, "index": 0, "confirm": true }),
    );
    assert_eq!(deleted["changed"], json!(true));
    assert_eq!(deleted["closed"], json!([]));
    assert_eq!(
        deleted["session"]["templates"]
            .as_array()
            .expect("templates")
            .len(),
        1,
        "{deleted}"
    );
    assert_eq!(deleted["session"]["templates"][0]["name"], json!("Vast"));

    assert!(started.elapsed() < BOUND, "took {:?}", started.elapsed());
}

// ---------------------------------------------------------------------------
// Repro 5: a hostile template body handed to `apply_template`.
// ---------------------------------------------------------------------------

#[test]
fn a_hostile_template_body_is_refused_before_it_is_applied() {
    let session = session_json();
    for template in [
        json!({"cols": 3, "rows": 3, "big": [[0, 0, i64::MAX, 1]]}),
        json!({"cols": 3, "rows": 3, "big": [[i64::MAX, 0, 1, 1]]}),
        json!({"cols": 3, "rows": 3, "big": [[i64::MIN, i64::MIN, 1, 1]]}),
        json!({"cols": i64::MAX, "rows": i64::MAX, "big": []}),
    ] {
        let started = Instant::now();
        let body = json!({
            "session": session,
            "template": template,
            "confirm": true,
        });
        let answer = bridge(GridTemplates::apply_template, &body);
        // Upstream would apply a template that is not a grid; this build stops
        // at its own refusal — and never at an overflow on the way there.
        assert_eq!(answer["changed"], json!(false), "{answer}");
        assert_eq!(answer["applied"], json!(false), "{answer}");
        assert_eq!(answer["pending"], Value::Null, "{answer}");
        assert_eq!(answer["notice"], Value::Null, "{answer}");
        assert_eq!(answer["closed"], json!([]), "{answer}");
        // The grid is the one the session had: three rows, three cells.
        assert_eq!(answer["session"]["grid_state"]["rows"], json!(3), "{answer}");
        assert_eq!(
            answer["session"]["grid_state"]["cells"]
                .as_array()
                .expect("cells")
                .len(),
            3,
            "{answer}"
        );
        assert!(started.elapsed() < BOUND, "took {:?}", started.elapsed());
    }
}
