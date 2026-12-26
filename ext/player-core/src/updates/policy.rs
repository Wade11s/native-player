//! The update check's pure policy (P3.8, issue #32).
//!
//! Every decision the update UI makes is a function of plain values here, and
//! the TSX controller only performs the effects: read settings, run
//! `auto_plan`, fetch the manifest, hand the answer to `auto_outcome`, write
//! the returned settings and draw the returned banner/dialog. That split is
//! what makes the golden oracle replay the **production** transitions rather
//! than a test-only copy, and it is why no policy branch lives in TSX.
//!
//! # Two answer shapes, one click model
//!
//! The upstream GridPlayer flow (the 96 + 128 oracle cases) showed a blocking
//! message box with `Download` / `Skip This Version` / `Later` and reacted to
//! the clicked button. This app shows the same offer as a **non-modal banner**
//! for automatic checks and a themed dialog for manual ones, but the decisions
//! are identical: which version is offered, when it is suppressed, what
//! writing "Skip This Version" does, what "Download" opens. [`apply_offer_click`]
//! is that one click model for both, so the oracle's click cases and the
//! banner/dialog tests exercise the same function.
//!
//! # Rules the oracle pins (and the tests recompute)
//!
//! * the automatic check runs only when `player/update_check` is on **and**
//!   [`is_due`](super::version::is_due) says so; it asks for dev builds when
//!   `player/update_check_dev` is on;
//! * a network failure is log-only: no settings write (so the next start
//!   retries), no banner, no dialog;
//! * a successful check always records `player/update_last_check`;
//! * a version the user skipped is not offered again by the automatic check
//!   (debug log), but a manual check always shows it;
//! * the manual check ignores the automatic toggle, the interval and the
//!   skipped version, and asks for dev builds only when both toggles are on.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::manifest::{LatestManifest, is_prerelease};
use super::version::{UpdateInterval, is_due, is_newer};

/// The default app name in dialog titles (`nsh.json` `"name"`).
pub const APP_NAME: &str = "NativePlayer";
/// The default brand in the offer text (`nsh.json` `"name"`).
pub const BRAND_NAME: &str = "NativePlayer";

/// The startup delay before the first automatic check, in milliseconds
/// (upstream's `5000`). The controller's scheduler is injected, so tests never
/// wait for it.
pub const AUTO_CHECK_DELAY_MS: u64 = 5_000;

/// The background work item both checks schedule (upstream's `update_check`).
pub const UPDATE_CHECK_TASK: &str = "update_check";

/// The log label a failed check records (upstream's).
pub const FAILURE_LABEL: &str = "Update check failed";

/// The file-check fallback text when a manifest is not newer.
pub const UP_TO_DATE_TEXT: &str = "You have the latest version";

/// The three offer buttons, in upstream's order.
pub const OFFER_BUTTONS: [&str; 3] = ["Download", "Skip This Version", "Later"];

/// The offer's default button.
pub const OFFER_DEFAULT: &str = "Download";

/// The auto-check settings snapshot the policy reads (upstream's five
/// `player/update_*` keys, typed).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpdateSettings {
    /// `player/update_check`: automatic checks on.
    pub check: bool,
    /// `player/update_check_dev`: include dev builds.
    pub check_dev: bool,
    /// `player/update_check_interval`.
    pub interval: UpdateInterval,
    /// `player/update_last_check`, Unix seconds (UTF: the default `0.0`).
    pub last_check: f64,
    /// `player/update_skipped`: the version the user skipped.
    pub skipped: String,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        Self {
            check: false,
            check_dev: false,
            interval: UpdateInterval::Weekly,
            last_check: 0.0,
            skipped: String::new(),
        }
    }
}

/// A release the check found, already parsed (`x.y.z` for a release,
/// `x.y.z.dev.<hex>` for a dev build).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseNotice {
    /// The version string the notice names.
    pub version: String,
    /// Whether it is a dev build.
    pub is_dev: bool,
    /// The release page (or download) URL "Download" opens.
    pub url: String,
}

