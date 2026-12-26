//! The `Updates` nshm: the update check's pure answers for the TSX shell.
//!
//! It is **stateless** like the other policy modules: the persisted
//! `player/update_*` keys go through the existing `SettingsStore` handle
//! (#15), whose schema now accepts them, and the network call is TSX's
//! (`fetch` behind an injected port), so every member here is a pure function
//! of its arguments. That is what lets a pure headless `nsh test` call the
//! real module with zero network, zero browser and zero user settings.
//!
//! | member | what it answers |
//! |---|---|
//! | `settingKeys()` | the five `player/update_*` keys the check persists |
//! | `delayMs()` | the startup delay before the first automatic check |
//! | `semverCompare(a, b)` | SemVer **precedence** ordering of two versions |
//! | `isNewer(current, candidate)` | whether `candidate` is a newer release |
//! | `parseManifest(json)` | `latest.json` validated (version/tag/URL/SHA-256 rules) |
//! | `isDue(lastCheck, interval, now)` | upstream's due rule, in integer microseconds |
//! | `autoPlan(settingsJson, now)` | whether an automatic check runs, and its dev flag |
//! | `autoOutcome(settingsJson, currentVersion, appName, brandName, now, answerJson)` | the automatic check's log lines, `last_check` write and offer |
//! | `manualPlan(settingsJson)` | the manual check's run, with its dev flag |
//! | `manualButtonState(checking)` | the manual button's `[["enabled", …], ["text", …]]` |
//! | `manualOutcome(currentVersion, appName, brandName, answerJson)` | the manual check's offer or one-line notice |
//! | `applyOfferClick(choice, version, releaseUrl, skippedBefore)` | what a clicked button opens or persists |
//! | `offerable(manifestJson, currentVersion, allowPrerelease)` | whether this app should offer the manifest |
//!
//! Every answer is a JSON envelope (`{"ok": true, …}` / `{"ok": false,
//! "error": …}`), never an exception, so a bad stored setting or a malformed
//! manifest becomes a polite message instead of a crashed render.

use nsh_core::prelude::*;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::manifest::{LatestManifest, parse_latest_manifest};
use super::policy::{
    AUTO_CHECK_DELAY_MS, AutoOutcome, FetchAnswer, ManualOutcome, ManualStage, OfferChoice,
    UpdateSettings, apply_offer_click, auto_outcome, auto_plan, manual_button_state, manual_outcome,
    manual_plan, offerable,
};
use super::version::{UpdateInterval, compare_precedence, is_due, is_newer, parse_semver, tag_info};

/// A failure envelope: never an exception across the bridge.
fn failure(error: impl Into<String>) -> String {
    json!({ "ok": false, "error": error.into() }).to_string()
}

/// Deserialize a JSON argument, with the caller's field named in the error.
fn parse_arg<T: DeserializeOwned>(text: &str, what: &str) -> Result<T, String> {
    serde_json::from_str(text).map_err(|error| format!("{what} is not valid JSON: {error}"))
}

/// Serialize a successful answer.
fn ok(value: Value) -> String {
    let mut object = serde_json::Map::new();
    object.insert("ok".to_owned(), Value::Bool(true));
    if let Value::Object(fields) = value {
        object.extend(fields);
    }
    Value::Object(object).to_string()
}

/// The update check's TSX-facing module.
#[module]
pub struct Updates;

#[module]
impl Updates {
    /// The five settings keys the update check reads and writes.
    pub fn setting_keys() -> String {
        ok(json!({
            "keys": [
                "player/update_check",
                "player/update_check_dev",
                "player/update_check_interval",
                "player/update_last_check",
                "player/update_skipped",
            ],
            "intervals": UpdateInterval::ALL.iter().map(|interval| interval.as_str()).collect::<Vec<_>>(),
        }))
    }

    /// The startup delay before the first automatic check, in milliseconds.
    pub fn delay_ms() -> String {
        ok(json!({ "delay_ms": AUTO_CHECK_DELAY_MS }))
    }

    /// The interval in milliseconds, for the shell's repeat timer (the due
    /// gate itself is [`Updates::is_due`], which stays authoritative).
    pub fn interval_ms(interval: String) -> String {
        let Some(interval) = UpdateInterval::from_str(&interval) else {
            return failure(format!(
                "not an update interval: {interval:?} (expected \"daily\", \"weekly\" or \"monthly\")"
            ));
        };
        ok(json!({ "interval_ms": (interval.seconds() * 1000.0) as u64 }))
    }

    /// Compare two releases by SemVer precedence, answering the ordering of
    /// `b` relative to `a`: `-1` (`b` older), `0` (equal) or `1` (`b` newer),
    /// with the normalized versions when both parse.
    pub fn semver_compare(a: String, b: String) -> String {
        match compare_precedence(&b, &a) {
            Ok(ordering) => {
                let value = match ordering {
                    std::cmp::Ordering::Less => -1,
                    std::cmp::Ordering::Equal => 0,
                    std::cmp::Ordering::Greater => 1,
                };
                ok(json!({
                    "ordering": value,
                    "a": parse_semver(&a).map(|version| version.to_string()).unwrap_or(a),
                    "b": parse_semver(&b).map(|version| version.to_string()).unwrap_or(b),
                }))
            }
            Err(error) => failure(error),
        }
    }

