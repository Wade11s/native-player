//! The golden oracle for the time labels, bookmark rules, seek marks and loop
//! setters (P2.5, issue #20).
//!
//! `tests/fixtures/seek_bookmark/seek_bookmark_oracle.json` is the upstream pure
//! Python (commit `0d395209d6a59a98c64019ab0fbe92d147602f83`) executed verbatim
//! over 1,507 cases. Every one is run here:
//!
//! | bucket | cases |
//! |---|---|
//! | `time_cases` | 398 |
//! | `bookmark_color_cases` | 8 |
//! | `bookmark_cases` | 845 |
//! | `seek_mark_cases` | 160 |
//! | `loop_control_cases` | 96 |
//! | **total** | **1,507** |
//!
//! **The one documented quirk**: upstream's `default_bookmark_name` returns
//! `translate("Actions", "Bookmark {NUMBER}").format(NUMBER=index + 1)`, and the
//! oracle generator's `translate` stub returned its *context* argument — so all
//! 56 of those rows hold `"Actions"` where a real run would say `Bookmark 3`.
//! This test asserts that quirk on those 56 rows (so none of the data is being
//! skipped) **and** asserts production's real English formula on the same input
//! indices; the other 789 `bookmark_cases` rows are compared exactly.
//!
//! The fixture itself is pinned by SHA-256, computed here without a hash crate
//! so the fixture cannot drift from the oracle that was reviewed.

use std::collections::BTreeMap;

use player_core::bookmarks::{
    bookmark_color, bookmark_at, bookmark_on, bookmarks_txt, default_bookmark_name, in_order,
    is_bookmarked, is_in_stretch, is_timestamp_bookmarked, merged, new_in_txt,
    next_bookmark_index, next_bookmark_round, parse_bookmarks_txt, previous_bookmark_index,
    segments_at, with_bookmark, chapter_at, ms_time_txt, offset_txt, parse_offset_txt,
    parse_time_txt, tenths_time_txt, timed_title, timestamp_txt, get_time_txt, is_short_video,
    Bookmark, Chapter, SeekMark, BOOKMARK_AHEAD_MS, BOOKMARK_AT_MS, BOOKMARK_BACK_MS,
    BOOKMARK_SAME_MS, CHAPTER_TOLERANCE_MS,
};
use player_core::looping::LoopControl;
use serde_json::{json, Value};

/// The reviewed oracle's SHA-256.
const ORACLE_SHA256: &str = "63fe43acc48d18bdda9002b347031565b367570845537a8e41ac02f927db01d8";

/// The oracle's own byte length.
const ORACLE_BYTES: usize = 773_927;

/// The fixture, as committed.
const ORACLE: &str = include_str!("fixtures/seek_bookmark/seek_bookmark_oracle.json");

/// A bookmark as the oracle writes one: exactly `time_ms`, `name`, `color`.
fn bookmark_value(bookmark: &Bookmark) -> Value {
    json!({
        "time_ms": bookmark.time_ms,
        "name": bookmark.name,
        "color": bookmark.color,
    })
}

/// A bookmark list as the oracle writes it.
fn bookmark_values(bookmarks: &[Bookmark]) -> Value {
    Value::Array(bookmarks.iter().map(bookmark_value).collect())
}

/// One bookmark from the oracle's JSON.
fn bookmark_of(value: &Value) -> Bookmark {
    Bookmark::from_value(value).expect("the oracle's bookmarks are bookmarks")
}

/// One bookmark list from the oracle's JSON.
fn bookmarks_of(value: &Value) -> Vec<Bookmark> {
    value
        .as_array()
        .expect("a bookmark list is an array")
        .iter()
        .map(bookmark_of)
        .collect()
}

/// An optional millisecond count.
fn opt_ms(value: &Value) -> Option<i64> {
    value.as_i64()
}

fn arg<'a>(args: &'a Value, key: &str) -> &'a Value {
    args.get(key).expect("the oracle's args name every parameter")
}

fn str_arg(args: &Value, key: &str) -> String {
    arg(args, key)
        .as_str()
        .unwrap_or_else(|| panic!("{key} is a string"))
        .to_owned()
}

fn ms_arg(args: &Value, key: &str) -> i64 {
    arg(args, key).as_i64().unwrap_or_else(|| panic!("{key} is milliseconds"))
}

fn opt_ms_arg(args: &Value, key: &str) -> Option<i64> {
    opt_ms(arg(args, key))
}

fn bool_arg(args: &Value, key: &str) -> bool {
    arg(args, key).as_bool().unwrap_or_else(|| panic!("{key} is a bool"))
}