/// What a check fetched: a release, nothing newer, or a failure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FetchAnswer {
    /// A release was found.
    Release {
        /// The parsed release.
        release: ReleaseNotice,
    },
    /// The check succeeded and nothing newer exists.
    None,
    /// The check failed (network, timeout, malformed answer).
    Error {
        /// A short reason for the log (and the manual dialog).
        error: String,
    },
}

/// One structured log line, as the oracle records them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UpdateEvent {
    /// An informational line ("Version 0.8.0 is out").
    LogInfo {
        /// The message.
        message: String,
    },
    /// A debug line ("No newer version out", "Version …, skipped").
    LogDebug {
        /// The message.
        message: String,
    },
    /// A failed check: never shown to the user by an automatic check.
    LogFailure {
        /// The log label.
        label: String,
        /// The reason.
        error: String,
    },
}

/// The offer as a dialog: upstream's `show_update` message box, which the app
/// renders with its own themed dialog. The strings are the policy's so the UI
/// cannot drift from the tested text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoticeDialog {
    /// The window title (the app name).
    pub title: String,
    /// "{brand} {version} is out" / "Development build {version} is out".
    pub text: String,
    /// "You have {current_version}."
    pub informative: String,
    /// The buttons, in order.
    pub buttons: Vec<String>,
    /// The default button.
    pub default_label: String,
}

/// A one-line notice with no buttons (up to date, or a failure).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaticNotice {
    /// `"warning"` or `"information"`.
    pub kind: String,
    /// The window title (the app name).
    pub title: String,
    /// The message line.
    pub text: String,
    /// The detail line (the version, or the failure reason).
    pub info: String,
}

/// One scheduled background check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckRun {
    /// The task name (`update_check`).
    pub what: String,
    /// Whether dev builds are requested.
    pub include_dev: bool,
}

/// What the automatic check produced.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AutoOutcome {
    /// The log lines, in order.
    pub events: Vec<UpdateEvent>,
    /// The value to write to `player/update_last_check`, when the check
    /// succeeded.
    pub last_check_write: Option<f64>,
    /// The offer, when a newer version is not skipped.
    pub dialog: Option<NoticeDialog>,
    /// The offered version (what "Skip This Version" persists).
    pub offered_version: Option<String>,
    /// The release page "Download" opens.
    pub release_url: Option<String>,
}

/// What the manual check produced.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ManualOutcome {
    /// The offer, when a newer version exists (also when it was skipped).
    pub dialog: Option<NoticeDialog>,
    /// The one-line notice (up to date, or a failure).
    pub static_notice: Option<StaticNotice>,
    /// The offered version.
    pub offered_version: Option<String>,
    /// The release page "Download" opens.
    pub release_url: Option<String>,
}

/// The button the user pressed in an offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OfferChoice {
    /// Open the release page.
    Download,
    /// Persist "Skip This Version".
    Skip,
    /// Dismiss without a write.
    Later,
    /// Close without a write.
    Close,
}

/// What a click did: a URL to open (through the injected `OpenUrlPort`), and a
/// `player/update_skipped` write.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClickOutcome {
    /// The release page to open in the browser, never a direct DMG run.
    pub open_url: Option<String>,
    /// The version to persist as skipped.
    pub skipped_write: Option<String>,
}

/// The manual check button's two states, as the oracle records them
/// (`[["enabled", false], ["text", "Checking..."]]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManualStage {
    /// A check is in flight: disabled, "Checking...".
    Checking,
    /// Idle: enabled, "Check Now".
    Idle,
}

/// The manual check button's state pairs.
pub fn manual_button_state(stage: ManualStage) -> Vec<(&'static str, Value)> {
    match stage {
        ManualStage::Checking => vec![("enabled", json!(false)), ("text", json!("Checking..."))],
        ManualStage::Idle => vec![("enabled", json!(true)), ("text", json!("Check Now"))],
    }
}

/// Whether an automatic check should run now, and with which dev-build flag.
///
/// `None` means "do nothing": automatic checks are off, or the interval has
/// not elapsed. The manual check never uses this gate.
pub fn auto_plan(settings: &UpdateSettings, now_ts: f64) -> Option<CheckRun> {
    if !settings.check {
        return None;
    }
    if !is_due(settings.last_check, settings.interval, now_ts) {
        return None;
    }
    Some(CheckRun {
        what: UPDATE_CHECK_TASK.to_owned(),
        include_dev: settings.check_dev,
    })
}