    /// Whether `candidate` is a newer release than `current` by SemVer
    /// precedence. Equal versions and an older candidate are `false`.
    pub fn is_newer(current: String, candidate: String) -> String {
        match is_newer(&current, &candidate) {
            Ok(newer) => ok(json!({ "newer": newer })),
            Err(error) => failure(error),
        }
    }

    /// Parse and validate a `latest.json` document. A malformed manifest is a
    /// failure with the first broken rule, never a partially accepted update.
    pub fn parse_manifest(json_text: String) -> String {
        let value: Value = match serde_json::from_str(&json_text) {
            Ok(value) => value,
            Err(error) => return failure(format!("latest.json is not valid JSON: {error}")),
        };
        match parse_latest_manifest(&value) {
            Ok(manifest) => {
                let prerelease = super::manifest::is_prerelease(&manifest);
                ok(json!({ "manifest": manifest, "is_prerelease": prerelease }))
            }
            Err(error) => failure(error),
        }
    }

    /// Whether an automatic check is due, by upstream's rule and the schema's
    /// interval values. An unknown interval is a failure, not a guess.
    pub fn is_due(last_check: f64, interval: String, now_ts: f64) -> String {
        let Some(interval) = UpdateInterval::from_str(&interval) else {
            return failure(format!(
                "not an update interval: {interval:?} (expected \"daily\", \"weekly\" or \"monthly\")"
            ));
        };
        ok(json!({ "due": is_due(last_check, interval, now_ts) }))
    }

    /// Whether an automatic check runs now (`null` when it does not), and with
    /// which dev-build flag.
    pub fn auto_plan(settings_json: String, now_ts: f64) -> String {
        let settings: UpdateSettings = match parse_arg(&settings_json, "settings_json") {
            Ok(settings) => settings,
            Err(error) => return failure(error),
        };
        ok(json!({ "run": auto_plan(&settings, now_ts) }))
    }

    /// The automatic check's answer as settings writes, log lines and at most
    /// one offer. `answer_json` is `{"kind":"release","release":{…}}`,
    /// `{"kind":"none"}` or `{"kind":"error","error":"…"}`.
    pub fn auto_outcome(
        settings_json: String,
        current_version: String,
        app_name: String,
        brand_name: String,
        now_ts: f64,
        answer_json: String,
    ) -> String {
        let settings: UpdateSettings = match parse_arg(&settings_json, "settings_json") {
            Ok(settings) => settings,
            Err(error) => return failure(error),
        };
        let answer: FetchAnswer = match parse_arg(&answer_json, "answer_json") {
            Ok(answer) => answer,
            Err(error) => return failure(error),
        };
        let outcome: AutoOutcome = auto_outcome(
            &settings,
            &current_version,
            &app_name,
            &brand_name,
            now_ts,
            &answer,
        );
        ok(json!({ "outcome": outcome }))
    }

    /// The manual check's run: always scheduled, dev builds only when both
    /// toggles are on.
    pub fn manual_plan(settings_json: String) -> String {
        let settings: UpdateSettings = match parse_arg(&settings_json, "settings_json") {
            Ok(settings) => settings,
            Err(error) => return failure(error),
        };
        ok(json!({ "run": manual_plan(&settings) }))
    }

    /// The manual check button's state pairs, as the UI tests compare them.
    pub fn manual_button_state(checking: bool) -> String {
        let stage = if checking {
            ManualStage::Checking
        } else {
            ManualStage::Idle
        };
        ok(json!({ "state": manual_button_state(stage) }))
    }

    /// The manual check's answer: an offer (also for a skipped version), an
    /// up-to-date notice, or a polite failure.
    pub fn manual_outcome(
        current_version: String,
        app_name: String,
        brand_name: String,
        answer_json: String,
    ) -> String {
        let answer: FetchAnswer = match parse_arg(&answer_json, "answer_json") {
            Ok(answer) => answer,
            Err(error) => return failure(error),
        };
        let outcome: ManualOutcome =
            manual_outcome(&current_version, &app_name, &brand_name, &answer);
        ok(json!({ "outcome": outcome }))
    }

    /// What pressing a button of an offer does: `Download` opens the release
    /// page, `Skip` persists the version, `Later`/`Close` write nothing.
    pub fn apply_offer_click(
        choice: String,
        offered_version: String,
        release_url: String,
        skipped_before: String,
    ) -> String {
        let choice = match choice.as_str() {
            "download" => OfferChoice::Download,
            "skip" => OfferChoice::Skip,
            "later" => OfferChoice::Later,
            "close" => OfferChoice::Close,
            other => {
                return failure(format!(
                    "not an offer choice: {other:?} (expected \"download\", \"skip\", \"later\" or \"close\")"
                ));
            }
        };
        let outcome = apply_offer_click(choice, &offered_version, &release_url, &skipped_before);
        ok(json!({ "outcome": outcome }))
    }