fn u32_arg(args: &Value, key: &str) -> u32 {
    u32::try_from(ms_arg(args, key)).expect("a small positive number")
}

/// The seek marks an oracle case carries, read as the bar reads them.
fn marks_of(value: &Value) -> Vec<SeekMark> {
    value
        .as_array()
        .expect("marks are an array")
        .iter()
        .map(|mark| serde_json::from_value(mark.clone()).expect("an oracle mark is a seek mark"))
        .collect()
}

fn mark_value(mark: &SeekMark) -> Value {
    serde_json::to_value(mark).expect("a seek mark is JSON")
}

#[test]
fn the_oracle_is_the_reviewed_one() {
    assert_eq!(ORACLE.len(), ORACLE_BYTES, "the fixture's byte length");
    assert_eq!(sha256_hex(ORACLE.as_bytes()), ORACLE_SHA256);
}

#[test]
fn the_constants_are_upstreams() {
    let oracle: Value = serde_json::from_str(ORACLE).expect("the oracle is JSON");
    let constants = oracle.get("constants").expect("constants");

    assert_eq!(constants["CHAPTER_TOLERANCE_MS"].as_i64(), Some(CHAPTER_TOLERANCE_MS));
    assert_eq!(constants["BOOKMARK_SAME_MS"].as_i64(), Some(BOOKMARK_SAME_MS));
    assert_eq!(constants["BOOKMARK_AT_MS"].as_i64(), Some(BOOKMARK_AT_MS));
    assert_eq!(constants["BOOKMARK_BACK_MS"].as_i64(), Some(BOOKMARK_BACK_MS));
    assert_eq!(constants["BOOKMARK_AHEAD_MS"].as_i64(), Some(BOOKMARK_AHEAD_MS));
}

#[test]
fn every_time_case_matches_upstream() {
    let oracle: Value = serde_json::from_str(ORACLE).expect("the oracle is JSON");
    let cases = oracle["time_cases"].as_array().expect("time cases");
    assert_eq!(cases.len(), 398, "the oracle's time cases");

    let mut per_fn: BTreeMap<&str, usize> = BTreeMap::new();

    for case in cases {
        let name = case["fn"].as_str().expect("a function name");
        let args = &case["args"];
        let expected = &case["out"];

        *per_fn.entry(name).or_default() += 1;

        let actual: Value = match name {
            "get_time_txt" => json!(get_time_txt(
                ms_arg(args, "seconds"),
                opt_ms_arg(args, "max_seconds"),
                bool_arg(args, "strip")
            )),
            "ms_time_txt" => json!(ms_time_txt(
                ms_arg(args, "time_ms"),
                opt_ms_arg(args, "length_ms"),
                bool_arg(args, "strip"),
                u32_arg(args, "digits")
            )),
            "tenths_time_txt" => json!(tenths_time_txt(
                ms_arg(args, "time_ms"),
                opt_ms_arg(args, "length_ms")
            )),
            "timestamp_txt" => json!(timestamp_txt(
                ms_arg(args, "time_ms"),
                ms_arg(args, "length_ms"),
                bool_arg(args, "is_precise")
            )),
            "is_short_video" => json!(is_short_video(ms_arg(args, "length_ms"))),
            "offset_txt" => json!(offset_txt(ms_arg(args, "offset_ms"))),
            "timed_title" => json!(timed_title(
                &str_arg(args, "name"),
                ms_arg(args, "start_ms"),
                ms_arg(args, "length_ms")
            )),
            "parse_time_txt" => json!(parse_time_txt(&str_arg(args, "text"))),
            "parse_offset_txt" => json!(parse_offset_txt(&str_arg(args, "text"))),
            other => panic!("an unhandled time function: {other}"),
        };

        assert_eq!(&actual, expected, "{name} with {args}");
    }

    assert_eq!(
        per_fn,
        BTreeMap::from([
            ("get_time_txt", 140),
            ("is_short_video", 11),
            ("ms_time_txt", 132),
            ("offset_txt", 6),
            ("parse_offset_txt", 14),
            ("parse_time_txt", 14),
            ("tenths_time_txt", 33),
            ("timed_title", 4),
            ("timestamp_txt", 44),
        ])
    );
}

#[test]
fn every_bookmark_colour_case_matches_upstream() {
    let oracle: Value = serde_json::from_str(ORACLE).expect("the oracle is JSON");
    let cases = oracle["bookmark_color_cases"].as_array().expect("colour cases");
    assert_eq!(cases.len(), 8);

    for case in cases {
        let color = &case["args"]["color"];
        let actual = json!(bookmark_color(Some(color)));
        assert_eq!(actual, case["out"], "bookmark_color({color})");
    }
}

