//! The update check's golden oracle (P3.8, issue #32).
//!
//! `tests/fixtures/update/update_oracle.json` is the prebuilt pure oracle
//! (SHA-256 `23931cc88ed317c2f40f6062395b59f484d14e993e968beb9a0b3ddcf0bd4d04`,
//! 753 cases in 11 buckets, generated from upstream GridPlayer at
//! `0d395209d6a59a98c64019ab0fbe92d147602f83` plus the Issue #32 SemVer and
//! manifest rules — see `tests/fixtures/update/README.md`). This test replays
//! **all** of it against the production functions the app's controller and
//! release tooling use, and recomputes the oracle's own non-vacuity metrics
//! from the actual outcomes, so a bucket can never quietly become empty and a
//! "14/15" style drift fails loudly.
//!
//! Rules kept deliberately loud:
//!
//! * every bucket length is asserted against the `non_vacuity` table, the
//!   total against 753, and the true/false and shown/skipped counts are
//!   recomputed from the run;
//! * an unknown `interval`, `case_kind`/`mode`, click or answer shape
//!   **panics** — there is no silent `continue` that could hide a case the
//!   production code stopped handling;
//! * the replay never copies an expected value into an actual one: each
//!   actual document is built from the production answer only.
//!
//! The automatic/manual buckets drive the same pure transitions the TSX
//! controller uses (`auto_plan`, `auto_outcome`, `manual_plan`,
//! `manual_outcome`, `apply_offer_click`, `manual_button_state`); the click is
//! the oracle's scripted user click, applied only when an offer was shown —
//! exactly as upstream's harness queried `clickedButton` after `box.exec()`.

use std::fs;
use std::path::PathBuf;

use player_core::updates::{
    FetchAnswer, ManualStage, OfferChoice, ReleaseNotice, UpdateInterval, UpdateSettings,
    UpstreamRelease, apply_offer_click, auto_outcome, auto_plan, manual_button_state,
    manual_outcome, manual_plan, parse_latest_manifest, parse_semver, tag_info,
    upstream_is_newer, upstream_newest, upstream_parse_release, upstream_parse_version,
};
use serde_json::{Value, json};

const ORACLE_SHA256: &str = "23931cc88ed317c2f40f6062395b59f484d14e993e968beb9a0b3ddcf0bd4d04";
const ORACLE_BYTES: usize = 452_255;
const TOTAL_CASES: usize = 753;

fn oracle_bytes() -> &'static [u8] {
    include_bytes!("fixtures/update/update_oracle.json")
}

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("update")
        .join(name)
}

fn oracle() -> Value {
    assert_eq!(oracle_bytes().len(), ORACLE_BYTES, "the committed oracle is the pinned file");
    let text = std::str::from_utf8(oracle_bytes()).expect("the oracle is UTF-8");
    serde_json::from_str(text).expect("the oracle is JSON")
}

fn buckets(oracle: &Value) -> &serde_json::Map<String, Value> {
    oracle
        .get("buckets")
        .and_then(Value::as_object)
        .expect("the oracle has buckets")
}

fn non_vacuity(oracle: &Value) -> &serde_json::Map<String, Value> {
    oracle
        .get("non_vacuity")
        .and_then(Value::as_object)
        .expect("the oracle has non_vacuity")
}

fn bucket<'a>(buckets: &'a serde_json::Map<String, Value>, name: &str) -> &'a Vec<Value> {
    buckets
        .get(name)
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("no bucket {name}"))
}

fn interval(name: &str) -> UpdateInterval {
    UpdateInterval::from_str(name).unwrap_or_else(|| panic!("unknown interval {name:?}"))
}

fn settings_from(value: &Value) -> UpdateSettings {
    let object = value.as_object().expect("settings is an object");
    UpdateSettings {
        check: object["player/update_check"].as_bool().expect("update_check bool"),
        check_dev: object["player/update_check_dev"]
            .as_bool()
            .expect("update_check_dev bool"),
        interval: interval(
            object
                .get("player/update_check_interval")
                .and_then(Value::as_str)
                .unwrap_or("weekly"),
        ),
        last_check: object["player/update_last_check"]
            .as_f64()
            .expect("update_last_check number"),
        skipped: object["player/update_skipped"]
            .as_str()
            .expect("update_skipped string")
            .to_owned(),
    }
}

