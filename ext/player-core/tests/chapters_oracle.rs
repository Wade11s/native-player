//! The golden oracle for the chapter rules (P2.5, issue #20).
//!
//! `tests/fixtures/chapters/chapters_oracle.json` is `gridplayer/utils/
//! chapters.py` (commit `0d395209d6a59a98c64019ab0fbe92d147602f83`) executed
//! verbatim over **11,259** cases across its ten functions:
//!
//! | bucket | cases |
//! |---|---|
//! | `clean_chapters` | 325 |
//! | `_clean_name` | 6 |
//! | `is_site_length_playing` | 30 |
//! | `chapter_index_at` | 665 |
//! | `chapter_span` | 229 |
//! | `span_at` | 1229 |
//! | `is_span_reachable` | 12 |
//! | `chapter_stops` | 236 |
//! | `next_stop` | 3676 |
//! | `previous_stop` | 4851 |
//!
//! Every case is run, each bucket's count is asserted, and the total is asserted
//! to be 11,259. Upstream's three `chapter_span` cases with an index past the
//! list raise `IndexError`; production answers
//! [`ChapterError::IndexOutOfRange`], and the error must be an `Err`, never a
//! panic. The fixture is pinned by SHA-256, computed without a hash crate.

use std::collections::BTreeMap;

use player_core::bookmarks::{
    chapter_index_at, chapter_span, chapter_stops, clean_chapters, clean_name,
    is_site_length_playing, is_span_reachable, next_stop, previous_stop, span_at, Chapter,
    ChapterError, CHAPTER_RESTART_MS, CHAPTER_TOLERANCE_MS, SITE_LENGTH_SLACK_MS,
    SITE_LENGTH_SLACK_RATIO,
};
use serde_json::{json, Value};

/// The reviewed oracle's SHA-256.
const ORACLE_SHA256: &str = "5c3462a7a903d7528c500cdb3529bc17919bf39a7f8cc693a0ebcf0a29f9d51a";

/// The oracle's own byte length.
const ORACLE_BYTES: usize = 5_222_571;

/// The fixture, as committed.
const ORACLE: &str = include_str!("fixtures/chapters/chapters_oracle.json");

/// The bucket counts the oracle documents, asserted one by one.
const EXPECTED_COUNTS: [(&str, usize); 10] = [
    ("clean_chapters", 325),
    ("_clean_name", 6),
    ("is_site_length_playing", 30),
    ("chapter_index_at", 665),
    ("chapter_span", 229),
    ("span_at", 1229),
    ("is_span_reachable", 12),
    ("chapter_stops", 236),
    ("next_stop", 3676),
    ("previous_stop", 4851),
];

fn arg<'a>(args: &'a Value, key: &str) -> &'a Value {
    args.get(key)
        .unwrap_or_else(|| panic!("the oracle's args name {key}"))
}

fn ms_arg(args: &Value, key: &str) -> i64 {
    arg(args, key)
        .as_i64()
        .unwrap_or_else(|| panic!("{key} is milliseconds"))
}

fn chapters_of(args: &Value) -> Vec<Chapter> {
    arg(args, "chapters")
        .as_array()
        .expect("chapters are an array")
        .iter()
        .map(|chapter| {
            serde_json::from_value(chapter.clone()).expect("an oracle chapter is a chapter")
        })
        .collect()
}

fn chapter_values(chapters: &[Chapter]) -> Value {
    Value::Array(
        chapters
            .iter()
            .map(|chapter| json!({"start_ms": chapter.start_ms, "name": chapter.name}))
            .collect(),
    )
}

fn span_value(span: (i64, i64)) -> Value {
    json!([span.0, span.1])
}

#[test]
fn the_oracle_is_the_reviewed_one() {
    assert_eq!(ORACLE.len(), ORACLE_BYTES, "the fixture's byte length");
    assert_eq!(sha256_hex(ORACLE.as_bytes()), ORACLE_SHA256);
}

#[test]
fn the_constants_are_upstreams() {
    let oracle: Value = serde_json::from_str(ORACLE).expect("the oracle is JSON");
    let constants = &oracle["constants"];

    assert_eq!(constants["CHAPTER_TOLERANCE_MS"].as_i64(), Some(CHAPTER_TOLERANCE_MS));
    assert_eq!(constants["CHAPTER_RESTART_MS"].as_i64(), Some(CHAPTER_RESTART_MS));
    assert_eq!(constants["SITE_LENGTH_SLACK_MS"].as_i64(), Some(SITE_LENGTH_SLACK_MS));
    assert_eq!(
        constants["SITE_LENGTH_SLACK_RATIO"].as_f64(),
        Some(SITE_LENGTH_SLACK_RATIO)
    );
}

#[test]
fn the_buckets_and_their_counts_are_the_oracles() {
    let oracle: Value = serde_json::from_str(ORACLE).expect("the oracle is JSON");

    assert_eq!(oracle["total_cases"].as_u64(), Some(11_259));

    let mut total = 0;
    for (bucket, expected) in EXPECTED_COUNTS {
        let cases = oracle["buckets"][bucket]
            .as_array()
            .unwrap_or_else(|| panic!("the {bucket} bucket"));
        assert_eq!(cases.len(), expected, "{bucket}");

        let documented = oracle["counts"][bucket]
            .as_u64()
            .unwrap_or_else(|| panic!("{bucket}'s documented count"));
        assert_eq!(documented, expected as u64, "{bucket}'s documented count");

        total += cases.len();
    }

    assert_eq!(total, 11_259, "every bucket's cases together");
}