#[test]
fn every_bookmark_case_matches_upstream() {
    let oracle: Value = serde_json::from_str(ORACLE).expect("the oracle is JSON");
    let cases = oracle["bookmark_cases"].as_array().expect("bookmark cases");
    assert_eq!(cases.len(), 845, "the oracle's bookmark cases");

    let mut per_fn: BTreeMap<&str, usize> = BTreeMap::new();
    let mut quirk_rows = 0;
    let mut exact_rows = 0;
    let mut non_empty_lists = 0;
    let mut null_answers = 0;

    for case in cases {
        let name = case["fn"].as_str().expect("a function name");
        let args = &case["args"];
        let result = &case["result"];
        assert_eq!(result["ok"], json!(true), "{name} answers ok in the oracle");

        *per_fn.entry(name).or_default() += 1;

        // The documented translate-stub rows: the oracle's generator answered
        // `translate(context, message)` with the context, so these rows say
        // "Actions". Assert that (no data skipped), then assert production's
        // real rule on the same index.
        if name == "default_bookmark_name" {
            quirk_rows += 1;
            assert_eq!(result["out"], json!("Actions"), "the translate-stub marker");
            let index = usize::try_from(ms_arg(args, "index")).expect("a small index");
            assert_eq!(
                json!(default_bookmark_name(index)),
                json!(format!("Bookmark {}", index + 1))
            );
            continue;
        }

        let actual: Value = match name {
            "bookmark_at" => json!(bookmark_at(&bookmarks_of(arg(args, "bookmarks")), ms_arg(args, "time_ms"))),
            "bookmark_on" => json!(bookmark_on(&bookmarks_of(arg(args, "bookmarks")), ms_arg(args, "time_ms"))),
            "bookmarks_txt" => json!(bookmarks_txt(
                &bookmarks_of(arg(args, "bookmarks")),
                ms_arg(args, "length_ms"),
                bool_arg(args, "is_precise")
            )),
            "in_order" => bookmark_values(&in_order(bookmarks_of(arg(args, "bookmarks")))),
            "is_bookmarked" => json!(is_bookmarked(
                &bookmarks_of(arg(args, "bookmarks")),
                ms_arg(args, "time_ms")
            )),
            "is_in_stretch" => json!(is_in_stretch(
                ms_arg(args, "time_ms"),
                ms_arg(args, "start_ms"),
                ms_arg(args, "end_ms")
            )),
            "is_timestamp_bookmarked" => json!(is_timestamp_bookmarked(
                &bookmarks_of(arg(args, "bookmarks")),
                ms_arg(args, "time_ms")
            )),
            "merged" => {
                let lists: Vec<Vec<Bookmark>> = arg(args, "lists")
                    .as_array()
                    .expect("lists of bookmarks")
                    .iter()
                    .map(bookmarks_of)
                    .collect();
                bookmark_values(&merged(&lists))
            }
            "new_in_txt" => bookmark_values(&new_in_txt(
                &bookmarks_of(arg(args, "bookmarks")),
                &str_arg(args, "text"),
                ms_arg(args, "length_ms"),
            )),
            "next_bookmark_index" => json!(next_bookmark_index(
                &bookmarks_of(arg(args, "bookmarks")),
                ms_arg(args, "time_ms"),
                ms_arg(args, "start_ms"),
                ms_arg(args, "end_ms"),
            )),
            "next_bookmark_round" => json!(next_bookmark_round(
                &bookmarks_of(arg(args, "bookmarks")),
                ms_arg(args, "time_ms"),
            )),
            "parse_bookmarks_txt" => bookmark_values(&parse_bookmarks_txt(&str_arg(args, "text"))),
            "previous_bookmark_index" => json!(previous_bookmark_index(
                &bookmarks_of(arg(args, "bookmarks")),
                ms_arg(args, "time_ms"),
                ms_arg(args, "start_ms"),
                ms_arg(args, "end_ms"),
            )),
            "with_bookmark" => bookmark_values(&with_bookmark(
                &bookmarks_of(arg(args, "bookmarks")),
                bookmark_of(arg(args, "bookmark")),
            )),
            other => panic!("an unhandled bookmark function: {other}"),
        };

        assert_eq!(&actual, &result["out"], "{name} with {args}");

        exact_rows += 1;

        match &actual {
            Value::Array(items) if !items.is_empty() => non_empty_lists += 1,
            Value::Null => null_answers += 1,
            _ => {}
        }
    }

    assert_eq!(quirk_rows, 56, "the translate-stub rows");
    assert_eq!(exact_rows, 845 - 56, "every other row compared exactly");
    assert!(non_empty_lists > 0, "the oracle's lists hold bookmarks");
    assert!(null_answers > 0, "the oracle asks for indexes that do not exist");

    assert_eq!(
        per_fn,
        BTreeMap::from([
            ("bookmark_at", 56),
            ("bookmark_on", 56),
            ("bookmarks_txt", 56),
            ("default_bookmark_name", 56),
            ("in_order", 56),
            ("is_bookmarked", 56),
            ("is_in_stretch", 56),
            ("is_timestamp_bookmarked", 56),
            ("merged", 56),
            ("new_in_txt", 56),
            ("next_bookmark_index", 56),
            ("next_bookmark_round", 56),
            ("parse_bookmarks_txt", 61),
            ("previous_bookmark_index", 56),
            ("with_bookmark", 56),
        ])
    );
}

