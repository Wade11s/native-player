//! Fit Shapes' `sizes` geometry and `size_step` search against the golden
//! oracle (P3.1, issue #25: review finding M2 and L3).
//!
//! `tests/fixtures/freetiles/freetiles_size_step_oracle.json` is upstream
//! GridPlayer at commit `0d39520`, run as real `FlowLayout` in
//! `FlowMode.SHAPES` by the prepared generator (see the README beside it). It
//! is **not** hand-written and it is **not** regenerated here: this file
//! asserts its SHA-256 first, then replays every case against the production
//! code in `src/freetiles/fit_shapes.rs`.
//!
//! Counts (each asserted, never sliced):
//!
//! | bucket | cases |
//! |---|---|
//! | `shapes_boxes_cases` | 100 (62 of them with boxes that differ from the empty-sizes baseline) |
//! | `size_step_cases` | 750 (266 steppable / 484 not, 223 not a raw ±1 step, 17 at the cap) |
//! | `sequence_size_step_cases` | 80 sequences, 480 steps |
//!
//! Why this oracle exists: P1.4's `FlowLayout` (`src/layout/flow.rs`) has its
//! `worth()` stubbed to `None`, so setting `sizes` there changes neither the
//! lines nor the boxes. `src/layout/` stays untouched (issue #25's rule):
//! `src/freetiles/fit_shapes.rs` computes the real worth and reuses P1.4's
//! public `best_splits` / `split_scorer` / `justified_boxes` / `measure_split`,
//! so `sizes` really moves the geometry, and `size_step` really searches.

use std::collections::BTreeMap;

use player_core::freetiles::fit_shapes::{MAX_SIZE_STEPS, SIZE_STEP_GAIN, SIZE_WORTH, ShapesFitter};
use player_core::layout::boxes::Box;
use serde_json::Value;

const ORACLE_TEXT: &str = include_str!("fixtures/freetiles/freetiles_size_step_oracle.json");

/// The oracle's SHA-256, as the generator wrote it (see the fixture README).
const ORACLE_SHA256: &str = "8dd1c85045c3231f45209f12d059651cef32d44d9fed652b46ba4670afb51c37";

/// The oracle's size in bytes.
const ORACLE_BYTES: usize = 2_220_735;

/// The upstream commit the oracle was generated from.
const UPSTREAM_COMMIT: &str = "0d395209d6a59a98c64019ab0fbe92d147602f83";

/// Shares of an area: the issue's `1e-4` acceptance tolerance.
const SHARE_TOL: f64 = 1e-4;

// ---------------------------------------------------------------------------
// A self-contained SHA-256, so the fixture's provenance is checked without a
// new crate (FIPS 180-4; the same ~60 lines `freetiles_oracle.rs` uses).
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
// Reading the oracle's JSON.
// ---------------------------------------------------------------------------

fn ids_of(value: &Value) -> Vec<String> {
    value
        .as_array()
        .expect("a list")
        .iter()
        .map(|id| id.as_str().expect("an id").to_owned())
        .collect()
}

fn shapes_of(value: &Value) -> BTreeMap<String, f64> {
    value
        .as_object()
        .expect("a shapes map")
        .iter()
        .map(|(id, shape)| (id.clone(), shape.as_f64().expect("a shape")))
        .collect()
}

fn sizes_of(value: &Value) -> BTreeMap<String, i64> {
    value
        .as_object()
        .map(|map| {
            map.iter()
                .map(|(id, size)| (id.clone(), size.as_i64().expect("a size")))
                .collect()
        })
        .unwrap_or_default()
}

fn area_of(value: &Value) -> (u32, u32) {
    let edges = value.as_array().expect("an area");
    assert_eq!(edges.len(), 2, "an area is two numbers");
    (
        edges[0].as_u64().expect("a width") as u32,
        edges[1].as_u64().expect("a height") as u32,
    )
}

fn expected_boxes(value: &Value) -> Vec<(String, [f64; 4])> {
    value
        .as_array()
        .expect("a box list")
        .iter()
        .map(|entry| {
            let pair = entry.as_array().expect("a box entry");
            assert_eq!(pair.len(), 2, "a box entry is an id and its edges");
            let id = pair[0].as_str().expect("an id").to_owned();
            let edges = pair[1].as_array().expect("four edges");
            assert_eq!(edges.len(), 4, "four edges");
            let mut out = [0.0; 4];
            for (at, edge) in edges.iter().enumerate() {
                out[at] = edge.as_f64().expect("an edge");
            }
            (id, out)
        })
        .collect()
}

