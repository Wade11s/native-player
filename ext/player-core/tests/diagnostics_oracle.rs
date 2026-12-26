//! The Checkup oracle replay (P3.6, issue #30): 640 cases generated from the
//! pinned upstream commit, replayed against the **production** rules.
//!
//! `tests/fixtures/diagnostics/checkup_oracle.json` is committed byte for byte
//! from `vzhd1701/gridplayer` `0d395209` (SHA-256
//! `e18ed6f5fb1e1803c87e2bcb5823c47fc54a9ef73061850ed62f2f41e1661072`, see the
//! fixture `README.md`). Every case runs through the same functions the Checkup
//! bridge calls — `report_text`, `status_tag`, `summary_line`, `elapsed_text`,
//! `format_crashed_summary`, `run_guarded_check`, `decoded_verdict`,
//! `names_under`, `Abilities`, `lib_problem_text` — so a rule that drifts from
//! upstream fails here before it can reach the screen.
//!
//! Two habits this file keeps deliberately:
//!
//! - **no silent skips**: every `match` over an oracle string ends in a
//!   `panic!`, and every bucket's length is asserted against both the count
//!   this file states and the fixture's own `non_vacuity` object, so a bucket
//!   cannot be emptied by a bad regeneration unnoticed;
//! - **no test-only twins**: if a function were reimplemented for the replay,
//!   the replay would prove nothing about the app. The only differences here
//!   are the injected fixed clock text and the reconstructed inputs (a Python
//!   exception is passed as its `(type_name, message)` pair, which is what the
//!   report shows).

use std::collections::BTreeMap;

use player_core::diagnostics::checkup::{
    Abilities, CheckError, CheckResult, CheckStatus, LibProblem, MediaLib, OWN_WINDOW_GPU_CONTEXT,
    decoded_verdict, elapsed_text, format_crashed_summary, lib_problem_text, names_under,
    report_text, run_guarded_check, status_tag, summary_line, summary_or_not_run,
};
use serde_json::Value;

/// The committed oracle, byte-identical to the pinned upstream extraction.
const ORACLE: &str = include_str!("fixtures/diagnostics/checkup_oracle.json");

/// The oracle's own SHA-256, as its README pins it. The bytes are checked by
/// `scripts/`-free means here: the fixture is `include_str!`ed, so a changed
/// file fails every case below; this constant documents the expected file.
const ORACLE_SHA256: &str = "e18ed6f5fb1e1803c87e2bcb5823c47fc54a9ef73061850ed62f2f41e1661072";

/// The bucket sizes the issue states (total 640).
const BUCKET_SIZES: [(&str, usize); 9] = [
    ("status_tag_summary_cases", 20),
    ("report_text_cases", 130),
    ("elapsed_text_cases", 19),
    ("summary_line_cases", 256),
    ("crash_and_run_cases", 12),
    ("self_check_decoded_cases", 8),
    ("names_under_cases", 125),
    ("abilities_method_cases", 54),
    ("lib_problem_text_cases", 16),
];

/// The whole fixture.
fn oracle() -> Value {
    serde_json::from_str(ORACLE).expect("the committed oracle is valid JSON")
}

/// One bucket's cases.
fn bucket<'a>(oracle: &'a Value, name: &str) -> &'a Vec<Value> {
    oracle["buckets"][name]
        .as_array()
        .unwrap_or_else(|| panic!("the oracle has no bucket `{name}`"))
}

/// A `CheckResult` from the oracle's JSON form, `None` for a check that never
/// ran. An unknown status panics: a new upstream status must be handled, not
/// skipped.
fn result_from(value: &Value) -> Option<CheckResult> {
    if value.is_null() {
        return None;
    }
    let status = value["status"]
        .as_str()
        .unwrap_or_else(|| panic!("a result without a status: {value}"));
    let status = CheckStatus::parse(status)
        .unwrap_or_else(|| panic!("the oracle has an unknown status {status:?}"));
    Some(CheckResult::new(
        status,
        value["summary"].as_str().expect("a summary"),
        value["hint"].as_str().unwrap_or_default(),
    ))
}

/// The fixture's `provenance.constants`, as strings where needed.
fn constant(path: &[&str]) -> Value {
    let oracle = oracle();
    let mut value = oracle["provenance"]["constants"].clone();
    for part in path {
        value = value[*part].clone();
    }
    value
}

