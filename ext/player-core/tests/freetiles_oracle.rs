//! Free Tiles, Mosaic and Fit Shapes against the upstream golden oracle
//! (P3.1, issue #25).
//!
//! `tests/fixtures/freetiles/freetiles_mosaic_oracle.json` is upstream
//! GridPlayer at commit `0d39520`, run as pure Python by the prepared
//! generator (see the README beside it). It is **not** hand-written and it is
//! **not** regenerated here: this file asserts its SHA-256 first, then replays
//! every case against the port.
//!
//! Counts (each asserted, never sliced):
//!
//! | bucket | cases |
//! |---|---|
//! | `basic_placement_cases` | 28 |
//! | `empty_add_leftover_cases` | 2 |
//! | `add_into_existing_cases` | 48 |
//! | `resize_and_fill_cases` | 2 |
//! | `lock_stack_cases` | 2 |
//! | `tile_drag_cases` | 312 |
//! | `open_pieces_cases` | 8 |
//! | `given_rect_cases` | 3 |
//! | `arrange_around_cases` | 48 |
//! | `arrange_giving_cases` | 64 |
//! | `mosaic_drag_cases` | 96 |
//! | `fit_shapes_cases` | 118 (108 `justified_boxes` + 10 `best_splits`) |
//! | `op_sequence_cases` | 144 sequences, 1,656 steps |
//!
//! Tolerances, and why: a box is a share of the area, and shares are compared
//! to `1e-4` (issue #25's acceptance tolerance); a rect, a guide's position
//! and everything else in page pixels is compared to `1e-4` of a pixel, far
//! below anything a screen can show. Every failure prints the worst error
//! seen, and each bucket prints its own, so the report can cite them.

use std::collections::BTreeMap;

use player_core::freetiles::arrange::{arrange_around, arrange_giving, given_rect, open_pieces};
use player_core::freetiles::engine::mosaic_drag_tiles;
use player_core::freetiles::fit_shapes::justified_boxes as justified_boxes_f;
use player_core::freetiles::free_tiles::read_in_rows;
use player_core::freetiles::free_tiles::FreeTiles;
use player_core::freetiles::tile_drag::TileDrag;
use player_core::freetiles::types::{Rect, handle_named};
use player_core::layout::boxes::Box;
use player_core::layout::justified::{best_splits, Split};
use player_core::playlist::enums::{TileResize, TileSnap};
use serde_json::Value;

const ORACLE_TEXT: &str = include_str!("fixtures/freetiles/freetiles_mosaic_oracle.json");

/// The oracle's SHA-256, as the generator wrote it (see the fixture README).
const ORACLE_SHA256: &str = "2226126bd671c714faa1228c771d65cc37b1829091ecca30f4f62beae7bfef06";

/// The oracle's size in bytes.
const ORACLE_BYTES: usize = 1_478_566;

/// Shares of an area: the issue's `1e-4` acceptance tolerance.
const SHARE_TOL: f64 = 1e-4;

/// Page pixels: a tenth of a thousandth of a pixel.
const PIXEL_TOL: f64 = 1e-4;

/// What default page shape the cases assume (upstream `DEFAULT_SHAPE`).
const DEFAULT_SHAPE: f64 = 16.0 / 9.0;

// ---------------------------------------------------------------------------
// A self-contained SHA-256, so the fixture's provenance is checked without a
// new crate (FIPS 180-4; ~60 lines).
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

fn cases<'a>(oracle: &'a Value, key: &str) -> &'a Vec<Value> {
    oracle
        .get(key)
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("{key} is a list"))
}

fn edges(value: &Value, what: &str) -> [f64; 4] {
    let list = value
        .as_array()
        .unwrap_or_else(|| panic!("{what}: four edges"));
    assert_eq!(list.len(), 4, "{what}: four edges");
    [
        list[0].as_f64().expect("edge 0"),
        list[1].as_f64().expect("edge 1"),
        list[2].as_f64().expect("edge 2"),
        list[3].as_f64().expect("edge 3"),
    ]
}

fn rect_of(value: &Value, what: &str) -> Rect {
    Rect::from_array(edges(value, what))
}

fn box_of(value: &Value, what: &str) -> Box {
    let e = edges(value, what);
    Box::new(e[0], e[1], e[2], e[3])
}

/// A box's four edges, for the comparisons.
fn box_edges(b: Box) -> [f64; 4] {
    [b.left, b.top, b.right, b.bottom]
}

fn ids_of(value: &Value, what: &str) -> Vec<String> {
    value
        .as_array()
        .unwrap_or_else(|| panic!("{what}: a list of ids"))
        .iter()
        .map(|item| item.as_str().expect("an id").to_owned())
        .collect()
}

fn number(value: &Value, key: &str) -> f64 {
    value
        .get(key)
        .and_then(Value::as_f64)
        .unwrap_or_else(|| panic!("{key}: a number"))
}

/// An object of `id → Box`, in the file's (sorted) key order.
fn boxes_of(value: &Value, what: &str) -> Vec<(String, Box)> {
    value
        .as_object()
        .unwrap_or_else(|| panic!("{what}: an object of boxes"))
        .iter()
        .map(|(id, b)| (id.clone(), box_of(b, what)))
        .collect()
}

/// An object of `id → Rect`, in the file's (sorted) key order.
fn rect_map_of(value: &Value, what: &str) -> Vec<(String, Rect)> {
    value
        .as_object()
        .unwrap_or_else(|| panic!("{what}: an object of rects"))
        .iter()
        .map(|(id, r)| (id.clone(), rect_of(r, what)))
        .collect()
}