fn fitter_of(case: &Value, sizes: &BTreeMap<String, i64>) -> ShapesFitter {
    let (width, height) = area_of(&case["area"]);
    let mut fitter = ShapesFitter::new(
        &ids_of(&case["ids"]),
        &shapes_of(&case["shapes"]),
        f64::from(width),
        f64::from(height),
        case["crop"].as_i64().expect("a crop"),
        case["is_reordered"].as_bool().expect("a reorder flag"),
        sizes,
    );
    fitter.fit();
    fitter
}

/// The worst box error yet, and which case it was in.
#[derive(Default)]
struct Worst {
    error: f64,
    label: String,
}

impl Worst {
    fn check(&mut self, label: &str, actual: &[(String, Box)], want: &[(String, [f64; 4])]) {
        let actual_ids: Vec<&str> = actual.iter().map(|(id, _)| id.as_str()).collect();
        let want_ids: Vec<&str> = want.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(
            actual_ids, want_ids,
            "{label}: the boxes are in another order"
        );
        for ((_, box_), (_, edges)) in actual.iter().zip(want.iter()) {
            let got = [box_.left, box_.top, box_.right, box_.bottom];
            for at in 0..4 {
                let error = (got[at] - edges[at]).abs();
                if error > self.error {
                    self.error = error;
                    self.label = format!("{label} edge {at}");
                }
                assert!(
                    error <= SHARE_TOL,
                    "{label}: edge {at} is {got:?}, want {edges:?}"
                );
            }
        }
    }
}

fn oracle() -> Value {
    serde_json::from_str(ORACLE_TEXT).expect("the oracle is JSON")
}

#[test]
fn the_oracle_is_the_verified_fixture() {
    assert_eq!(ORACLE_TEXT.len(), ORACLE_BYTES, "the fixture is its own size");
    assert_eq!(sha256_hex(ORACLE_TEXT.as_bytes()), ORACLE_SHA256);

    let value = oracle();
    assert_eq!(value["provenance"]["commit"], UPSTREAM_COMMIT);
    assert_eq!(value["provenance"]["repo"], "vzhd1701/gridplayer");

    let constants = &value["provenance"]["constants"];
    assert_eq!(constants["SIZE_WORTH"].as_f64(), Some(SIZE_WORTH));
    assert_eq!(constants["MAX_SIZE_STEPS"].as_i64(), Some(MAX_SIZE_STEPS));
    assert_eq!(
        constants["SIZE_STEP_GAIN"].as_f64(),
        Some(SIZE_STEP_GAIN)
    );
    assert_eq!(constants["SHAPES_STEPS"]["bigger"].as_i64(), Some(1));
    assert_eq!(constants["SHAPES_STEPS"]["smaller"].as_i64(), Some(-1));

    let buckets = &value["buckets"];
    assert_eq!(buckets["shapes_boxes_cases"].as_array().unwrap().len(), 100);
    assert_eq!(buckets["size_step_cases"].as_array().unwrap().len(), 750);
    assert_eq!(
        buckets["sequence_size_step_cases"]
            .as_array()
            .unwrap()
            .len(),
        80
    );
    assert_eq!(all_steps(&value).len(), 480);

    let non_vacuity = &value["non_vacuity"];
    assert_eq!(non_vacuity["shapes_boxes_cases"], 100);
    assert_eq!(non_vacuity["boxes_differ_from_baseline_nonempty_sizes"], 62);
    assert_eq!(non_vacuity["size_step_cases"], 750);
    assert_eq!(non_vacuity["size_step_non_null_results"], 266);
    assert_eq!(non_vacuity["size_step_null_results"], 484);
    assert_eq!(non_vacuity["size_step_nonlinear_vs_naive_linear"], 223);
    assert_eq!(non_vacuity["size_step_at_max_step_cap"], 17);
    assert_eq!(non_vacuity["sequence_size_step_cases"], 80);
    assert_eq!(non_vacuity["sequence_steps_total"], 480);
}

fn all_steps(value: &Value) -> Vec<Value> {
    value["buckets"]["sequence_size_step_cases"]
        .as_array()
        .expect("the sequences")
        .iter()
        .flat_map(|case| case["steps"].as_array().expect("steps").clone())
        .collect()
}