#[test]
fn every_seek_mark_case_matches_upstream() {
    let oracle: Value = serde_json::from_str(ORACLE).expect("the oracle is JSON");
    let cases = oracle["seek_mark_cases"].as_array().expect("seek mark cases");
    assert_eq!(cases.len(), 160);

    let mut per_fn: BTreeMap<&str, usize> = BTreeMap::new();
    let mut found_marks = 0;
    let mut no_chapter = 0;

    for case in cases {
        let name = case["fn"].as_str().expect("a function name");
        let args = &case["args"];
        *per_fn.entry(name).or_default() += 1;

        let actual: Value = match name {
            "chapter_at" => match chapter_at(
                &marks_of(arg(args, "marks")),
                ms_arg(args, "time_ms"),
                ms_arg(args, "length"),
            ) {
                None => {
                    no_chapter += 1;
                    Value::Null
                }
                Some((mark, start, end)) => json!([mark_value(mark), start, end]),
            },
            "segments_at" => {
                let found = segments_at(
                    &marks_of(arg(args, "marks")),
                    ms_arg(args, "time_ms"),
                    ms_arg(args, "near_ms"),
                );
                found_marks += found.len();
                Value::Array(found.iter().map(mark_value).collect())
            }
            other => panic!("an unhandled seek-mark function: {other}"),
        };

        assert_eq!(&actual, &case["out"], "{name} with {args}");
    }

    assert!(found_marks > 0, "segments and highlights are found");
    assert!(no_chapter > 0, "times before the first chapter are no chapter's");

    assert_eq!(
        per_fn,
        BTreeMap::from([("chapter_at", 40), ("segments_at", 120)])
    );
}

#[test]
fn every_loop_control_case_matches_upstream() {
    let oracle: Value = serde_json::from_str(ORACLE).expect("the oracle is JSON");
    let cases = oracle["loop_control_cases"].as_array().expect("loop control cases");
    assert_eq!(cases.len(), 96);

    let mut per_op: BTreeMap<&str, usize> = BTreeMap::new();
    let mut emitted = 0;
    let mut ignored = 0;

    for case in cases {
        let op = case["op"].as_str().expect("an operation");
        *per_op.entry(op).or_default() += 1;

        let length_ms = case["length"].as_i64().unwrap_or(0);
        let input = case["input"].as_i64();

        let mut control = LoopControl {
            loop_start: case["loop_start"].as_i64(),
            loop_end: case["loop_end"].as_i64(),
            is_start_random: false,
        };

        let share = match op {
            "set_start_time" => control.set_start_time(input, length_ms),
            "set_end_time" => control.set_end_time(input, length_ms),
            other => panic!("an unhandled loop operation: {other}"),
        };

        assert_eq!(
            control.loop_start,
            case["after_loop_start"].as_i64(),
            "{op}'s start after {input:?}"
        );
        assert_eq!(
            control.loop_end,
            case["after_loop_end"].as_i64(),
            "{op}'s end after {input:?}"
        );

        // Upstream's two setters emit on the side they set and nothing on the
        // other; the oracle's flattened case says which list is which.
        let (emitted_values, other_values) = if op == "set_start_time" {
            (&case["start_emitted"], &case["end_emitted"])
        } else {
            (&case["end_emitted"], &case["start_emitted"])
        };

        match share {
            Some(share) => {
                emitted += 1;
                let expected = emitted_values
                    .as_array()
                    .and_then(|values| values.first())
                    .and_then(Value::as_f64)
                    .expect("an emitted share");
                assert!(
                    (expected - share).abs() < 1e-12,
                    "{op}'s share {share} is the oracle's {expected}"
                );
                assert!(
                    other_values.as_array().is_some_and(|values| values.is_empty()),
                    "only the side set emits"
                );
            }
            None => {
                ignored += 1;
                assert!(
                    emitted_values.as_array().is_some_and(|values| values.is_empty()),
                    "an ignored change emits nothing"
                );
            }
        }
    }

    assert!(emitted > 0, "some changes emit a share");
    assert!(ignored > 0, "some changes are ignored, as upstream ignores them");
    assert_eq!(
        per_op,
        BTreeMap::from([("set_start_time", 72), ("set_end_time", 24)])
    );
}