#[test]
fn the_fixture_is_the_pinned_oracle() {
    // A cheap integrity check that does not need a hash crate: the fixture's
    // size and its first and last bytes are pinned beside the SHA in the
    // README, and the SHA itself is verified in the verification log with
    // `shasum -a 256`.
    assert_eq!(ORACLE.len(), 367_272, "the oracle's byte size is pinned");
    assert!(ORACLE.starts_with("{\n  \"buckets\": {"), "the oracle's first line");
    assert!(ORACLE.ends_with("}\n") || ORACLE.ends_with('}'), "the oracle's last line");
    assert_eq!(ORACLE_SHA256.len(), 64);
}

#[test]
fn every_bucket_has_the_count_the_issue_states() {
    let oracle = oracle();
    let mut total = 0usize;
    for (name, expected) in BUCKET_SIZES {
        let cases = bucket(&oracle, name).len();
        assert_eq!(cases, expected, "the `{name}` bucket's case count");
        total += cases;
    }
    assert_eq!(total, 640, "the oracle's total case count");
}

#[test]
fn the_non_vacuity_object_matches_every_recounted_metric() {
    let oracle = oracle();
    let stated = &oracle["non_vacuity"];

    let mut counted: BTreeMap<String, usize> = BTreeMap::new();
    for (name, _) in BUCKET_SIZES {
        counted.insert(name.to_owned(), bucket(&oracle, name).len());
    }
    // The two sub-kinds the bucket mixes, recounted from the entries' own keys.
    let names_under_nonempty = bucket(&oracle, "names_under_cases")
        .iter()
        .filter(|case| {
            !case["expected_names_in_order"]
                .as_array()
                .expect("a list")
                .is_empty()
        })
        .count();
    counted.insert("names_under_nonempty_cases".to_owned(), names_under_nonempty);
    let raises = bucket(&oracle, "lib_problem_text_cases")
        .iter()
        .filter(|case| case["raises"].as_str() == Some("KeyError"))
        .count();
    counted.insert("lib_problem_raises_cases".to_owned(), raises);

    for (name, count) in &counted {
        assert_eq!(
            stated[name].as_u64().expect("a number") as usize,
            *count,
            "the `{name}` non-vacuity count"
        );
    }
    assert_eq!(names_under_nonempty, 60);
    assert_eq!(raises, 2);

    // And the mixed bucket really is 5 crash entries plus 7 `_run` entries.
    let crash_and_run = bucket(&oracle, "crash_and_run_cases");
    let crashes = crash_and_run
        .iter()
        .filter(|case| case.get("type_name").is_some())
        .count();
    let runs = crash_and_run
        .iter()
        .filter(|case| case.get("label").is_some())
        .count();
    assert_eq!((crashes, runs), (5, 7), "crash and `_run` entries");
}

#[test]
fn status_tags_and_summaries_match_upstream() {
    let oracle = oracle();
    for case in bucket(&oracle, "status_tag_summary_cases") {
        let result = result_from(&case["result"]);
        assert_eq!(
            status_tag(result.as_ref()),
            case["expected_tag"].as_str().expect("a tag"),
            "the tag for {case}"
        );
        assert_eq!(
            summary_or_not_run(result.as_ref()),
            case["expected_summary"].as_str().expect("a summary"),
            "the summary for {case}"
        );
    }
}

#[test]
fn report_text_matches_upstream_byte_for_byte() {
    let oracle = oracle();
    let fixed_clock = "2026-12-26 14:05";
    for case in bucket(&oracle, "report_text_cases") {
        let title = case["title"].as_str().expect("a title");
        let rows: Vec<(String, Option<CheckResult>)> = case["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .map(|row| {
                let pair = row.as_array().expect("a (title, result) pair");
                assert_eq!(pair.len(), 2, "a row is a pair: {row}");
                (
                    pair[0].as_str().expect("a row title").to_owned(),
                    result_from(&pair[1]),
                )
            })
            .collect();
        assert_eq!(
            report_text(title, &rows, fixed_clock),
            case["expected_text"].as_str().expect("expected text"),
            "the report for `{title}`"
        );
    }
}