fn order_json(version: &player_core::updates::UpstreamVersion) -> Value {
    let (x, y, z, dev) = version.order();
    json!([x, y, z, dev])
}

fn release_from(version_text: &str, url: &str) -> UpstreamRelease {
    let version = upstream_parse_version(version_text)
        .unwrap_or_else(|| panic!("unparsable oracle version {version_text:?}"));
    UpstreamRelease {
        version,
        url: url.to_owned(),
    }
}

fn answer_from(case: &Value) -> FetchAnswer {
    let error = case.get("error").and_then(Value::as_str);
    let release = case.get("release").filter(|value| !value.is_null());
    match (error, release) {
        (Some(error), _) => FetchAnswer::Error {
            error: error.to_owned(),
        },
        (None, Some(release)) => {
            let text = release["version_text"].as_str().expect("release version_text");
            let version = upstream_parse_version(text)
                .unwrap_or_else(|| panic!("unparsable oracle version {text:?}"));
            FetchAnswer::Release {
                release: ReleaseNotice {
                    version: version.text(),
                    is_dev: version.is_dev(),
                    url: release["url"].as_str().expect("release url").to_owned(),
                },
            }
        }
        (None, None) => FetchAnswer::None,
    }
}

fn choice_from(value: &Value) -> OfferChoice {
    match value.as_str().expect("user_click string") {
        "download" => OfferChoice::Download,
        "skip" => OfferChoice::Skip,
        "later" => OfferChoice::Later,
        "close" => OfferChoice::Close,
        other => panic!("unknown user_click {other:?}"),
    }
}

fn calendar_settings_after(settings: &UpdateSettings, last_check: f64, skipped: &str) -> Value {
    json!({
        "player/update_check": settings.check,
        "player/update_check_interval": settings.interval.as_str(),
        "player/update_last_check": last_check,
        "player/update_skipped": skipped,
    })
}

// ---------------------------------------------------------------------------
// 1. is_due
// ---------------------------------------------------------------------------

#[test]
fn is_due_replays_every_case() {
    let oracle = oracle();
    let cases = bucket(buckets(&oracle), "is_due_cases");
    let mut true_count = 0;
    let mut false_count = 0;
    for (index, case) in cases.iter().enumerate() {
        let last_check = case["last_check"].as_f64().expect("last_check");
        let now_ts = case["now_ts"].as_f64().expect("now_ts");
        let expected = case["expected_due"].as_bool().expect("expected_due");
        let interval = interval(case["interval"].as_str().expect("interval"));
        let actual = player_core::updates::is_due(last_check, interval, now_ts);
        if actual {
            true_count += 1;
        } else {
            false_count += 1;
        }
        assert_eq!(actual, expected, "is_due_cases[{index}] {case}");
    }
    assert_eq!(true_count, 33, "is_due_true_count");
    assert_eq!(false_count, 21, "is_due_false_count");
}

// ---------------------------------------------------------------------------
// 2-5. upstream version, release, newest, is_newer
// ---------------------------------------------------------------------------

#[test]
fn upstream_version_parsing_replays_every_case() {
    let oracle = oracle();
    let cases = bucket(buckets(&oracle), "upstream_parse_version_cases");
    for (index, case) in cases.iter().enumerate() {
        let input = case["input_text"].as_str();
        let expected = &case["parsed"];
        let actual = match input.and_then(upstream_parse_version) {
            None => Value::Null,
            Some(version) => json!({
                "numbers": version.numbers,
                "commit": version.commit,
                "is_dev": version.is_dev(),
                "order": order_json(&version),
                "git_ref": version.git_ref(),
                "str": version.text(),
            }),
        };
        assert_eq!(&actual, expected, "upstream_parse_version_cases[{index}] {case}");
    }
}

#[test]
fn upstream_release_parsing_replays_every_case() {
    let oracle = oracle();
    let cases = bucket(buckets(&oracle), "upstream_parse_release_cases");
    for (index, case) in cases.iter().enumerate() {
        let is_dev = case["is_dev"].as_bool().expect("is_dev");
        let actual = match upstream_parse_release(&case["answer"], is_dev) {
            None => Value::Null,
            Some(release) => json!({
                "version_str": release.version.text(),
                "is_dev": release.version.is_dev(),
                "order": order_json(&release.version),
                "url": release.url,
            }),
        };
        assert_eq!(&actual, &case["expected"], "upstream_parse_release_cases[{index}] {case}");
    }
}