    /// Whether this app should offer a validated manifest: newer by SemVer,
    /// and a prerelease only with the dev opt-in.
    pub fn offerable(
        manifest_json: String,
        current_version: String,
        allow_prerelease: bool,
    ) -> String {
        let manifest: LatestManifest = match parse_arg(&manifest_json, "manifest_json") {
            Ok(manifest) => manifest,
            Err(error) => return failure(error),
        };
        match offerable(&manifest, &current_version, allow_prerelease) {
            Ok(offer) => ok(json!({ "offerable": offer })),
            Err(error) => failure(error),
        }
    }

    /// What a release tag means: the bare version, its prerelease kind, and
    /// whether it may publish `latest.json` (the release job's rule, mirrored
    /// here so the UI and the workflow agree).
    pub fn tag_info(tag: String) -> String {
        let info = tag_info(&tag);
        ok(json!({
            "valid": info.valid,
            "version": info.version,
            "is_prerelease": info.is_prerelease,
            "updates_latest_json": info.updates_latest_json,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings_json() -> String {
        json!({
            "check": true,
            "check_dev": false,
            "interval": "weekly",
            "last_check": 0.0,
            "skipped": ""
        })
        .to_string()
    }

    fn parse(text: &str) -> Value {
        serde_json::from_str(text).expect("the bridge answers JSON")
    }

    #[test]
    fn semver_envelopes_carry_the_precedence_order() {
        let answer = parse(&Updates::semver_compare("0.1.10".to_owned(), "0.2.0".to_owned()));
        assert_eq!(answer["ok"], true);
        assert_eq!(answer["ordering"], 1, "the second argument is the newer one");
        let answer = parse(&Updates::semver_compare("0.2.0".to_owned(), "0.1.10".to_owned()));
        assert_eq!(answer["ordering"], -1);
        let answer = parse(&Updates::is_newer("0.2.0".to_owned(), "0.2.0-rc.1".to_owned()));
        assert_eq!(answer["newer"], false);
        let answer = parse(&Updates::is_newer("v0.2.0".to_owned(), "0.3.0".to_owned()));
        assert_eq!(answer["ok"], false);
    }

    #[test]
    fn the_manifest_envelope_rejects_and_validates() {
        let good = json!({
            "version": "0.2.0",
            "tag": "v0.2.0",
            "notes_url": "https://example.invalid/tag",
            "macos_arm64": {"url": "https://example.invalid/x.dmg", "sha256": "a".repeat(64)}
        })
        .to_string();
        let answer = parse(&Updates::parse_manifest(good));
        assert_eq!(answer["ok"], true);
        assert_eq!(answer["manifest"]["version"], "0.2.0");
        assert_eq!(answer["is_prerelease"], false);

        let bad = parse(&Updates::parse_manifest("{\"version\":\"v0.2.0\"}".to_owned()));
        assert_eq!(bad["ok"], false);
        assert!(bad["error"].as_str().is_some());
    }

    #[test]
    fn plans_and_outcomes_expose_the_policy() {
        let plan = parse(&Updates::auto_plan(settings_json(), 1_700_000_000.0));
        assert_eq!(plan["run"]["what"], "update_check");
        assert_eq!(plan["run"]["include_dev"], false);

        let recent = json!({
            "check": true,
            "check_dev": false,
            "interval": "weekly",
            "last_check": 1_700_000_000.0,
            "skipped": ""
        })
        .to_string();
        let not_due = parse(&Updates::auto_plan(recent, 1_700_000_000.0));
        assert_eq!(not_due["run"], Value::Null);

        let answer = json!({"kind": "error", "error": "boom"}).to_string();
        let outcome = parse(&Updates::auto_outcome(
            settings_json(),
            "0.7.0".to_owned(),
            "NativePlayer".to_owned(),
            "NativePlayer".to_owned(),
            1_700_000_500.0,
            answer,
        ));
        assert_eq!(outcome["outcome"]["last_check_write"], Value::Null);
        assert_eq!(outcome["outcome"]["events"][0]["kind"], "log_failure");

        let buttons = parse(&Updates::manual_button_state(true));
        assert_eq!(buttons["state"], json!([["enabled", false], ["text", "Checking..."]]));
    }

    #[test]
    fn click_and_tag_helpers_answer_successfully() {
        let click = parse(&Updates::apply_offer_click(
            "skip".to_owned(),
            "0.8.0".to_owned(),
            "https://example.invalid".to_owned(),
            String::new(),
        ));
        assert_eq!(click["outcome"]["skipped_write"], "0.8.0");
        assert_eq!(click["outcome"]["open_url"], Value::Null);

        let info = parse(&Updates::tag_info("v0.2.0-rc.1".to_owned()));
        assert_eq!(info["valid"], true);
        assert_eq!(info["is_prerelease"], true);
        assert_eq!(info["updates_latest_json"], false);
    }

    #[test]
    fn unknown_intervals_are_failures_not_guesses() {
        let answer = parse(&Updates::is_due(0.0, "never".to_owned(), 1.0));
        assert_eq!(answer["ok"], false);
        assert!(answer["error"].as_str().unwrap().contains("not an update interval"));
    }
}