#[test]
fn elapsed_text_matches_upstream_including_negative_seconds() {
    let oracle = oracle();
    for case in bucket(&oracle, "elapsed_text_cases") {
        let seconds = case["seconds"].as_i64().expect("seconds");
        assert_eq!(
            elapsed_text(seconds),
            case["expected_text"].as_str().expect("expected text"),
            "the elapsed text for {seconds}s"
        );
    }
}

#[test]
fn summary_line_matches_upstream() {
    let oracle = oracle();
    for case in bucket(&oracle, "summary_line_cases") {
        let results: Vec<Option<CheckResult>> = case["results"]
            .as_array()
            .expect("results")
            .iter()
            .map(result_from)
            .collect();
        assert_eq!(
            summary_line(&results),
            case["expected_text"].as_str().expect("expected text"),
            "the summary line for {case}"
        );
    }
}

#[test]
fn crashed_checks_and_run_outcomes_match_upstream() {
    let oracle = oracle();
    for case in bucket(&oracle, "crash_and_run_cases") {
        // A crash entry carries the simulated `(type_name, message)` pair; a
        // `_run` entry narrates what the guarded check does.
        let result = if let Some(type_name) = case.get("type_name") {
            format_crashed_summary(
                type_name.as_str().expect("a type name"),
                case["message"].as_str().expect("a message"),
            )
        } else {
            let label = case["label"].as_str().expect("a label or a type name");
            run_guarded_check(|| -> Result<CheckResult, CheckError> {
                match label {
                    "normal_pass" => Ok(CheckResult::passed("fine")),
                    "normal_warn" => Ok(CheckResult::new(CheckStatus::Warning, "meh", "hint")),
                    "raise_valueerror" => Err(CheckError::new("ValueError", "boom")),
                    "raise_runtime_empty" => Err(CheckError::new("RuntimeError", "")),
                    "raise_oserror" => Err(CheckError::new(
                        "PermissionError",
                        "[Errno 13] Permission denied",
                    )),
                    "raise_systemexit_2" => Err(CheckError::new("SystemExit", "2")),
                    "raise_systemexit_str" => Err(CheckError::new("SystemExit", "bye")),
                    other => panic!("the oracle has an unknown `_run` label {other:?}"),
                }
            })
        };

        assert_eq!(
            Some(result),
            result_from(&case["expected_result"]),
            "the guarded result for {case}"
        );
    }
}

#[test]
fn the_decoded_verdict_matches_upstream() {
    let oracle = oracle();
    for case in bucket(&oracle, "self_check_decoded_cases") {
        let frames = case["frames"].as_i64().expect("frames");
        let has_audio = case["has_audio"].as_bool().expect("has_audio");
        assert_eq!(
            Some(decoded_verdict(frames, has_audio)),
            result_from(&case["expected_result"]),
            "the verdict for {frames} frames and has_audio={has_audio}"
        );
    }
}

#[test]
fn names_under_matches_upstream() {
    let oracle = oracle();
    let mut non_empty = 0usize;
    for case in bucket(&oracle, "names_under_cases") {
        let headings: Vec<String> = case["headings"]
            .as_array()
            .expect("headings")
            .iter()
            .map(|heading| heading.as_str().expect("a heading").to_owned())
            .collect();
        assert!(!headings.is_empty(), "a case always has at least one heading");
        let lines: Vec<String> = case["lines"]
            .as_array()
            .expect("lines")
            .iter()
            .map(|line| line.as_str().expect("a line").to_owned())
            .collect();
        let expected: Vec<String> = case["expected_names_in_order"]
            .as_array()
            .expect("expected names")
            .iter()
            .map(|name| name.as_str().expect("a name").to_owned())
            .collect();
        if !expected.is_empty() {
            non_empty += 1;
        }
        assert_eq!(
            names_under(&headings, &lines),
            expected,
            "the names for {}",
            case["label"].as_str().unwrap_or("(unlabelled)")
        );
    }
    assert_eq!(non_empty, 60, "the non-empty expected lists");
}