/// The manual check always runs, whatever the automatic toggle, interval or
/// skipped version says. It asks for dev builds only when both toggles are on
/// (upstream's `update_check and update_check_dev`).
pub fn manual_plan(settings: &UpdateSettings) -> CheckRun {
    CheckRun {
        what: UPDATE_CHECK_TASK.to_owned(),
        include_dev: settings.check && settings.check_dev,
    }
}

/// The offer dialog for a release.
pub fn offer_dialog(
    release: &ReleaseNotice,
    current_version: &str,
    app_name: &str,
    brand_name: &str,
) -> NoticeDialog {
    let text = if release.is_dev {
        format!("Development build {} is out", release.version)
    } else {
        format!("{brand_name} {} is out", release.version)
    };
    NoticeDialog {
        title: app_name.to_owned(),
        text,
        informative: format!("You have {current_version}."),
        buttons: OFFER_BUTTONS.iter().map(|label| (*label).to_owned()).collect(),
        default_label: OFFER_DEFAULT.to_owned(),
    }
}

/// Turn the automatic check's answer into settings writes, log lines and at
/// most one offer.
///
/// A failure writes nothing at all (upstream retries next start); a success
/// always records `now_ts`. A version in `player/update_skipped` is logged and
/// not offered.
pub fn auto_outcome(
    settings: &UpdateSettings,
    current_version: &str,
    app_name: &str,
    brand_name: &str,
    now_ts: f64,
    answer: &FetchAnswer,
) -> AutoOutcome {
    match answer {
        FetchAnswer::Error { error } => AutoOutcome {
            events: vec![UpdateEvent::LogFailure {
                label: FAILURE_LABEL.to_owned(),
                error: error.clone(),
            }],
            ..AutoOutcome::default()
        },
        FetchAnswer::None => AutoOutcome {
            events: vec![UpdateEvent::LogDebug {
                message: "No newer version out".to_owned(),
            }],
            last_check_write: Some(now_ts),
            ..AutoOutcome::default()
        },
        FetchAnswer::Release { release } => {
            if settings.skipped == release.version {
                return AutoOutcome {
                    events: vec![UpdateEvent::LogDebug {
                        message: format!("Version {} is out, skipped", release.version),
                    }],
                    last_check_write: Some(now_ts),
                    ..AutoOutcome::default()
                };
            }
            AutoOutcome {
                events: vec![UpdateEvent::LogInfo {
                    message: format!("Version {} is out", release.version),
                }],
                last_check_write: Some(now_ts),
                dialog: Some(offer_dialog(release, current_version, app_name, brand_name)),
                offered_version: Some(release.version.clone()),
                release_url: Some(release.url.clone()),
            }
        }
    }
}

/// Turn the manual check's answer into a view: an offer (even for a skipped
/// version), an up-to-date notice, or a polite failure.
pub fn manual_outcome(
    current_version: &str,
    app_name: &str,
    brand_name: &str,
    answer: &FetchAnswer,
) -> ManualOutcome {
    match answer {
        FetchAnswer::Error { error } => ManualOutcome {
            static_notice: Some(StaticNotice {
                kind: "warning".to_owned(),
                title: app_name.to_owned(),
                text: "Couldn't check for updates".to_owned(),
                info: error.clone(),
            }),
            ..ManualOutcome::default()
        },
        FetchAnswer::None => ManualOutcome {
            static_notice: Some(StaticNotice {
                kind: "information".to_owned(),
                title: app_name.to_owned(),
                text: UP_TO_DATE_TEXT.to_owned(),
                info: format!("{app_name} {current_version}"),
            }),
            ..ManualOutcome::default()
        },
        FetchAnswer::Release { release } => ManualOutcome {
            dialog: Some(offer_dialog(release, current_version, app_name, brand_name)),
            offered_version: Some(release.version.clone()),
            release_url: Some(release.url.clone()),
            ..ManualOutcome::default()
        },
    }
}