/// 100 fits: the boxes, lines and sizes, and the proof that `sizes` really
/// moves them (62 cases differ from the empty-sizes baseline).
#[test]
fn shapes_boxes_replay_the_oracle_and_sizes_really_move_the_geometry() {
    let value = oracle();
    let cases = value["buckets"]["shapes_boxes_cases"]
        .as_array()
        .expect("the boxes cases");
    assert_eq!(cases.len(), 100);

    let mut worst = Worst::default();
    let mut differ = 0usize;
    for case in cases {
        let label = case["label"].as_str().expect("a label");
        let sizes = sizes_of(&case["sizes_input"]);
        let fitter = fitter_of(case, &sizes);

        worst.check(label, &fitter.boxes(), &expected_boxes(&case["expected_boxes"]));
        let (lengths, is_columns) = fitter.lines();
        let want_lengths: Vec<usize> = case["expected_lines_lengths"]
            .as_array()
            .expect("the lines")
            .iter()
            .map(|length| length.as_u64().expect("a line length") as usize)
            .collect();
        assert_eq!(lengths, want_lengths, "{label}: the lines");
        assert_eq!(
            is_columns,
            case["expected_is_columns"].as_bool().expect("a column flag"),
            "{label}: rows or columns"
        );
        assert_eq!(
            fitter.sized(),
            sizes_of(&case["expected_sized"]),
            "{label}: the sized map"
        );

        // The same fit with no sizes at all: the baseline upstream recorded.
        let baseline = fitter_of(case, &BTreeMap::new());
        worst.check(
            label,
            &baseline.boxes(),
            &expected_boxes(&case["baseline_boxes_empty_sizes"]),
        );

        // Non-vacuity: a case that really has a size step on a video the
        // layout holds, and whose boxes then differ from the baseline, is a
        // case where `sizes` changed the geometry.
        let ids = ids_of(&case["ids"]);
        let has_step = sizes
            .iter()
            .any(|(id, size)| *size != 0 && ids.contains(id));
        let with = fitter.boxes();
        let without = baseline.boxes();
        let order_changed = with.iter().map(|(id, _)| id).ne(without.iter().map(|(id, _)| id));
        let edges_changed = with
            .iter()
            .zip(without.iter())
            .any(|((_, a), (_, b))| {
                (a.left - b.left).abs() > SHARE_TOL
                    || (a.top - b.top).abs() > SHARE_TOL
                    || (a.right - b.right).abs() > SHARE_TOL
                    || (a.bottom - b.bottom).abs() > SHARE_TOL
            });
        if has_step && (order_changed || edges_changed) {
            differ += 1;
        }
    }

    assert_eq!(
        differ, 62,
        "cases whose boxes change with their sizes must be 62 (the oracle's\
         non-vacuity count); worst box error {} in {}",
        worst.error, worst.label
    );
    assert!(worst.error <= SHARE_TOL);
    eprintln!(
        "shapes boxes: 100 cases, 62 with sizes that move the boxes, worst box error {:.3e} ({})",
        worst.error, worst.label
    );
}

/// 750 queries: the size upstream's search answers (or refuses), that the
/// query changes nothing, and the boxes and sizes the step produces.
#[test]
fn size_step_replay_the_oracle_search() {
    let value = oracle();
    let cases = value["buckets"]["size_step_cases"]
        .as_array()
        .expect("the step cases");
    assert_eq!(cases.len(), 750);

    let mut worst = Worst::default();
    let (mut non_null, mut null, mut nonlinear, mut at_cap) = (0usize, 0usize, 0usize, 0usize);
    for case in cases {
        let label = case["label"].as_str().expect("a label");
        let sizes = sizes_of(&case["sizes_input"]);
        let video_id = case["video_id"].as_str().expect("a video id");
        let way = case["way"].as_i64().expect("a way");
        assert!(
            way == 1 || way == -1,
            "{label}: a way is 1 or -1, not {way}"
        );

        let mut fitter = fitter_of(case, &sizes);
        let boxes_before = fitter.boxes();
        let sizes_before = fitter.sizes.clone();

        // Pure query: it answers, and changes neither the sizes nor a box.
        let found = fitter.size_step(video_id, way);
        assert_eq!(
            found,
            case["expected_size"].as_i64(),
            "{label}: the size the search finds"
        );
        assert_eq!(
            found.is_some(),
            case["expected_steppable"].as_bool().expect("a steppable flag"),
            "{label}: available or not"
        );
        assert_eq!(fitter.sizes, sizes_before, "{label}: the query moved a size");
        assert_eq!(
            fitter.boxes(),
            boxes_before,
            "{label}: the query moved a box"
        );
        assert_eq!(
            fitter.sized(),
            sizes_of(&case["expected_sized_before_after_query"]),
            "{label}: the sized map after the query"
        );

        // Then the step itself: upstream `_set_shapes_size`'s rule, applied.
        let applied = fitter.apply_size_step(video_id, way);
        assert_eq!(applied, found, "{label}: applying answers the query's size");
        assert_eq!(
            fitter.sized(),
            sizes_of(&case["expected_sized_after"]),
            "{label}: the sized map after the step"
        );
        worst.check(
            label,
            &fitter.boxes(),
            &expected_boxes(&case["expected_boxes_after"]),
        );

        match found {
            Some(size) => {
                non_null += 1;
                if size != case["naive_linear_step"].as_i64().expect("a linear guess") {
                    nonlinear += 1;
                }
                if size.abs() >= MAX_SIZE_STEPS {
                    at_cap += 1;
                }
            }
            None => null += 1,
        }
    }

    assert_eq!(non_null, 266, "steppable cases");
    assert_eq!(null, 484, "unavailable cases");
    assert_eq!(nonlinear, 223, "cases whose step is not a raw ±1");
    assert_eq!(at_cap, 17, "cases at the eight-step cap");
    assert!(worst.error <= SHARE_TOL);
    eprintln!(
        "size steps: 750 cases, 266 steppable / 484 not, 223 not a raw step, 17 at the cap, \
         worst box error {:.3e} ({})",
        worst.error, worst.label
    );
}