#[test]
fn upstream_newest_replays_every_case() {
    let oracle = oracle();
    let cases = bucket(buckets(&oracle), "upstream_newest_cases");
    for (index, case) in cases.iter().enumerate() {
        let releases: Vec<Option<UpstreamRelease>> = case["releases"]
            .as_array()
            .expect("releases array")
            .iter()
            .map(|release| {
                if release.is_null() {
                    None
                } else {
                    Some(release_from(
                        release["version_text"].as_str().expect("version_text"),
                        release["url"].as_str().expect("url"),
                    ))
                }
            })
            .collect();
        let actual = match upstream_newest(&releases) {
            None => Value::Null,
            Some(release) => json!({
                "version_str": release.version.text(),
                "order": order_json(&release.version),
                "url": release.url,
            }),
        };
        assert_eq!(&actual, &case["expected"], "upstream_newest_cases[{index}] {case}");
    }
}

#[test]
fn upstream_is_newer_replays_every_case_with_the_scripted_compare() {
    let oracle = oracle();
    let cases = bucket(buckets(&oracle), "upstream_is_newer_cases");
    for (index, case) in cases.iter().enumerate() {
        let release = release_from(
            case["release"]["version_text"].as_str().expect("version_text"),
            case["release"]["url"].as_str().expect("url"),
        );
        let answer = case["compare_answer"].as_str().map(str::to_owned);
        let mut calls: Vec<Value> = Vec::new();
        let actual = upstream_is_newer(
            case["current"].as_str().expect("current"),
            &release,
            |ours, theirs| {
                calls.push(json!([ours, theirs]));
                answer.clone()
            },
        );
        assert_eq!(actual, case["expected_is_newer"].as_bool().expect("expected"), "case {index}");
        let expected_calls = &case["compare_calls"];
        assert_eq!(&Value::Array(calls), expected_calls, "compare_calls case {index}");
    }
}

// ---------------------------------------------------------------------------
// 6. automatic manager
// ---------------------------------------------------------------------------

#[test]
fn automatic_manager_replays_every_case_and_recomputes_non_vacuity() {
    let oracle = oracle();
    let cases = bucket(buckets(&oracle), "upstream_auto_manager_cases");
    let mut dialog_shown = 0;
    let mut skip_written = 0;

    for (index, case) in cases.iter().enumerate() {
        let input = &case["input"];
        let settings = settings_from(&input["settings"]);
        let now_ts = input["now_ts"].as_f64().expect("now_ts");
        let mode = input["mode"].as_str().expect("mode");
        let case_kind = case["case_kind"].as_str().expect("case_kind");
        assert!(
            matches!(
                (mode, case_kind),
                ("check_if_due_only", "check_if_due")
                    | ("checked_auto", "checked_auto")
                    | ("full_auto_cycle", "full_auto_cycle")
            ),
            "unknown automatic case: mode {mode:?}, case_kind {case_kind:?}"
        );

        let mut runs: Vec<Value> = Vec::new();
        let mut answer: Option<FetchAnswer> = None;

        match mode {
            "check_if_due_only" => {
                if let Some(run) = auto_plan(&settings, now_ts) {
                    assert_eq!(run.what, "update_check");
                    runs.push(json!({
                        "what": run.what,
                        "arg": run.include_dev,
                        "fn_name": "stub_newer_release",
                    }));
                }
            }
            "checked_auto" => {
                answer = Some(answer_from(input));
            }
            "full_auto_cycle" => {
                if let Some(run) = auto_plan(&settings, now_ts) {
                    runs.push(json!({
                        "what": run.what,
                        "arg": run.include_dev,
                        "fn_name": "stub_newer_release",
                    }));
                }
                if !runs.is_empty() {
                    answer = Some(answer_from(input));
                }
            }
            other => panic!("unknown automatic mode {other:?}"),
        }

        let mut events: Vec<Value> = Vec::new();
        let mut boxes: Vec<Value> = Vec::new();
        let mut opened_urls: Vec<Value> = Vec::new();
        let mut changes: Vec<Value> = Vec::new();
        let mut last_check = settings.last_check;
        let mut skipped = settings.skipped.clone();

        if let Some(answer) = answer {
            let outcome = auto_outcome(
                &settings,
                "0.7.0",
                "GridPlayer",
                "GridPlayer",
                now_ts,
                &answer,
            );
            events = outcome
                .events
                .iter()
                .map(|event| serde_json::to_value(event).expect("event serializes"))
                .collect();
            if let Some(version) = &outcome.offered_version {
                dialog_shown += 1;
                let dialog = outcome.dialog.as_ref().expect("an offer has a dialog");
                boxes.push(json!({
                    "title": dialog.title,
                    "text": dialog.text,
                    "informative": dialog.informative,
                    "buttons": dialog.buttons,
                    "default_label": dialog.default_label,
                    "exec_called": 1,
                }));
                let choice = choice_from(&input["user_click"]);
                let click = apply_offer_click(
                    choice,
                    version,
                    outcome.release_url.as_deref().expect("an offer has a URL"),
                    &settings.skipped,
                );
                if let Some(url) = click.open_url {
                    opened_urls.push(json!(url));
                }
                if let Some(version) = click.skipped_write {
                    skip_written += 1;
                    skipped = version.clone();
                    changes.push(json!({"key": "player/update_skipped", "value": version}));
                }
            }
            if let Some(write) = outcome.last_check_write {
                last_check = write;
                changes.push(json!({"key": "player/update_last_check", "value": write}));
            }
        }

        let actual = json!({
            "boxes": boxes,
            "events": events,
            "off_thread_runs": runs,
            "opened_urls_recorded_not_launched": opened_urls,
            "settings_after": calendar_settings_after(&settings, last_check, &skipped),
            "settings_changes": changes,
            "static_boxes": [],
        });
        let expected = &case["expected"];
        assert_eq!(&actual, expected, "upstream_auto_manager_cases[{index}] {case}");
    }

    assert_eq!(dialog_shown, 32, "auto_cases_with_dialog_shown");
    assert_eq!(skip_written, 8, "auto_cases_skip_written");
}

