//! Update checks and the release-channel rules (P3.8, issue #32).
//!
//! The app checks `releases/latest/download/latest.json`, compares its
//! `version` with the running version by SemVer precedence, and — when it is
//! newer — shows a **non-modal** banner (automatic check) or a themed dialog
//! (manual "Check for Updates…"). "Open Download Page" opens the GitHub
//! release page in the browser; the DMG is downloaded and installed by the
//! user through the normal Gatekeeper flow. Nothing in this app downloads or
//! replaces its own binary. ADR `0003` records why (NSH's `nsh/updater` OTA
//! path delivers TSX only and does not bind updates to the running app's
//! Apple Team ID), and the manifest schema is the one the release workflow
//! writes.
//!
//! # Shape
//!
//! | module | what it owns |
//! |---|---|
//! | [`version`] | SemVer precedence, the tag rules, and the upstream GridPlayer helpers the oracle replays |
//! | [`manifest`] | the `latest.json` schema and its validation |
//! | [`policy`] | the pure transitions: due gate, automatic result, manual result, click model |
//! | [`bridge`] | the `Updates` nshm the TSX shell calls |
//!
//! # Safety
//!
//! No member of this module performs I/O. The manifest's `fetch` (with a
//! 15 s `AbortController` timeout) is TSX behind an injected port; opening the
//! release page is TSX behind an injected `OpenUrlPort`; persisted settings go
//! through `SettingsStore` (#15) whose schema accepts the five
//! `player/update_*` keys. A pure headless test therefore exercises every
//! branch with zero network, zero browser and no real user settings.

pub mod bridge;
pub mod manifest;
pub mod policy;
pub mod version;

pub use bridge::Updates;
pub use manifest::{LatestManifest, MacosAsset, is_prerelease, is_sha256_hex, parse_latest_manifest};
pub use policy::{
    APP_NAME, AUTO_CHECK_DELAY_MS, AutoOutcome, BRAND_NAME, CheckRun, ClickOutcome, FAILURE_LABEL,
    FetchAnswer, ManualOutcome, ManualStage, NoticeDialog, OFFER_BUTTONS, OFFER_DEFAULT,
    OfferChoice, ReleaseNotice, StaticNotice, UP_TO_DATE_TEXT, UPDATE_CHECK_TASK, UpdateEvent,
    UpdateSettings, apply_offer_click, auto_outcome, auto_plan, manual_button_state, manual_outcome,
    manual_plan, offer_dialog, offerable,
};
pub use version::{
    TagInfo, UpdateInterval, UpstreamRelease, UpstreamVersion, compare_precedence, is_due,
    is_newer, parse_semver, strip_v_tag, tag_info, upstream_is_newer, upstream_newest,
    upstream_parse_release, upstream_parse_version,
};