#[test]
fn every_chapter_case_matches_upstream() {
    let oracle: Value = serde_json::from_str(ORACLE).expect("the oracle is JSON");

    let mut per_fn: BTreeMap<String, usize> = BTreeMap::new();
    let mut non_empty = 0;
    let mut empty = 0;
    let mut null_answers = 0;
    let mut errors = 0;

    for (bucket, expected) in EXPECTED_COUNTS {
        let cases = oracle["buckets"][bucket].as_array().expect("a bucket");
        assert_eq!(cases.len(), expected, "{bucket}");

        for case in cases {
            let args = &case["args"];
            let declared = case["fn"].as_str().expect("a function name");
            assert_eq!(declared, bucket, "a case is in its own function's bucket");
            *per_fn.entry(bucket.to_owned()).or_default() += 1;

            if case["ok"] == json!(false) {
                // Upstream raises `IndexError` for a `chapter_span` index past
                // the list; production answers an `Err` and must not panic.
                errors += 1;
                assert_eq!(case["error_type"].as_str(), Some("IndexError"));
                let chapters = chapters_of(args);
                let index = usize::try_from(ms_arg(args, "index")).expect("an index");
                let outcome = chapter_span(&chapters, index, ms_arg(args, "length"));
                assert!(
                    matches!(outcome, Err(ChapterError::IndexOutOfRange { .. })),
                    "{bucket} {index} of {} answers an error",
                    chapters.len()
                );
                continue;
            }

            let actual: Value = match bucket {
                "clean_chapters" => {
                    let cleaned = clean_chapters(&chapters_of(args), ms_arg(args, "length"));
                    if cleaned.is_empty() {
                        empty += 1;
                    } else {
                        non_empty += 1;
                    }
                    chapter_values(&cleaned)
                }
                "_clean_name" => {
                    let name = arg(args, "name").as_str();
                    let cleaned = clean_name(name);
                    if cleaned.is_none() {
                        empty += 1;
                    } else {
                        non_empty += 1;
                    }
                    json!(cleaned)
                }
                "is_site_length_playing" => json!(is_site_length_playing(
                    ms_arg(args, "length"),
                    ms_arg(args, "site_length_ms")
                )),
                "chapter_index_at" => {
                    let index = chapter_index_at(&chapters_of(args), ms_arg(args, "time_ms"));
                    if index.is_none() {
                        null_answers += 1;
                    }
                    json!(index)
                }
                "chapter_span" => {
                    let chapters = chapters_of(args);
                    let index = usize::try_from(ms_arg(args, "index")).expect("an index");
                    match chapter_span(&chapters, index, ms_arg(args, "length")) {
                        Ok(span) => span_value(span),
                        Err(error) => panic!("{bucket} {index} answered {error}"),
                    }
                }
                "span_at" => span_value(span_at(
                    &chapters_of(args),
                    ms_arg(args, "time_ms"),
                    ms_arg(args, "length"),
                )),
                "is_span_reachable" => {
                    let span = arg(args, "span").as_array().expect("a span");
                    let span = (
                        span[0].as_i64().expect("a start"),
                        span[1].as_i64().expect("an end"),
                    );
                    json!(is_span_reachable(
                        span,
                        ms_arg(args, "start_ms"),
                        ms_arg(args, "end_ms")
                    ))
                }
                "chapter_stops" => json!(chapter_stops(
                    &chapters_of(args),
                    ms_arg(args, "start_ms"),
                    ms_arg(args, "end_ms")
                )),
                "next_stop" => {
                    let stop = next_stop(
                        &chapters_of(args),
                        ms_arg(args, "time_ms"),
                        ms_arg(args, "start_ms"),
                        ms_arg(args, "end_ms"),
                    );
                    if stop.is_none() {
                        null_answers += 1;
                    }
                    json!(stop)
                }
                "previous_stop" => json!(previous_stop(
                    &chapters_of(args),
                    ms_arg(args, "time_ms"),
                    ms_arg(args, "start_ms"),
                    ms_arg(args, "end_ms")
                )),
                other => panic!("an unhandled chapter function: {other}"),
            };

            assert_eq!(&actual, &case["out"], "{bucket} with {args}");
        }
    }

    eprintln!(
        "chapter cases: {} total, {non_empty} named/kept, {empty} empty, \
         {null_answers} no answer, {errors} expected errors",
        per_fn.values().sum::<usize>()
    );

    assert_eq!(per_fn.len(), 10, "every function was exercised");
    assert!(non_empty > 0, "chapters are kept and named");
    assert!(empty > 0, "chapters are filtered out and names cleaned away");
    assert!(null_answers > 0, "some times are in no chapter at all");
    assert_eq!(errors, 3, "upstream's three IndexError cases");
    assert_eq!(per_fn.values().sum::<usize>(), 11_259);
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