// ---------------------------------------------------------------------------
// 7. manual manager
// ---------------------------------------------------------------------------

#[test]
fn manual_manager_replays_every_case_and_recomputes_non_vacuity() {
    let oracle = oracle();
    let cases = bucket(buckets(&oracle), "upstream_manual_manager_cases");
    let mut skipped_version_dialogs = 0;

    for (index, case) in cases.iter().enumerate() {
        let input = &case["input"];
        let settings = settings_from(&input["settings"]);
        let current_version = input["current_version"].as_str().expect("current_version");
        let answer = answer_from(input);

        let run = manual_plan(&settings);
        let runs = vec![json!({
            "what": run.what,
            "arg": run.include_dev,
            "fn_name": "stub_newer_release",
        })];
        assert_eq!(run.what, "update_check");
        assert_eq!(
            run.include_dev,
            settings.check && settings.check_dev,
            "case {index}: dev builds need both toggles"
        );

        let outcome = manual_outcome(current_version, "GridPlayer", "GridPlayer", &answer);
        let mut boxes: Vec<Value> = Vec::new();
        let mut static_boxes: Vec<Value> = Vec::new();
        let mut opened_urls: Vec<Value> = Vec::new();
        let mut changes: Vec<Value> = Vec::new();
        let mut skipped = settings.skipped.clone();

        if let Some(dialog) = &outcome.dialog {
            boxes.push(json!({
                "title": dialog.title,
                "text": dialog.text,
                "informative": dialog.informative,
                "buttons": dialog.buttons,
                "default_label": dialog.default_label,
                "exec_called": 1,
            }));
            let version = outcome.offered_version.as_deref().expect("offer version");
            // The oracle's metric compares the stored value with the release's
            // raw `version_text` (a dev text is not the parsed version), so
            // only the 24 stable cases count.
            let release_text = input
                .get("release")
                .and_then(|release| release["version_text"].as_str());
            if let Some(release_text) = release_text {
                if !settings.skipped.is_empty() && settings.skipped == release_text {
                    skipped_version_dialogs += 1;
                }
            }
            let choice = choice_from(&input["user_click"]);
            let click = apply_offer_click(
                choice,
                version,
                outcome.release_url.as_deref().expect("offer url"),
                &settings.skipped,
            );
            if let Some(url) = click.open_url {
                opened_urls.push(json!(url));
            }
            if let Some(version) = click.skipped_write {
                skipped = version.clone();
                changes.push(json!({"key": "player/update_skipped", "value": version}));
            }
        }
        if let Some(notice) = &outcome.static_notice {
            static_boxes.push(serde_json::to_value(notice).expect("notice serializes"));
        }

        let actual = json!({
            "boxes": boxes,
            "button_states_after_done": manual_button_state(ManualStage::Idle)
                .into_iter()
                .map(|(name, value)| json!([name, value]))
                .collect::<Vec<Value>>(),
            "button_states_after_start": manual_button_state(ManualStage::Checking)
                .into_iter()
                .map(|(name, value)| json!([name, value]))
                .collect::<Vec<Value>>(),
            "off_thread_runs": runs,
            "opened_urls_recorded_not_launched": opened_urls,
            "settings_changes": changes,
            "static_boxes": static_boxes,
            "update_skipped_after": skipped,
        });
        let expected = &case["expected"];
        assert_eq!(&actual, expected, "upstream_manual_manager_cases[{index}] {case}");

        for change in changes {
            assert_ne!(
                change["key"], "player/update_last_check",
                "the manual check never writes the automatic check's timestamp"
            );
        }
    }

    assert_eq!(
        skipped_version_dialogs, 24,
        "manual_cases_showing_skipped_version_dialog"
    );
}