/// 80 sequences, 480 steps: each step queried, applied and refitted exactly as
/// upstream's grid command does it.
///
/// One detail of how this fixture was prepared, mirrored here on purpose: the
/// prepared generator fitted every sequence's **opening** state against one
/// shared shapes map (the shapes of the last `shapes_boxes_cases` entry), and
/// switched to the sequence's own shapes on its first applied step (where it
/// refits). The fixture is byte-identical and is never regenerated, so the
/// replay starts from the same map and switches at the same point — that is
/// exactly what produced these expectations. The 100 `shapes_boxes_cases` and
/// the 750 `size_step_cases` fit with each case's own shapes from the start
/// and pass untouched, so only a sequence's opening state is affected.
#[test]
fn size_step_sequences_replay_the_oracle() {
    let value = oracle();
    let cases = value["buckets"]["sequence_size_step_cases"]
        .as_array()
        .expect("the sequences");
    assert_eq!(cases.len(), 80);

    // The shared shapes map the fixture's opening fits were made against.
    let box_cases = value["buckets"]["shapes_boxes_cases"]
        .as_array()
        .expect("the boxes cases");
    let opening_shapes = shapes_of(&box_cases[box_cases.len() - 1]["shapes"]);

    let mut worst = Worst::default();
    let mut steps_checked = 0usize;
    for case in cases {
        let label = case["label"].as_str().expect("a label");
        let (width, height) = area_of(&case["area"]);
        let crop = case["crop"].as_i64().expect("a crop");
        let is_reordered = case["is_reordered"].as_bool().expect("a reorder flag");
        let ids = ids_of(&case["ids"]);
        let mut fitter = ShapesFitter::new(
            &ids,
            &opening_shapes,
            f64::from(width),
            f64::from(height),
            crop,
            is_reordered,
            &sizes_of(&case["sizes_init"]),
        );
        fitter.fit();

        for step in case["steps"].as_array().expect("steps") {
            let at = format!("{label} step {steps_checked}");
            let video_id = step["video_id"].as_str().expect("a video id");
            let way = step["way"].as_i64().expect("a way");
            match step["step"].as_str().expect("a step name") {
                "bigger" => assert_eq!(way, 1, "{at}: bigger is way 1"),
                "smaller" => assert_eq!(way, -1, "{at}: smaller is way -1"),
                other => panic!("{at}: unknown step {other:?}"),
            }
            assert!(way == 1 || way == -1, "{at}: a way is 1 or -1");

            let found = fitter.size_step(video_id, way);
            assert_eq!(
                found,
                step["expected_new_size"].as_i64(),
                "{at}: the size the search finds"
            );
            assert_eq!(
                found.is_some(),
                step["expected_steppable"]
                    .as_bool()
                    .expect("a steppable flag"),
                "{at}: available or not"
            );

            if let Some(size) = found {
                // Upstream `grid.py`'s `_set_shapes_size`, then the refit the
                // grid emits: the sized map with the video's own step set.
                let mut sizes = fitter.sized();
                sizes.remove(video_id);
                if size != 0 {
                    sizes.insert(video_id.to_owned(), size);
                }
                fitter.sizes = sizes;
                fitter.shapes = shapes_of(&case["shapes"]);
                fitter.fit();
            }
            assert_eq!(
                fitter.sizes,
                sizes_of(&step["expected_raw_sizes_map"]),
                "{at}: the raw sizes map"
            );
            assert_eq!(
                fitter.sized(),
                sizes_of(&step["expected_sized"]),
                "{at}: the sized map"
            );
            worst.check(
                &at,
                &fitter.boxes(),
                &expected_boxes(&step["expected_boxes"]),
            );
            steps_checked += 1;
        }
    }

    assert_eq!(
        value["non_vacuity"]["sequence_steps_total"]
            .as_u64()
            .expect("the declared total") as usize,
        steps_checked,
        "every step was replayed"
    );
    assert_eq!(steps_checked, 480, "80 sequences of six steps");
    assert!(worst.error <= SHARE_TOL);
    eprintln!(
        "size step sequences: 80 sequences / 480 steps, worst box error {:.3e} ({})",
        worst.error, worst.label
    );
}