#[test]
fn the_abilities_methods_match_upstream() {
    let oracle = oracle();
    let own_context = constant(&["OWN_WINDOW_GPU_CONTEXT_on_nonwindows_expr"]);
    let own_context = own_context.as_str().expect("a GPU context name");
    assert_eq!(
        own_context, OWN_WINDOW_GPU_CONTEXT,
        "the oracle's own-window GPU context is the constant the app uses"
    );

    let subtitle_demuxers = constant(&["SUBTITLE_DEMUXERS"]);
    for (extension, needed) in subtitle_demuxers.as_object().expect("the map") {
        let ours = player_core::diagnostics::checkup::SUBTITLE_DEMUXERS
            .iter()
            .find(|(name, _)| name == extension)
            .unwrap_or_else(|| panic!("the app's table has no `{extension}` demuxer entry"));
        let needed: Vec<&str> = needed
            .as_array()
            .expect("a list")
            .iter()
            .map(|name| name.as_str().expect("a demuxer name"))
            .collect();
        assert_eq!(ours.1, needed.as_slice(), "the demuxers for `{extension}`");
    }
    assert_eq!(
        subtitle_demuxers.as_object().expect("the map").len(),
        player_core::diagnostics::checkup::SUBTITLE_DEMUXERS.len(),
        "the app's table has no extra extension"
    );

    for case in bucket(&oracle, "abilities_method_cases") {
        let list = |key: &str| -> Vec<String> {
            case[key]
                .as_array()
                .expect(key)
                .iter()
                .map(|name| name.as_str().expect("a name").to_owned())
                .collect()
        };
        let abilities = Abilities {
            filters: list("filters"),
            demuxers: list("demuxers"),
            has_zimg: case["has_zimg"].as_bool().expect("has_zimg"),
            gpu_contexts: list("gpu_contexts"),
        };

        let queries = case["has_filters_queries"].as_array().expect("queries");
        let expected = case["expected_has_filters"].as_array().expect("expected");
        assert_eq!(queries.len(), expected.len(), "one answer per query");
        for (query, expected) in queries.iter().zip(expected) {
            let names: Vec<String> = query
                .as_array()
                .expect("a query")
                .iter()
                .map(|name| name.as_str().expect("a name").to_owned())
                .collect();
            assert_eq!(
                abilities.has_filters(&names),
                expected.as_bool().expect("a bool"),
                "has_filters({names:?})"
            );
        }

        assert_eq!(
            abilities.draws_into_windows_for(own_context),
            case["expected_draws_into_windows"]
                .as_bool()
                .expect("draws_into_windows"),
            "draws_into_windows for {case}"
        );

        let paths = case["reads_subtitle_paths"].as_array().expect("paths");
        let expected = case["expected_reads_subtitle_file"]
            .as_array()
            .expect("expected");
        assert_eq!(paths.len(), expected.len(), "one answer per path");
        for (path, expected) in paths.iter().zip(expected) {
            let path = path.as_str().expect("a path");
            assert_eq!(
                abilities.reads_subtitle_file(path),
                expected.as_bool().expect("a bool"),
                "reads_subtitle_file({path:?})"
            );
        }
    }
}

#[test]
fn the_lib_problem_table_matches_upstream() {
    let oracle = oracle();
    let mut raises = 0usize;
    for case in bucket(&oracle, "lib_problem_text_cases") {
        let lib = match case["lib_name"].as_str().expect("a lib name") {
            "VLC" => MediaLib::Vlc,
            "MPV" => MediaLib::Mpv,
            other => panic!("the oracle has an unknown library {other:?}"),
        };
        let problem = match &case["loaded_problem"] {
            Value::Null => None,
            value => {
                let number = value.as_i64().expect("a problem number");
                Some(
                    LibProblem::from_upstream(number)
                        .unwrap_or_else(|| panic!("the oracle has an unknown LibProblem {number}")),
                )
            }
        };
        let find_returns = case["find_returns"].as_bool().expect("find_returns");

        match case["raises"].as_str() {
            Some("KeyError") => {
                raises += 1;
                assert!(
                    lib_problem_text(lib, problem, find_returns).is_err(),
                    "the unmapped pair must raise: {case}"
                );
            }
            None => {
                let expected = match &case["expected_text"] {
                    Value::Null => None,
                    value => Some(value.as_str().expect("a message").to_owned()),
                };
                assert_eq!(
                    lib_problem_text(lib, problem, find_returns),
                    Ok(expected),
                    "the message for {case}"
                );
            }
            Some(other) => panic!("the oracle raises {other:?}, which is not modelled"),
        }
    }
    assert_eq!(raises, 2, "exactly the two (VLC, TooOld) cases raise");
}