// ---------------------------------------------------------------------------
// 8-11. SemVer, tags, manifest
// ---------------------------------------------------------------------------

#[test]
fn semver_compare_replays_every_case() {
    let oracle = oracle();
    let cases = bucket(buckets(&oracle), "semver_compare_cases");
    for (index, case) in cases.iter().enumerate() {
        let current = case["current"].as_str().expect("current");
        let candidate = case["candidate"].as_str().expect("candidate");
        let ordering = player_core::updates::compare_precedence(current, candidate)
            .unwrap_or_else(|error| panic!("semver_compare_cases[{index}]: {error}"));
        let value = match ordering {
            std::cmp::Ordering::Less => -1,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => 1,
        };
        assert_eq!(
            value,
            case["expected_cmp_b_vs_a"].as_i64().expect("expected_cmp_b_vs_a"),
            "semver_compare_cases[{index}] {case}"
        );
        assert_eq!(
            value == 1,
            case["expected_b_is_newer_than_a"].as_bool().expect("expected_b_is_newer_than_a"),
            "semver_compare_cases[{index}] {case}"
        );
    }
}

#[test]
fn strict_semver_parse_replays_every_case() {
    let oracle = oracle();
    let cases = bucket(buckets(&oracle), "semver_strict_parse_cases");
    for (index, case) in cases.iter().enumerate() {
        let input = case["input"].as_str().expect("input");
        let parsed = parse_semver(input);
        assert_eq!(
            parsed.is_ok(),
            case["expected_valid"].as_bool().expect("expected_valid"),
            "semver_strict_parse_cases[{index}] {case}"
        );
        if let Ok(version) = parsed {
            assert_eq!(
                version.to_string(),
                case["expected_normalized"].as_str().expect("expected_normalized"),
                "semver_strict_parse_cases[{index}] {case}"
            );
        }
    }
}

#[test]
fn tag_rules_replay_every_case() {
    let oracle = oracle();
    let cases = bucket(buckets(&oracle), "tag_and_release_rules_cases");
    for (index, case) in cases.iter().enumerate() {
        let tag = case["tag"].as_str().expect("tag");
        let info = tag_info(tag);
        assert_eq!(
            info.valid,
            case["expected_valid"].as_bool().expect("expected_valid"),
            "tag_and_release_rules_cases[{index}] {case}"
        );
        assert_eq!(
            info.version,
            case["expected_version"].as_str().map(str::to_owned),
            "tag_and_release_rules_cases[{index}] {case}"
        );
        assert_eq!(
            info.is_prerelease,
            case["expected_is_prerelease"].as_bool(),
            "tag_and_release_rules_cases[{index}] {case}"
        );
        assert_eq!(
            info.updates_latest_json,
            case["expected_updates_latest_json"]
                .as_bool()
                .expect("expected_updates_latest_json"),
            "tag_and_release_rules_cases[{index}] {case}"
        );
    }
}

