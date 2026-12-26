//! The `latest.json` schema and release-rule tests (P3.8, issue #32).
//!
//! These cover what the oracle does not: that the **release tooling's** actual
//! output parses with the production validator (the committed
//! `latest_manifest_example.json` is written by
//! `scripts/generate_update_manifest.py`, so the Python generator and the Rust
//! parser are proven to agree on one real document), the four SemVer examples
//! the issue names, and the stable/prerelease channel rule the release
//! workflow follows.
//!
//! Everything is pure: no file outside the test fixture, no network, no
//! browser, no libmpv.

use player_core::updates::{
    LatestManifest, OfferChoice, ReleaseNotice, UP_TO_DATE_TEXT, UpdateEvent, UpdateInterval,
    UpdateSettings, apply_offer_click, auto_outcome, auto_plan, compare_precedence, is_due,
    is_newer, is_prerelease, is_sha256_hex, manual_outcome, offerable, parse_latest_manifest,
    parse_semver, tag_info,
};
use serde_json::{Value, json};

const GENERATED_MANIFEST: &str =
    include_str!("fixtures/update/latest_manifest_example.json");

fn parsed_generated() -> LatestManifest {
    let value: Value = serde_json::from_str(GENERATED_MANIFEST).expect("the example is JSON");
    parse_latest_manifest(&value).expect("the release generator's output parses")
}

#[test]
fn the_release_generators_output_parses_and_is_offerable() {
    let manifest = parsed_generated();
    assert_eq!(manifest.version, "0.2.0");
    assert_eq!(manifest.tag, "v0.2.0");
    assert_eq!(
        manifest.notes_url,
        "https://github.com/Wade11s/native-player/releases/tag/v0.2.0"
    );
    assert_eq!(
        manifest.macos_arm64.url,
        "https://github.com/Wade11s/native-player/releases/download/v0.2.0/NativePlayer-0.2.0-arm64.dmg"
    );
    assert!(is_sha256_hex(&manifest.macos_arm64.sha256));
    assert!(!is_prerelease(&manifest));
    assert_eq!(manifest.notes.as_deref(), Some("Initial NativePlayer release."));
    assert!(offerable(&manifest, "0.1.0", false).unwrap());
    assert!(!offerable(&manifest, "0.2.0", false).unwrap());
    assert!(!offerable(&manifest, "0.3.0", false).unwrap());
}

#[test]
fn the_four_issue_semver_examples_hold() {
    assert!(is_newer("0.1.10", "0.2.0").unwrap());
    assert!(is_newer("0.99.99", "1.0.0").unwrap());
    assert!(is_newer("0.2.0-rc.1", "0.2.0").unwrap());
    assert!(!is_newer("0.2.0", "0.2.0").unwrap(), "equal is not an update");
    assert_eq!(compare_precedence("0.2.0-rc.1", "0.2.0").unwrap(), std::cmp::Ordering::Less);
    assert_eq!(compare_precedence("2.0.0+build.1", "2.0.0").unwrap(), std::cmp::Ordering::Equal);
}

#[test]
fn a_prerelease_manifest_is_not_offered_as_a_stable_update() {
    let mut value = serde_json::from_str::<Value>(GENERATED_MANIFEST).expect("JSON");
    value["version"] = json!("0.2.0-rc.1");
    value["tag"] = json!("v0.2.0-rc.1");
    let manifest = parse_latest_manifest(&value).expect("an rc manifest is valid");
    assert!(is_prerelease(&manifest));
    assert!(!offerable(&manifest, "0.1.0", false).unwrap());
    assert!(offerable(&manifest, "0.1.0", true).unwrap());
}

#[test]
fn the_release_workflow_rule_is_stable_only() {
    let stable = tag_info("v0.2.0");
    assert!(stable.valid && stable.updates_latest_json && stable.is_prerelease == Some(false));
    let rc = tag_info("v0.2.0-rc.1");
    assert!(rc.valid && !rc.updates_latest_json && rc.is_prerelease == Some(true));
    let invalid = tag_info("vv0.2.0");
    assert!(!invalid.valid && !invalid.updates_latest_json && invalid.is_prerelease.is_none());
}

#[test]
fn the_automatic_gate_and_the_skip_rule_stay_in_step() {
    let settings = UpdateSettings {
        check: false,
        check_dev: true,
        interval: UpdateInterval::Monthly,
        last_check: 0.0,
        skipped: String::new(),
    };
    assert!(auto_plan(&settings, 1_700_000_000.0).is_none(), "default is opt-in");
    let enabled = UpdateSettings {
        check: true,
        ..settings.clone()
    };
    assert!(auto_plan(&enabled, 1_700_000_000.0).is_some());
    assert!(is_due(0.0, UpdateInterval::Monthly, 1_700_000_000.0));

    let skipped = UpdateSettings {
        skipped: "0.2.0".to_owned(),
        ..enabled
    };
    let answer = player_core::updates::FetchAnswer::Release {
        release: ReleaseNotice {
            version: "0.2.0".to_owned(),
            is_dev: false,
            url: "https://github.com/Wade11s/native-player/releases/tag/v0.2.0".to_owned(),
        },
    };
    let auto = auto_outcome(&skipped, "0.1.0", "NativePlayer", "NativePlayer", 1_700_000_500.0, &answer);
    assert!(auto.dialog.is_none(), "the automatic check suppresses a skipped version");
    assert!(matches!(auto.events[0], UpdateEvent::LogDebug { .. }));
    assert_eq!(auto.last_check_write, Some(1_700_000_500.0));

    let manual = manual_outcome("0.1.0", "NativePlayer", "NativePlayer", &answer);
    assert!(manual.dialog.is_some(), "the manual check still offers it");

    let up_to_date = manual_outcome(
        "0.1.0",
        "NativePlayer",
        "NativePlayer",
        &player_core::updates::FetchAnswer::None,
    );
    assert_eq!(up_to_date.static_notice.unwrap().text, UP_TO_DATE_TEXT);
}

#[test]
fn skipping_persists_exactly_the_offered_version() {
    let click = apply_offer_click(OfferChoice::Skip, "0.2.0", "https://example.invalid", "");
    assert_eq!(click.skipped_write.as_deref(), Some("0.2.0"));
    assert_eq!(click.open_url, None);
    // An invalid version can never become a stored skip value.
    assert!(parse_semver("0.2.0").is_ok());
    assert!(parse_semver("v0.2.0").is_err());
}