fn shapes_of(value: &Value, what: &str) -> BTreeMap<String, f64> {
    value
        .as_object()
        .unwrap_or_else(|| panic!("{what}: an object of shapes"))
        .iter()
        .map(|(id, shape)| {
            (
                id.clone(),
                shape.as_f64().unwrap_or_else(|| panic!("{what}: a shape")),
            )
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Comparing.
// ---------------------------------------------------------------------------

/// The worst error a bucket saw, so the report can cite it.
#[derive(Debug, Default)]
struct Worst {
    share: f64,
    pixel: f64,
    what: String,
}

impl Worst {
    fn share(&mut self, got: f64, want: f64, what: &str) {
        let error = (got - want).abs();
        if error > self.share {
            self.share = error;
            self.what = format!("share {what}");
        }
        assert!(
            error <= SHARE_TOL,
            "{what}: share {got} vs {want} (error {error}, tolerance {SHARE_TOL})"
        );
    }

    fn pixel(&mut self, got: f64, want: f64, what: &str) {
        let error = (got - want).abs();
        if error > self.pixel {
            self.pixel = error;
            self.what = format!("pixel {what}");
        }
        assert!(
            error <= PIXEL_TOL,
            "{what}: {got} vs {want} (error {error}, tolerance {PIXEL_TOL})"
        );
    }

    fn report(&self, bucket: &str, count: usize) {
        eprintln!(
            "{bucket}: {count} cases; worst share error {:.3e}, worst pixel error {:.3e} ({})",
            self.share, self.pixel, self.what
        );
    }
}

fn check_box(worst: &mut Worst, what: &str, got: Box, want: [f64; 4]) {
    worst.share(got.left, want[0], &format!("{what}.left"));
    worst.share(got.top, want[1], &format!("{what}.top"));
    worst.share(got.right, want[2], &format!("{what}.right"));
    worst.share(got.bottom, want[3], &format!("{what}.bottom"));
}

fn check_rect(worst: &mut Worst, what: &str, got: Rect, want: [f64; 4]) {
    worst.pixel(got.left, want[0], &format!("{what}.left"));
    worst.pixel(got.top, want[1], &format!("{what}.top"));
    worst.pixel(got.right, want[2], &format!("{what}.right"));
    worst.pixel(got.bottom, want[3], &format!("{what}.bottom"));
}

/// A `FreeTiles` with the given tiles, on a page of this shape and height.
fn free_tiles(
    tiles: Vec<(String, Box)>,
    page_shape: f64,
    page_height: Option<f64>,
    resize: TileResize,
    locked: Vec<String>,
) -> FreeTiles {
    FreeTiles::new(tiles, page_shape, locked, page_height, resize, false)
}

fn resize_of(value: &Value) -> TileResize {
    value
        .get("resize")
        .and_then(Value::as_str)
        .and_then(TileResize::parse)
        .unwrap_or(TileResize::Fit)
}

fn assert_ids(what: &str, got: &[String], want: &[String]) {
    assert_eq!(got, want, "{what}: {got:?} vs {want:?}");
}

// ---------------------------------------------------------------------------
// The fixture itself.
// ---------------------------------------------------------------------------

#[test]
fn the_oracle_is_the_verified_fixture() {
    assert_eq!(ORACLE_TEXT.len(), ORACLE_BYTES, "the oracle's size");
    assert_eq!(
        sha256_hex(ORACLE_TEXT.as_bytes()),
        ORACLE_SHA256,
        "the oracle's SHA-256"
    );

    let oracle = oracle();
    assert_eq!(
        oracle.get("upstream_commit").and_then(Value::as_str),
        Some("0d395209d6a59a98c64019ab0fbe92d147602f83")
    );
    assert_eq!(oracle.get("total_op_sequence_count").and_then(Value::as_u64), Some(144));

    let counts = oracle.get("counts").expect("counts");
    let expected: [(&str, u64); 14] = [
        ("add_into_existing_cases", 48),
        ("arrange_around_cases", 48),
        ("arrange_giving_cases", 64),
        ("basic_placement_cases", 28),
        ("empty_add_leftover_cases", 2),
        ("fit_shapes_cases", 118),
        ("given_rect_cases", 3),
        ("lock_stack_cases", 2),
        ("mosaic_drag_cases", 96),
        ("op_sequence_cases", 144),
        ("op_sequence_step_count", 1656),
        ("open_pieces_cases", 8),
        ("resize_and_fill_cases", 2),
        ("tile_drag_cases", 312),
    ];
    for (key, want) in expected {
        assert_eq!(
            counts.get(key).and_then(Value::as_u64),
            Some(want),
            "counts.{key}"
        );
    }
    // Every bucket really has that many entries in the file.
    for (key, want) in expected {
        if key == "op_sequence_step_count" {
            continue;
        }
        assert_eq!(cases(&oracle, key).len() as u64, want, "{key} entries");
    }
}

#[test]
fn the_constants_and_enums_are_upstreams() {
    let oracle = oracle();
    let constants = oracle.get("constants").expect("constants");

    assert_eq!(constants["MIN_CELL"].as_f64(), Some(48.0));
    assert_eq!(constants["SNAP_REACH"].as_f64(), Some(8.0));
    assert_eq!(constants["LINE_REACH"].as_f64(), Some(4.0));
    assert_eq!(constants["ROOM_SHARE"].as_f64(), Some(0.5));
    assert_eq!(
        player_core::freetiles::types::ROOM_SHARE,
        constants["ROOM_SHARE"].as_f64().unwrap()
    );
    let shrinks: Vec<f64> = constants["HOME_SHRINKS"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    assert_eq!(
        player_core::freetiles::types::HOME_SHRINKS.to_vec(),
        shrinks
    );
    assert_eq!(constants["DEFAULT_SHAPE"].as_f64(), Some(DEFAULT_SHAPE));
    assert_eq!(
        player_core::layout::flow::DEFAULT_SHAPE,
        constants["DEFAULT_SHAPE"].as_f64().unwrap()
    );

    let anchors: Vec<(f64, f64)> = constants["_ANCHORS"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pair| {
            let pair = pair.as_array().unwrap();
            (pair[0].as_f64().unwrap(), pair[1].as_f64().unwrap())
        })
        .collect();
    assert_eq!(player_core::freetiles::types::ANCHORS.to_vec(), anchors);
    assert_eq!(constants["_HAIR"].as_f64(), Some(1e-6));
    assert_eq!(constants["_NEAR"].as_f64(), Some(0.5));
    assert_eq!(constants["_NEAR_SHARE"].as_f64(), Some(5e-4));
    assert_eq!(constants["_SHAPE_NEAR"].as_f64(), Some(0.01));
    assert_eq!(constants["_STEPS"].as_u64(), Some(16));

    let move_handle = oracle.get("MOVE").unwrap();
    assert_eq!(
        [move_handle[0].as_i64().unwrap(), move_handle[1].as_i64().unwrap()],
        [0, 0]
    );

    let enums = oracle.get("enums").expect("enums");
    for name in ["TileResize", "TileSnap", "TileOverlap", "TilePull"] {
        let table = enums.get(name).and_then(Value::as_object).expect(name);
        let mut values: Vec<(String, String)> = table
            .iter()
            .map(|(key, value)| (key.clone(), value.as_str().expect("a value").to_owned()))
            .collect();
        values.sort();
        let mut ours: Vec<(String, String)> = match name {
            "TileResize" => TileResize::ALL
                .iter()
                .map(|e| (format!("{e:?}").to_uppercase(), e.as_str().to_owned()))
                .collect(),
            "TileSnap" => TileSnap::ALL
                .iter()
                .map(|e| (snake_upper(&format!("{e:?}")), e.as_str().to_owned()))
                .collect(),
            "TileOverlap" => player_core::playlist::enums::TileOverlap::ALL
                .iter()
                .map(|e| (format!("{e:?}").to_uppercase(), e.as_str().to_owned()))
                .collect(),
            _ => player_core::playlist::enums::TilePull::ALL
                .iter()
                .map(|e| (format!("{e:?}").to_uppercase(), e.as_str().to_owned()))
                .collect(),
        };
        ours.sort();
        assert_eq!(values, ours, "{name}");
    }
}

/// `TileEdges` → `TILE_EDGES`, for matching the oracle's enum names.
fn snake_upper(name: &str) -> String {
    let mut out = String::new();
    for (at, letter) in name.chars().enumerate() {
        if letter.is_uppercase() && at != 0 {
            out.push('_');
        }
        out.extend(letter.to_uppercase());
    }
    out
}

// ---------------------------------------------------------------------------
// The simple buckets.
// ---------------------------------------------------------------------------

#[test]
fn basic_placement_cases() {
    let oracle = oracle();
    let list = cases(&oracle, "basic_placement_cases");
    assert_eq!(list.len(), 28);
    let mut worst = Worst::default();

    for (at, case) in list.iter().enumerate() {
        let tiles = boxes_of(&case["init_tiles"], "init_tiles");
        let width = number(case, "width");
        let height = number(case, "height");
        let free = free_tiles(
            tiles.clone(),
            DEFAULT_SHAPE,
            Some(height),
            resize_of(case),
            Vec::new(),
        );

        let rects = free.rects(width, height);
        let want = rect_map_of(&case["rects"], "rects");
        assert_eq!(rects.len(), want.len(), "case {at}: rects");
        for (id, rect) in &rects {
            let (_, want_rect) = want
                .iter()
                .find(|(want_id, _)| want_id == id)
                .unwrap_or_else(|| panic!("case {at}: no rect for {id}"));
            check_rect(&mut worst, &format!("case{at}.{id}"), *rect, want_rect.to_array());
        }

        let z_order: Vec<String> = free.tiles.iter().map(|(id, _)| id.clone()).collect();
        assert_ids(&format!("case {at}: z_order"), &z_order, &ids_of(&case["z_order_ids"], "z"));
        assert_ids(&format!("case {at}: read_order"), &free.order(), &ids_of(&case["read_order"], "o"));

        let read = read_in_rows(&rects, false);
        assert_ids(
            &format!("case {at}: read_in_rows"),
            &read,
            &ids_of(&case["read_in_rows"], "r"),
        );

        let boxes = free.boxes(width, height);
        let want_boxes = case["boxes"].as_array().unwrap();
        assert_eq!(boxes.len(), want_boxes.len(), "case {at}: boxes");
        for (entry, (id, got)) in want_boxes.iter().zip(boxes.iter()) {
            assert_eq!(entry[0].as_str(), Some(id.as_str()), "case {at}: box id");
            check_box(&mut worst, &format!("case{at}.{id}"), *got, edges(&entry[1], "box"));
        }

        let want_size = case["displayed_size"].as_array().unwrap();
        assert_eq!(
            [
                free.displayed_size().0 as u64,
                free.displayed_size().1 as u64
            ],
            [
                want_size[0].as_u64().unwrap(),
                want_size[1].as_u64().unwrap()
            ],
            "case {at}: displayed_size"
        );
    }
    worst.report("basic_placement_cases", list.len());
}

#[test]
fn empty_add_leftover_cases() {
    let oracle = oracle();
    let list = cases(&oracle, "empty_add_leftover_cases");
    assert_eq!(list.len(), 2);
    for case in list {
        let mut free = free_tiles(Vec::new(), DEFAULT_SHAPE, None, resize_of(case), Vec::new());
        let requested = ids_of(&case["requested_ids"], "requested");
        let leftover = free.add(&requested);
        assert_ids("leftover", &leftover, &ids_of(&case["leftover_ids"], "leftover"));
        assert!(free.tiles.is_empty(), "the page is still empty");
    }
}

#[test]
fn add_into_existing_cases() {
    let oracle = oracle();
    let list = cases(&oracle, "add_into_existing_cases");
    assert_eq!(list.len(), 48);
    let mut worst = Worst::default();
    let mut with_added = 0;
    let mut with_leftover = 0;

    for (at, case) in list.iter().enumerate() {
        let mut free = free_tiles(
            boxes_of(&case["start_tiles_boxes"], "start"),
            DEFAULT_SHAPE,
            Some(720.0),
            resize_of(case),
            Vec::new(),
        );
        if at % 3 == 2 {
            // The generator leaves more room first, at 45% of the tiles.
            let smaller: Vec<(String, Box)> = free
                .tiles
                .clone()
                .into_iter()
                .map(|(id, b)| {
                    (
                        id,
                        Box::new(b.left * 0.45, b.top * 0.45, b.right * 0.45, b.bottom * 0.45),
                    )
                })
                .collect();
            free.arrange(&smaller);
        }
        let requested = ids_of(&case["requested_new_ids"], "requested");
        let leftover = free.add(&requested);
        if !leftover.is_empty() {
            with_leftover += 1;
        }
        assert_ids(
            &format!("case {at}: leftover"),
            &leftover,
            &ids_of(&case["leftover_ids"], "leftover"),
        );
        let added: Vec<String> = requested
            .iter()
            .filter(|id| free.contains(id))
            .cloned()
            .collect();
        if !added.is_empty() {
            with_added += 1;
        }
        assert_ids(&format!("case {at}: added"), &added, &ids_of(&case["added_ids"], "added"));

        let want = rect_map_of(&case["tiles_after_boxes"], "after");
        assert_eq!(free.tiles.len(), want.len(), "case {at}: tiles after");
        for (id, want_rect) in want {
            let got = free.box_of(&id).unwrap_or_else(|| panic!("case {at}: no {id}"));
            check_box(&mut worst, &format!("case{at}.{id}"), got, want_rect.to_array());
        }
        assert_ids(
            &format!("case {at}: read order after"),
            &free.order(),
            &ids_of(&case["read_order_after"], "after"),
        );
    }
    assert!(with_added > 0, "some videos were really placed");
    assert!(with_leftover > 0, "some videos were really left over");
    worst.report("add_into_existing_cases", list.len());
}

#[test]
fn resize_and_fill_cases() {
    let oracle = oracle();
    let list = cases(&oracle, "resize_and_fill_cases");
    assert_eq!(list.len(), 2);
    let mut worst = Worst::default();

    for (at, case) in list.iter().enumerate() {
        let before = rect_map_of(&case["before_rects_1280_720"], "before");
        let tiles: Vec<(String, Box)> = before
            .iter()
            .map(|(id, rect)| (id.clone(), rect.as_box(1280.0, 720.0)))
            .collect();
        let mut free = free_tiles(tiles, DEFAULT_SHAPE, None, resize_of(case), Vec::new());

        // `before = rects(1280, 720)` (already given), then the resize.
        free.set_resize(resize_of(case), 1600.0, 900.0);
        free.resized_to(1600.0, 900.0);

        let boxes = free.boxes(1600.0, 900.0);
        let want_boxes = case["boxes_1600_900_after_set_resize_resized_to"]
            .as_array()
            .unwrap();
        assert_eq!(boxes.len(), want_boxes.len(), "case {at}: boxes");
        for (entry, (id, got)) in want_boxes.iter().zip(boxes.iter()) {
            assert_eq!(entry[0].as_str(), Some(id.as_str()), "case {at}: box id");
            check_box(&mut worst, &format!("case{at}.{id}"), *got, edges(&entry[1], "box"));
        }

        let filled = free.filled(1600.0, 900.0);
        let filled_rects = filled.rects(1600.0, 900.0);
        let want_filled = rect_map_of(&case["filled_1600_900_rects"], "filled");
        assert_eq!(filled_rects.len(), want_filled.len(), "case {at}: filled");
        for (id, rect) in &filled_rects {
            let (_, want_rect) = want_filled.iter().find(|(want_id, _)| want_id == id).unwrap();
            check_rect(&mut worst, &format!("case{at}.filled.{id}"), *rect, want_rect.to_array());
        }

        let want_size = case["displayed_size_1600_900"].as_array().unwrap();
        assert_eq!(
            [filled.displayed_size().0 as u64, filled.displayed_size().1 as u64],
            [want_size[0].as_u64().unwrap(), want_size[1].as_u64().unwrap()],
            "case {at}: displayed_size"
        );
    }
    worst.report("resize_and_fill_cases", list.len());
}

#[test]
fn lock_stack_cases() {
    let oracle = oracle();
    let list = cases(&oracle, "lock_stack_cases");
    assert_eq!(list.len(), 2);
    let mut worst = Worst::default();

    for (at, case) in list.iter().enumerate() {
        let before = rect_map_of(&case["before_rects"], "before");
        let tiles: Vec<(String, Box)> = before
            .iter()
            .map(|(id, rect)| (id.clone(), rect.as_box(1280.0, 720.0)))
            .collect();
        let mut free = free_tiles(
            tiles,
            DEFAULT_SHAPE,
            None,
            TileResize::Fit,
            ids_of(&case["locked_ids"], "locked"),
        );

        free.set_rect("a", Rect::new(300.0, 40.0, 900.0, 340.0), 1280.0, 720.0);
        let want = rect_map_of(&case["after_set_rect_rects"], "after");
        for (id, rect) in free.rects(1280.0, 720.0) {
            let (_, want_rect) = want.iter().find(|(want_id, _)| want_id == &id).unwrap();
            check_rect(&mut worst, &format!("case{at}.{id}"), rect, want_rect.to_array());
        }
        assert!(
            case["set_rect_a_to_(300,40,900,340)_returned"].is_null(),
            "set_rect returns nothing"
        );

        free.stack("a", true);
        assert_ids(
            &format!("case {at}: order after stack"),
            &free.order(),
            &ids_of(&case["order_after_stack_a_front"], "order"),
        );
        let keys: Vec<String> = free.boxes(1280.0, 720.0).into_iter().map(|(id, _)| id).collect();
        assert_ids(
            &format!("case {at}: boxes keys"),
            &keys,
            &ids_of(&case["boxes_keys_after_stack"], "keys"),
        );
    }
    worst.report("lock_stack_cases", list.len());
}

#[test]
fn open_pieces_cases() {
    let oracle = oracle();
    let list = cases(&oracle, "open_pieces_cases");
    assert_eq!(list.len(), 8);
    let mut worst = Worst::default();

    for (at, case) in list.iter().enumerate() {
        let area = rect_of(&case["area"], "area");
        let walls: Vec<Rect> = case["walls"]
            .as_array()
            .unwrap()
            .iter()
            .map(|wall| rect_of(wall, "wall"))
            .collect();
        let is_down = case["is_down"].as_bool().unwrap();
        let pieces = open_pieces(area, &walls, is_down);

        let want = case["pieces"].as_array().unwrap();
        assert_eq!(pieces.len(), want.len(), "case {at}: pieces");
        for (got, want_rect) in pieces.iter().zip(want.iter()) {
            check_rect(&mut worst, &format!("case{at}"), *got, edges(want_rect, "piece"));
        }
    }
    worst.report("open_pieces_cases", list.len());
}

#[test]
fn given_rect_cases() {
    let oracle = oracle();
    let list = cases(&oracle, "given_rect_cases");
    assert_eq!(list.len(), 3);
    let mut worst = Worst::default();
    for (at, case) in list.iter().enumerate() {
        let rect = rect_of(&case["rect"], "rect");
        let out = given_rect(
            rect,
            number(case, "scale"),
            number(case, "width"),
            number(case, "height"),
        );
        check_rect(&mut worst, &format!("case{at}"), out, edges(&case["out"], "out"));
    }
    worst.report("given_rect_cases", list.len());
}

// ---------------------------------------------------------------------------
// Drags.
// ---------------------------------------------------------------------------

fn check_guides(worst: &mut Worst, what: &str, got: &[player_core::freetiles::types::Guide], want: &Value) {
    let want = want.as_array().expect("guides");
    assert_eq!(got.len(), want.len(), "{what}: guide count");
    for (at, (guide, want)) in got.iter().zip(want.iter()).enumerate() {
        assert_eq!(
            guide.is_column,
            want["is_column"].as_bool().unwrap(),
            "{what}: guide {at} is_column"
        );
        worst.pixel(guide.position, number(want, "position"), &format!("{what}.g{at}.position"));
        worst.pixel(guide.start, number(want, "start"), &format!("{what}.g{at}.start"));
        worst.pixel(guide.end, number(want, "end"), &format!("{what}.g{at}.end"));
        assert_eq!(
            guide.kind.as_str(),
            want["kind"].as_str().unwrap(),
            "{what}: guide {at} kind"
        );
        let points: Vec<f64> = want["points"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p.as_f64().unwrap())
            .collect();
        assert_eq!(guide.points.len(), points.len(), "{what}: guide {at} points");
        for (got, want) in guide.points.iter().zip(points.iter()) {
            worst.pixel(*got, *want, &format!("{what}.g{at}.point"));
        }
    }
}

#[test]
fn tile_drag_cases() {
    let oracle = oracle();
    let list = cases(&oracle, "tile_drag_cases");
    assert_eq!(list.len(), 312);
    let mut worst = Worst::default();
    let snaps = TileSnap::ALL.to_vec();

    for (at, case) in list.iter().enumerate() {
        let tiles = boxes_of(&case["start_tiles_boxes"], "start");
        let free = free_tiles(tiles, DEFAULT_SHAPE, Some(720.0), TileResize::Fit, Vec::new());
        let handle = handle_named(case["handle_name"].as_str().unwrap()).expect("a handle");
        let start = case["start_pointer"].as_array().unwrap();
        let start_pointer = (start[0].as_f64().unwrap(), start[1].as_f64().unwrap());
        let pointer = case["pointer"].as_array().unwrap();
        let pointer = (pointer[0].as_f64().unwrap(), pointer[1].as_f64().unwrap());
        let page_width = number(case, "page_width");
        let page_height = number(case, "page_height");

        let mut drag = TileDrag::new(
            &free,
            "b",
            handle,
            page_width,
            page_height,
            start_pointer,
            None,
            &snaps,
            case["is_over"].as_bool().unwrap(),
            case["is_pushing"].as_bool().unwrap(),
        )
        .unwrap_or_else(|| panic!("case {at}: no drag"));

        // Where the tile is when the press lands (no move yet).
        let init = drag.moved(start_pointer, false, true);
        check_rect(&mut worst, &format!("case{at}.init"), init, edges(&case["init_rect_at_press"], "init"));

        let rect = drag.moved(
            pointer,
            case["is_snapping"].as_bool().unwrap(),
            case["keeps_shape"].as_bool().unwrap(),
        );
        check_rect(&mut worst, &format!("case{at}.rect"), rect, edges(&case["rect"], "rect"));

        // The press rect is the tile's own centre: asserted, not assumed.
        let start_rect = free
            .rects(page_width, page_height)
            .into_iter()
            .find(|(id, _)| id == "b")
            .map(|(_, rect)| rect)
            .unwrap();
        worst.pixel(start_pointer.0, start_rect.center_x(), &format!("case{at}.start.cx"));
        worst.pixel(start_pointer.1, start_rect.center_y(), &format!("case{at}.start.cy"));

        let stretched = drag.stretched();
        check_rect(
            &mut worst,
            &format!("case{at}.stretched"),
            stretched,
            edges(&case["stretched_rect"], "stretched"),
        );
        let guides = drag.guides();
        check_guides(&mut worst, &format!("case{at}.guides"), &guides, &case["guides"]);

        // `moved` is a pure query from the press snapshot: a second drag
        // straight to the same pointer lands in the very same place.
        let mut fresh = TileDrag::new(
            &free,
            "b",
            handle,
            page_width,
            page_height,
            start_pointer,
            None,
            &snaps,
            case["is_over"].as_bool().unwrap(),
            case["is_pushing"].as_bool().unwrap(),
        )
        .unwrap();
        let again = fresh.moved(
            pointer,
            case["is_snapping"].as_bool().unwrap(),
            case["keeps_shape"].as_bool().unwrap(),
        );
        check_rect(&mut worst, &format!("case{at}.fresh"), again, rect.to_array());
    }
    worst.report("tile_drag_cases", list.len());
}

#[test]
fn mosaic_drag_cases() {
    let oracle = oracle();
    let list = cases(&oracle, "mosaic_drag_cases");
    assert_eq!(list.len(), 96);
    let mut worst = Worst::default();
    let snaps = TileSnap::ALL.to_vec();

    for (at, case) in list.iter().enumerate() {
        let all_tiles = boxes_of(&case["all_start_tiles_boxes"], "all");
        let locked_ids = ids_of(&case["locked_ids"], "locked");
        let hero = case["video_id"].as_str().unwrap();

        // The filter itself is checked: the sub-tiles a Mosaic drag sees are
        // the hero and the locked tiles, in stacking order, built by our own
        // helper from all the tiles.
        let all = free_tiles(
            all_tiles.clone(),
            DEFAULT_SHAPE,
            Some(720.0),
            TileResize::Fit,
            locked_ids.clone(),
        );
        let filtered = mosaic_drag_tiles(&all, hero, &locked_ids);
        let want_filtered = boxes_of(&case["filtered_sub_tiles_boxes"], "filtered");
        assert_eq!(filtered.tiles.len(), want_filtered.len(), "case {at}: filter size");
        for ((got_id, got), (want_id, want)) in filtered.tiles.iter().zip(want_filtered.iter()) {
            assert_eq!(got_id, want_id, "case {at}: filter order");
            check_box(&mut worst, &format!("case{at}.filter.{want_id}"), *got, box_edges(*want));
        }

        let handle = handle_named(case["handle_name"].as_str().unwrap()).expect("a handle");
        let start = case["start_pointer"].as_array().unwrap();
        let start_pointer = (start[0].as_f64().unwrap(), start[1].as_f64().unwrap());
        let pointer = case["pointer"].as_array().unwrap();
        let pointer = (pointer[0].as_f64().unwrap(), pointer[1].as_f64().unwrap());

        let mut drag = TileDrag::new(
            &filtered,
            hero,
            handle,
            number(case, "page_width"),
            number(case, "page_height"),
            start_pointer,
            Some(number(case, "shape")),
            &snaps,
            true,
            false,
        )
        .unwrap_or_else(|| panic!("case {at}: no drag"));

        let init = drag.moved(start_pointer, false, true);
        check_rect(
            &mut worst,
            &format!("case{at}.init"),
            init,
            edges(&case["init_rect_at_press"], "init"),
        );
        let rect = drag.moved(
            pointer,
            case["is_snapping"].as_bool().unwrap(),
            case["keeps_shape"].as_bool().unwrap(),
        );
        check_rect(&mut worst, &format!("case{at}.moved"), rect, edges(&case["moved_rect"], "moved"));
        let stretched = drag.stretched();
        check_rect(
            &mut worst,
            &format!("case{at}.stretched"),
            stretched,
            edges(&case["stretched_rect"], "stretched"),
        );
        check_guides(&mut worst, &format!("case{at}.guides"), &drag.guides(), &case["guides"]);
    }
    worst.report("mosaic_drag_cases", list.len());
}

// ---------------------------------------------------------------------------
// Fit Shapes.
// ---------------------------------------------------------------------------

#[test]
fn fit_shapes_cases() {
    let oracle = oracle();
    let list = cases(&oracle, "fit_shapes_cases");
    assert_eq!(list.len(), 118);
    let mut worst = Worst::default();
    let mut justified = 0;
    let mut splits = 0;

    for (at, case) in list.iter().enumerate() {
        let kind = case["kind"].as_str().expect("a kind");
        match kind {
            "justified_boxes" => {
                justified += 1;
                let shapes: Vec<f64> = case["shapes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|shape| shape.as_f64().unwrap())
                    .collect();
                let lines: Vec<usize> = case["lines"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|length| length.as_u64().unwrap() as usize)
                    .collect();
                let boxes = justified_boxes_f(
                    &shapes,
                    &lines,
                    case["is_columns"].as_bool().unwrap(),
                    number(case, "width"),
                    number(case, "height"),
                    number(case, "crop"),
                );
                let want = case["out"].as_array().unwrap();
                assert_eq!(boxes.len(), want.len(), "case {at}: box count");
                for (got, want) in boxes.iter().zip(want.iter()) {
                    check_box(&mut worst, &format!("case{at}"), *got, edges(want, "box"));
                }
            }
            "best_splits" => {
                splits += 1;
                let weights: Vec<f64> = case["weights"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|weight| weight.as_f64().unwrap())
                    .collect();
                let worth: Option<Vec<f64>> = case["worth"].as_array().map(|list| {
                    list.iter().map(|value| value.as_f64().unwrap()).collect()
                });
                let found: Vec<Split> = best_splits(&weights, worth.as_deref());
                let want = case["out"].as_array().unwrap();
                assert_eq!(found.len(), want.len(), "case {at}: split count");
                for (split, want) in found.iter().zip(want.iter()) {
                    let lengths: Vec<u64> = split.lengths.iter().map(|l| *l as u64).collect();
                    let want_lengths: Vec<u64> = want[0]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|length| length.as_u64().unwrap())
                        .collect();
                    assert_eq!(lengths, want_lengths, "case {at}: lengths");
                    worst.pixel(split.height, want[1].as_f64().unwrap(), &format!("case{at}.height"));
                    worst.pixel(
                        split.log_heights,
                        want[2].as_f64().unwrap(),
                        &format!("case{at}.log_heights"),
                    );
                }
            }
            other => panic!("case {at}: unknown fit shapes kind {other}"),
        }
    }
    assert_eq!(justified, 108, "justified_boxes cases");
    assert_eq!(splits, 10, "best_splits cases");
    assert_eq!(justified + splits, 118);
    worst.report("fit_shapes_cases", list.len());
}

// ---------------------------------------------------------------------------
// Arrange.
// ---------------------------------------------------------------------------

#[test]
fn arrange_around_cases() {
    let oracle = oracle();
    let list = cases(&oracle, "arrange_around_cases");
    assert_eq!(list.len(), 48);
    let mut worst = Worst::default();

    for (at, case) in list.iter().enumerate() {
        let walls: Vec<Rect> = case["walls"]
            .as_array()
            .unwrap()
            .iter()
            .map(|wall| rect_of(wall, "wall"))
            .collect();
        let ids = ids_of(&case["ids"], "ids");
        let at_rects = rect_map_of(&case["at"], "at");
        let shapes = shapes_of(&case["shapes"], "shapes");
        let found = arrange_around(
            number(case, "width"),
            number(case, "height"),
            &walls,
            &ids,
            &at_rects,
            &shapes,
            case["crop_limit"].as_i64().unwrap(),
            case["is_reordered"].as_bool().unwrap(),
            None,
        );
        let found = found.unwrap_or_else(|| panic!("case {at}: no arrangement"));
        let want = boxes_of(&case["result_boxes"], "result");
        assert_eq!(found.len(), want.len(), "case {at}: boxes");
        for (id, got) in &found {
            let (_, want) = want
                .iter()
                .find(|(want_id, _)| want_id == id)
                .unwrap_or_else(|| panic!("case {at}: no box for {id}"));
            check_box(&mut worst, &format!("case{at}.{id}"), *got, box_edges(*want));
        }
    }
    worst.report("arrange_around_cases", list.len());
}

#[test]
fn arrange_giving_cases() {
    let oracle = oracle();
    let list = cases(&oracle, "arrange_giving_cases");
    assert_eq!(list.len(), 64);
    let mut worst = Worst::default();

    for (at, case) in list.iter().enumerate() {
        let walls = rect_map_of(&case["walls"], "walls");
        let ids = ids_of(&case["ids"], "ids");
        let at_rects = rect_map_of(&case["at"], "at");
        let shapes = shapes_of(&case["shapes"], "shapes");
        let gives: Option<Vec<(String, f64)>> = case["gives"].as_object().map(|map| {
            map.iter()
                .map(|(id, scale)| (id.clone(), scale.as_f64().unwrap()))
                .collect()
        });
        let found = arrange_giving(
            number(case, "width"),
            number(case, "height"),
            &walls,
            &ids,
            &at_rects,
            &shapes,
            case["crop_limit"].as_i64().unwrap(),
            case["is_reordered"].as_bool().unwrap(),
            None,
            gives.as_deref(),
            case["is_kept"].as_bool().unwrap(),
        );
        let (boxes, given, scales) =
            found.unwrap_or_else(|| panic!("case {at}: no arrangement"));

        let want_boxes = boxes_of(&case["boxes_out"], "boxes");
        assert_eq!(boxes.len(), want_boxes.len(), "case {at}: boxes");
        for (id, got) in &boxes {
            let (_, want) = want_boxes
                .iter()
                .find(|(want_id, _)| want_id == id)
                .unwrap_or_else(|| panic!("case {at}: no box for {id}"));
            check_box(&mut worst, &format!("case{at}.{id}"), *got, box_edges(*want));
        }

        let want_given = rect_map_of(&case["given_out"], "given");
        assert_eq!(given.len(), want_given.len(), "case {at}: given");
        for (id, got) in &given {
            let (_, want) = want_given
                .iter()
                .find(|(want_id, _)| want_id == id)
                .unwrap_or_else(|| panic!("case {at}: no given for {id}"));
            check_rect(&mut worst, &format!("case{at}.given.{id}"), *got, want.to_array());
        }

        let want_scales = case["scales_out"].as_object().unwrap();
        assert_eq!(scales.len(), want_scales.len(), "case {at}: scales");
        for (id, scale) in &scales {
            let want = want_scales
                .get(id)
                .and_then(Value::as_f64)
                .unwrap_or_else(|| panic!("case {at}: no scale for {id}"));
            worst.share(*scale, want, &format!("case{at}.scale.{id}"));
        }
    }
    worst.report("arrange_giving_cases", list.len());
}

// ---------------------------------------------------------------------------
// The operation sequences: 144 sequences, 1,656 steps.
// ---------------------------------------------------------------------------

/// What one step of a sequence answers.
enum StepAnswer {
    None,
    Bool(bool),
    Ids(Vec<String>),
    Rect(Option<Rect>),
}

#[test]
fn op_sequence_cases() {
    let oracle = oracle();
    let list = cases(&oracle, "op_sequence_cases");
    assert_eq!(list.len(), 144);
    let mut worst = Worst::default();
    let mut sequences = 0;
    let mut steps_checked = 0;
    let mut ops_seen: Vec<String> = Vec::new();

    for (at, sequence) in list.iter().enumerate() {
        sequences += 1;
        let init = &sequence["init"];
        let page_shape = init["page_shape"].as_f64().unwrap();
        let page_height = init["page_height"].as_f64();
        let mut free = free_tiles(
            boxes_of(&init["tiles_boxes"], "init"),
            page_shape,
            page_height,
            resize_of(init),
            Vec::new(),
        );
        let area = sequence["initial_area"].as_array().unwrap();
        let mut width = area[0].as_f64().unwrap();
        let mut height = area[1].as_f64().unwrap();

        for (step_at, step) in sequence["steps"].as_array().unwrap().iter().enumerate() {
            let op = step["op"].as_str().expect("an op");
            if !ops_seen.iter().any(|seen| seen == op) {
                ops_seen.push(op.to_owned());
            }
            let args = &step["args"];
            let answer = match op {
                "set_rect" => {
                    let id = args["id"].as_str().expect("id");
                    let rect = rect_of(&args["rect"], "rect");
                    let pw = args["pw"].as_f64().expect("pw");
                    let ph = args["ph"].as_f64().expect("ph");
                    free.set_rect(id, rect, pw, ph);
                    StepAnswer::None
                }
                "set_locked" => {
                    free.set_locked(
                        args["id"].as_str().expect("id"),
                        args["is_locked"].as_bool().expect("is_locked"),
                    );
                    StepAnswer::None
                }
                "unlock_all" => {
                    free.unlock_all();
                    StepAnswer::None
                }
                "set_home_here" => {
                    free.set_home_here(args["id"].as_str().expect("id"));
                    StepAnswer::None
                }
                "stack" => {
                    free.stack(
                        args["id"].as_str().expect("id"),
                        args["is_front"].as_bool().expect("is_front"),
                    );
                    StepAnswer::None
                }
                "resized_to" => {
                    width = args["width"].as_f64().expect("width");
                    height = args["height"].as_f64().expect("height");
                    free.resized_to(width, height);
                    StepAnswer::None
                }
                "fill" => {
                    width = args["width"].as_f64().expect("width");
                    height = args["height"].as_f64().expect("height");
                    free.fill(width, height);
                    StepAnswer::None
                }
                "set_resize" => {
                    let resize = args["resize"]
                        .as_str()
                        .and_then(TileResize::parse)
                        .expect("a resize");
                    free.set_resize(
                        resize,
                        args["width"].as_f64().expect("width"),
                        args["height"].as_f64().expect("height"),
                    );
                    StepAnswer::None
                }
                "fit_to_page" => {
                    free.fit_to_page();
                    StepAnswer::None
                }
                "fit_shape" => {
                    free.fit_shape(
                        args["id"].as_str().expect("id"),
                        args["shape"].as_f64().expect("shape"),
                    );
                    StepAnswer::None
                }
                "make_room" => StepAnswer::Bool(free.make_room(args["id"].as_str().expect("id"))),
                "add" => StepAnswer::Ids(free.add(&ids_of(&args["ids"], "ids"))),
                "remove" => {
                    free.remove(args["id"].as_str().expect("id"));
                    StepAnswer::None
                }
                "arrange" => {
                    let boxes: Vec<(String, Box)> = args["boxes"]
                        .as_array()
                        .expect("boxes")
                        .iter()
                        .map(|entry| {
                            (
                                entry[0].as_str().expect("id").to_owned(),
                                box_of(&entry[1], "box"),
                            )
                        })
                        .collect();
                    free.arrange(&boxes);
                    StepAnswer::None
                }
                "replace_id" => {
                    free.replace_id(
                        args["old_id"].as_str().expect("old"),
                        args["new_id"].as_str().expect("new"),
                    );
                    StepAnswer::None
                }
                "room_around" => StepAnswer::Rect(free.room_around(args["id"].as_str().expect("id"))),
                other => panic!("unknown op {other} in sequence {at} step {step_at}"),
            };
            steps_checked += 1;

            match (&answer, &step["ret"]) {
                (StepAnswer::None, Value::Null) => {}
                (StepAnswer::Bool(value), ret) => {
                    assert_eq!(Some(*value), ret.as_bool(), "{at}/{step_at}: {op} return")
                }
                (StepAnswer::Ids(ids), ret) => {
                    assert_eq!(*ids, ids_of(ret, "ret"), "{at}/{step_at}: {op} return")
                }
                (StepAnswer::Rect(rect), ret) => match (rect, ret.is_null()) {
                    (None, true) => {}
                    (Some(rect), false) => {
                        check_rect(&mut worst, &format!("{at}/{step_at}.{op}"), *rect, edges(ret, "ret"))
                    }
                    _ => panic!("{at}/{step_at}: {op} return shape"),
                },
                (answer, ret) => panic!("{at}/{step_at}: {op} answered {answer:?}, want {ret}"),
            }

            let state = &step["state"];
            let z_order: Vec<String> = free.tiles.iter().map(|(id, _)| id.clone()).collect();
            assert_ids(&format!("{at}/{step_at}: z order"), &z_order, &ids_of(&state["tiles_z_order"], "z"));

            let want_boxes = boxes_of(&state["tiles_boxes"], "boxes");
            assert_eq!(free.tiles.len(), want_boxes.len(), "{at}/{step_at}: tile count");
            for (id, want) in &want_boxes {
                let got = free
                    .box_of(id)
                    .unwrap_or_else(|| panic!("{at}/{step_at}: no tile {id}"));
                check_box(&mut worst, &format!("{at}/{step_at}.{id}"), got, box_edges(*want));
            }

            assert_ids(
                &format!("{at}/{step_at}: read order"),
                &free.order(),
                &ids_of(&state["read_order_ids"], "read"),
            );
            let mut locked: Vec<String> = free.locked.clone();
            locked.sort();
            assert_ids(&format!("{at}/{step_at}: locked"), &locked, &ids_of(&state["locked_ids"], "locked"));

            let want_homes = state["homes"].as_object().unwrap();
            assert_eq!(free.homes.len(), want_homes.len(), "{at}/{step_at}: homes");
            for (id, home) in &free.homes {
                let want = want_homes
                    .get(id)
                    .unwrap_or_else(|| panic!("{at}/{step_at}: no home for {id}"));
                let want = want.as_array().unwrap();
                check_box(&mut worst, &format!("{at}/{step_at}.home.{id}"), home.0, edges(&want[0], "box"));
                worst.pixel(home.1, want[1].as_f64().unwrap(), &format!("{at}/{step_at}.home.w"));
                worst.pixel(home.2, want[2].as_f64().unwrap(), &format!("{at}/{step_at}.home.h"));
            }

            worst.share(free.page_shape, number(state, "page_shape"), &format!("{at}/{step_at}.page_shape"));
            match (free.page_height, state["page_height"].as_f64()) {
                (None, None) => {}
                (Some(got), Some(want)) => {
                    worst.pixel(got, want, &format!("{at}/{step_at}.page_height"))
                }
                (got, want) => panic!("{at}/{step_at}: page height {got:?} vs {want:?}"),
            }
            assert_eq!(
                free.is_as_placed,
                state["is_as_placed"].as_bool().unwrap(),
                "{at}/{step_at}: is_as_placed"
            );

            let want_size = state["displayed_size"].as_array().unwrap();
            assert_eq!(
                [free.displayed_size().0 as u64, free.displayed_size().1 as u64],
                [want_size[0].as_u64().unwrap(), want_size[1].as_u64().unwrap()],
                "{at}/{step_at}: displayed_size"
            );

            let want_rects = rect_map_of(&state["rects_at_area"], "rects");
            let rects = free.rects(width, height);
            assert_eq!(rects.len(), want_rects.len(), "{at}/{step_at}: rects");
            for (id, rect) in &rects {
                let (_, want_rect) = want_rects
                    .iter()
                    .find(|(want_id, _)| want_id == id)
                    .unwrap_or_else(|| panic!("{at}/{step_at}: no rect for {id}"));
                check_rect(&mut worst, &format!("{at}/{step_at}.rect.{id}"), *rect, want_rect.to_array());
            }
        }
    }

    assert_eq!(sequences, 144, "sequences");
    assert_eq!(steps_checked, 1656, "steps compared");
    let declared = oracle
        .get("counts")
        .and_then(|counts| counts.get("op_sequence_step_count"))
        .and_then(Value::as_u64);
    assert_eq!(declared, Some(1656));
    let total: usize = list
        .iter()
        .map(|sequence| sequence["steps"].as_array().unwrap().len())
        .sum();
    assert_eq!(total, 1656, "the file's steps");
    assert_eq!(steps_checked, total, "no step skipped");

    // The vocabulary the interpreter covers: every op the file uses is one
    // this test knows, and the unknown-op arm above panics rather than
    // skipping.
    assert_eq!(EXPECTED_OPS.len(), 16, "the interpreter's op vocabulary");
    let mut expected: Vec<String> = EXPECTED_OPS.iter().map(|op| (*op).to_owned()).collect();
    expected.sort();
    let mut seen = ops_seen.clone();
    seen.sort();
    assert!(
        seen.iter().all(|op| expected.contains(op)),
        "every op the file uses is handled"
    );
    let unused: Vec<String> = expected
        .iter()
        .filter(|op| !seen.contains(op))
        .cloned()
        .collect();
    assert_eq!(
        unused,
        vec!["set_home_here".to_owned()],
        "the only op the file does not generate"
    );
    worst.report("op_sequence_cases", steps_checked);
}

impl std::fmt::Debug for StepAnswer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::None => write!(formatter, "none"),
            Self::Bool(value) => write!(formatter, "bool({value})"),
            Self::Ids(ids) => write!(formatter, "ids({ids:?})"),
            Self::Rect(rect) => write!(formatter, "rect({rect:?})"),
        }
    }
}

/// The ops the replay interpreter handles (the match's arms, plus the
/// catch-all that fails loudly on anything else).
const EXPECTED_OPS: [&str; 16] = [
    "set_rect",
    "set_locked",
    "unlock_all",
    "set_home_here",
    "stack",
    "resized_to",
    "fill",
    "set_resize",
    "fit_to_page",
    "fit_shape",
    "make_room",
    "add",
    "remove",
    "arrange",
    "replace_id",
    "room_around",
];