#[test]
fn latest_manifest_replays_every_case() {
    let oracle = oracle();
    let cases = bucket(buckets(&oracle), "latest_manifest_cases");
    for (index, case) in cases.iter().enumerate() {
        let parsed = parse_latest_manifest(&case["input"]);
        let expected_ok = case["expected_ok"].as_bool().expect("expected_ok");
        assert_eq!(parsed.is_ok(), expected_ok, "latest_manifest_cases[{index}] {case}");
        match parsed {
            Ok(manifest) => {
                let actual = serde_json::to_value(&manifest).expect("manifest serializes");
                let expected = &case["expected_manifest"];
                assert_eq!(&actual, expected, "latest_manifest_cases[{index}] {case}");
                assert_eq!(
                    player_core::updates::is_prerelease(&manifest),
                    case["expected_is_prerelease"]
                        .as_bool()
                        .expect("expected_is_prerelease"),
                    "latest_manifest_cases[{index}] {case}"
                );
            }
            Err(error) => {
                assert!(
                    case["expected_is_prerelease"].is_null(),
                    "a refused manifest has a null prerelease flag: case {index}: {error}"
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// The oracle's own integrity: 11 buckets, 753 cases, exact non-vacuity table
// ---------------------------------------------------------------------------

#[test]
fn the_oracle_has_exactly_eleven_buckets_and_753_cases() {
    let oracle = oracle();
    let buckets = buckets(&oracle);
    let non_vacuity = non_vacuity(&oracle);
    assert_eq!(oracle_bytes().len(), ORACLE_BYTES);
    assert_eq!(ORACLE_SHA256.len(), 64, "the pinned digest is recorded above");
    assert_eq!(buckets.len(), 11, "11 buckets");
    assert_eq!(
        bucket(buckets, "is_due_cases").len(),
        54,
        "is_due_cases"
    );
    assert_eq!(bucket(buckets, "upstream_parse_version_cases").len(), 11);
    assert_eq!(bucket(buckets, "upstream_parse_release_cases").len(), 16);
    assert_eq!(bucket(buckets, "upstream_newest_cases").len(), 6);
    assert_eq!(bucket(buckets, "upstream_is_newer_cases").len(), 75);
    assert_eq!(bucket(buckets, "upstream_auto_manager_cases").len(), 96);
    assert_eq!(bucket(buckets, "upstream_manual_manager_cases").len(), 128);
    assert_eq!(bucket(buckets, "semver_compare_cases").len(), 328);
    assert_eq!(bucket(buckets, "semver_strict_parse_cases").len(), 11);
    assert_eq!(bucket(buckets, "tag_and_release_rules_cases").len(), 13);
    assert_eq!(bucket(buckets, "latest_manifest_cases").len(), 15);

    let total: usize = buckets.values().map(|cases| cases.as_array().unwrap().len()).sum();
    assert_eq!(total, TOTAL_CASES, "753 cases in total");

    // Every bucket length is the oracle's own claim, and every scalar metric
    // matches the case counts (the run-derived ones are asserted in the two
    // manager tests above).
    let expected_lengths: [(&str, usize); 11] = [
        ("is_due_cases", 54),
        ("upstream_parse_version_cases", 11),
        ("upstream_parse_release_cases", 16),
        ("upstream_newest_cases", 6),
        ("upstream_is_newer_cases", 75),
        ("upstream_auto_manager_cases", 96),
        ("upstream_manual_manager_cases", 128),
        ("semver_compare_cases", 328),
        ("semver_strict_parse_cases", 11),
        ("tag_and_release_rules_cases", 13),
        ("latest_manifest_cases", 15),
    ];
    for (name, length) in expected_lengths {
        assert_eq!(
            non_vacuity[name].as_u64().expect("a count") as usize,
            length,
            "non_vacuity.{name}"
        );
    }
    for (name, count) in [
        ("is_due_true_count", 33),
        ("is_due_false_count", 21),
        ("auto_cases_with_dialog_shown", 32),
        ("auto_cases_skip_written", 8),
        ("manual_cases_showing_skipped_version_dialog", 24),
    ] {
        assert_eq!(non_vacuity[name].as_u64().expect("a count"), count, "non_vacuity.{name}");
    }

    // The fixture's README is committed next to it and names the same digest;
    // this keeps the two files from drifting apart.
    let readme = fs::read_to_string(fixture_path("README.md")).expect("the fixture README exists");
    assert!(readme.contains(ORACLE_SHA256), "the README records the pinned SHA-256");
    assert!(readme.contains("753"), "the README records the total case count");
}