/// What pressing a button of an offer does.
///
/// `Download` opens the release page (never a direct download or install),
/// `Skip` persists the offered version, `Later`/`Close` write nothing.
/// `skipped_before` is the stored value, kept for callers that want to show
/// what changed; the returned write is `Some(version)` for `Skip` regardless
/// (rewriting the same value is harmless and keeps the action idempotent).
pub fn apply_offer_click(
    choice: OfferChoice,
    offered_version: &str,
    release_url: &str,
    skipped_before: &str,
) -> ClickOutcome {
    let _ = skipped_before;
    match choice {
        OfferChoice::Download => ClickOutcome {
            open_url: Some(release_url.to_owned()),
            skipped_write: None,
        },
        OfferChoice::Skip => ClickOutcome {
            open_url: None,
            skipped_write: Some(offered_version.to_owned()),
        },
        OfferChoice::Later | OfferChoice::Close => ClickOutcome::default(),
    }
}

/// Whether a validated manifest should be offered to this app: it must be
/// newer by SemVer precedence, and a prerelease manifest is only offered when
/// the user opted into dev builds. The release job never publishes a
/// prerelease to the stable `latest.json`; this is the client-side guard for a
/// manifest that slipped through or was served by a mirror.
pub fn offerable(
    manifest: &LatestManifest,
    current_version: &str,
    allow_prerelease: bool,
) -> Result<bool, String> {
    if is_prerelease(manifest) && !allow_prerelease {
        return Ok(false);
    }
    is_newer(current_version, &manifest.version)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(check: bool, skipped: &str) -> UpdateSettings {
        UpdateSettings {
            check,
            check_dev: false,
            interval: UpdateInterval::Weekly,
            last_check: 0.0,
            skipped: skipped.to_owned(),
        }
    }

    fn release(version: &str, is_dev: bool) -> FetchAnswer {
        FetchAnswer::Release {
            release: ReleaseNotice {
                version: version.to_owned(),
                is_dev,
                url: "https://example.invalid/releases/v".to_owned(),
            },
        }
    }

    #[test]
    fn the_automatic_plan_honours_the_toggle_and_the_interval() {
        assert!(auto_plan(&settings(false, ""), 1_700_000_000.0).is_none());
        let due = auto_plan(&settings(true, ""), 1_700_000_000.0).unwrap();
        assert_eq!(due.what, UPDATE_CHECK_TASK);
        assert!(!due.include_dev);
        let mut recent = settings(true, "");
        recent.last_check = 1_700_000_000.0;
        assert!(auto_plan(&recent, 1_700_000_000.0 + 3_600.0).is_none());
        assert!(auto_plan(&recent, 1_700_000_000.0 + 604_800.0).is_some());
    }

    #[test]
    fn the_manual_plan_ignores_the_toggle_and_interval() {
        let mut off = settings(false, "0.8.0");
        off.check_dev = true;
        let run = manual_plan(&off);
        assert!(!run.include_dev, "both toggles are required for dev builds");
        off.check = true;
        assert!(manual_plan(&off).include_dev);
        assert_eq!(run.what, UPDATE_CHECK_TASK);
    }

    #[test]
    fn an_automatic_failure_writes_nothing_and_shows_nothing() {
        let outcome = auto_outcome(
            &settings(true, ""),
            "0.7.0",
            APP_NAME,
            BRAND_NAME,
            1_700_000_500.0,
            &FetchAnswer::Error {
                error: "network timeout after 15s".to_owned(),
            },
        );
        assert_eq!(outcome.last_check_write, None);
        assert!(outcome.dialog.is_none());
        assert_eq!(outcome.events.len(), 1);
        assert!(matches!(outcome.events[0], UpdateEvent::LogFailure { .. }));
    }

    #[test]
    fn a_successful_automatic_check_records_the_time_and_offers_once() {
        let outcome = auto_outcome(
            &settings(true, ""),
            "0.7.0",
            "GridPlayer",
            "GridPlayer",
            1_700_000_500.0,
            &release("0.8.0", false),
        );
        assert_eq!(outcome.last_check_write, Some(1_700_000_500.0));
        let dialog = outcome.dialog.unwrap();
        assert_eq!(dialog.text, "GridPlayer 0.8.0 is out");
        assert_eq!(dialog.informative, "You have 0.7.0.");
        assert_eq!(dialog.buttons, vec!["Download", "Skip This Version", "Later"]);
        assert_eq!(outcome.offered_version.as_deref(), Some("0.8.0"));
    }

    #[test]
    fn a_skipped_version_is_logged_and_not_offered_automatically() {
        let outcome = auto_outcome(
            &settings(true, "0.8.0"),
            "0.7.0",
            APP_NAME,
            BRAND_NAME,
            1_700_000_500.0,
            &release("0.8.0", false),
        );
        assert!(outcome.dialog.is_none());
        assert_eq!(outcome.last_check_write, Some(1_700_000_500.0));
        assert!(matches!(
            outcome.events[0],
            UpdateEvent::LogDebug { ref message } if message == "Version 0.8.0 is out, skipped"
        ));
    }

    #[test]
    fn the_manual_check_always_shows_a_skipped_version() {
        let outcome = manual_outcome("0.7.0", APP_NAME, BRAND_NAME, &release("0.8.0", false));
        assert!(outcome.dialog.is_some(), "manual ignores the skipped setting");
        assert!(outcome.static_notice.is_none());
    }

    #[test]
    fn the_manual_check_reports_up_to_date_and_failures() {
        let up_to_date = manual_outcome("0.7.0", "GridPlayer", "GridPlayer", &FetchAnswer::None);
        let notice = up_to_date.static_notice.unwrap();
        assert_eq!(notice.kind, "information");
        assert_eq!(notice.text, "You have the latest version");
        assert_eq!(notice.info, "GridPlayer 0.7.0");

        let failed = manual_outcome(
            "0.7.0",
            "GridPlayer",
            "GridPlayer",
            &FetchAnswer::Error {
                error: "network timeout".to_owned(),
            },
        );
        let notice = failed.static_notice.unwrap();
        assert_eq!(notice.kind, "warning");
        assert_eq!(notice.text, "Couldn't check for updates");
        assert_eq!(notice.info, "network timeout");
    }

    #[test]
    fn clicks_open_skip_or_write_nothing() {
        let download = apply_offer_click(OfferChoice::Download, "0.8.0", "https://example.invalid", "");
        assert_eq!(download.open_url.as_deref(), Some("https://example.invalid"));
        assert_eq!(download.skipped_write, None);

        let skip = apply_offer_click(OfferChoice::Skip, "0.8.0", "https://example.invalid", "");
        assert_eq!(skip.open_url, None);
        assert_eq!(skip.skipped_write.as_deref(), Some("0.8.0"));

        for choice in [OfferChoice::Later, OfferChoice::Close] {
            let outcome = apply_offer_click(choice, "0.8.0", "https://example.invalid", "");
            assert_eq!(outcome, ClickOutcome::default());
        }
    }

    #[test]
    fn a_prerelease_manifest_needs_the_dev_opt_in() {
        let mut value = json!({
            "version": "0.8.0-rc.1",
            "tag": "v0.8.0-rc.1",
            "notes_url": "https://example.invalid/tag",
            "macos_arm64": {"url": "https://example.invalid/x.dmg", "sha256": "a".repeat(64)}
        });
        let manifest = super::super::manifest::parse_latest_manifest(&value).unwrap();
        assert!(!offerable(&manifest, "0.7.0", false).unwrap());
        assert!(offerable(&manifest, "0.7.0", true).unwrap());
        value["version"] = json!("0.8.0");
        value["tag"] = json!("v0.8.0");
        let stable = super::super::manifest::parse_latest_manifest(&value).unwrap();
        assert!(offerable(&stable, "0.7.0", false).unwrap());
        assert!(!offerable(&stable, "0.8.0", false).unwrap());
    }

    #[test]
    fn button_states_match_upstream() {
        assert_eq!(
            serde_json::to_value(manual_button_state(ManualStage::Checking)).unwrap(),
            json!([["enabled", false], ["text", "Checking..."]])
        );
        assert_eq!(
            serde_json::to_value(manual_button_state(ManualStage::Idle)).unwrap(),
            json!([["enabled", true], ["text", "Check Now"]])
        );
    }
}