#[test]
fn the_five_buckets_come_to_one_thousand_five_hundred_and_seven() {
    let oracle: Value = serde_json::from_str(ORACLE).expect("the oracle is JSON");

    let counts = [
        ("time_cases", oracle["time_cases"].as_array().map(Vec::len)),
        (
            "bookmark_color_cases",
            oracle["bookmark_color_cases"].as_array().map(Vec::len),
        ),
        (
            "bookmark_cases",
            oracle["bookmark_cases"].as_array().map(Vec::len),
        ),
        (
            "seek_mark_cases",
            oracle["seek_mark_cases"].as_array().map(Vec::len),
        ),
        (
            "loop_control_cases",
            oracle["loop_control_cases"].as_array().map(Vec::len),
        ),
    ];

    let mut total = 0;
    for (bucket, count) in counts {
        let count = count.expect("a case list");
        eprintln!("{bucket}: {count} cases");
        total += count;
    }

    eprintln!("total: {total} cases");
    assert_eq!(total, 1_507);
}

#[test]
fn chapter_values_round_trip_through_the_oracles_shape() {
    let chapter = Chapter::named(10_000, "Intro");
    assert_eq!(
        serde_json::to_value(&chapter).expect("a chapter is JSON"),
        json!({"start_ms": 10000, "name": "Intro"})
    );
}

/// SHA-256, so the fixture is pinned without adding a dependency (the crate's
/// `Cargo.toml` must not change for this issue).
fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5, 0x3956_c25b, 0x59f1_11f1,
        0x923f_82a4, 0xab1c_5ed5, 0xd807_aa98, 0x1283_5b01, 0x2431_85be, 0x550c_7dc3,
        0x72be_5d74, 0x80de_b1fe, 0x9bdc_06a7, 0xc19b_f174, 0xe49b_69c1, 0xefbe_4786,
        0x0fc1_9dc6, 0x240c_a1cc, 0x2de9_2c6f, 0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da,
        0x983e_5152, 0xa831_c66d, 0xb003_27c8, 0xbf59_7fc7, 0xc6e0_0bf3, 0xd5a7_9147,
        0x06ca_6351, 0x1429_2967, 0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc, 0x5338_0d13,
        0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85, 0xa2bf_e8a1, 0xa81a_664b,
        0xc24b_8b70, 0xc76c_51a3, 0xd192_e819, 0xd699_0624, 0xf40e_3585, 0x106a_a070,
        0x19a4_c116, 0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5, 0x391c_0cb3, 0x4ed8_aa4a,
        0x5b9c_ca4f, 0x682e_6ff3, 0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208,
        0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7, 0xc671_78f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09_e667, 0xbb67_ae85, 0x3c6e_f372, 0xa54f_f53a, 0x510e_527f, 0x9b05_688c,
        0x1f83_d9ab, 0x5be0_cd19,
    ];

    let mut message = data.to_vec();
    let bit_len = u64::try_from(data.len()).expect("a fixture holds fewer than 2^64 bits") * 8;
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in message.chunks(64) {
        let mut w = [0u32; 64];
        for (index, word) in w.iter_mut().take(16).enumerate() {
            *word = u32::from_be_bytes([
                chunk[index * 4],
                chunk[index * 4 + 1],
                chunk[index * 4 + 2],
                chunk[index * 4 + 3],
            ]);
        }
        for index in 16..64 {
            let s0 = w[index - 15].rotate_right(7)
                ^ w[index - 15].rotate_right(18)
                ^ (w[index - 15] >> 3);
            let s1 = w[index - 2].rotate_right(17)
                ^ w[index - 2].rotate_right(19)
                ^ (w[index - 2] >> 10);
            w[index] = w[index - 16]
                .wrapping_add(s0)
                .wrapping_add(w[index - 7])
                .wrapping_add(s1);
        }

        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);

        for index in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[index])
                .wrapping_add(w[index]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    h.iter().map(|word| format!("{word:08x}")).collect()
}

#[test]
fn the_hash_matches_a_known_digest() {
    // `shasum -a 256` of "abc".
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
}
