//! Version arithmetic for the update check (P3.8, issue #32): the strict
//! **SemVer** rules the `latest.json` flow uses, and the **upstream gridplayer
//! helpers** the golden oracle replays verbatim.
//!
//! Two grammars live here on purpose, and they never mix:
//!
//! * The release manifest (`latest.json`) is SemVer 2.0.0: `version` is a bare
//!   `major.minor.patch[-prerelease][+build]`, compared by the `semver` crate's
//!   **precedence** rule (build metadata is ignored, a prerelease sorts before
//!   its release). `v0.2.0` is **not** valid in that field, and neither is
//!   `01.2.3`; a leading `v` belongs to the git **tag** only, where
//!   [`strip_v_tag`] removes it when a digit follows.
//! * The upstream GridPlayer check compared `x.y.z` triples found with an
//!   unanchored regex plus an optional `x.y.z.dev.<hex>` commit suffix, and
//!   compared dev builds of the same triple with a `git rev-list` style
//!   `ahead`/`behind` answer. Issue #32 keeps parity with those helpers for
//!   the oracle buckets, so they are ported here exactly and are clearly
//!   namespaced `upstream_*` — production never sends a `.dev` version to
//!   `latest.json`.
//!
//! The upstream helpers exist because GridPlayer's settings and its "version
//! out" notice are part of the settings/UX contract the app inherited; the
//! SemVer helpers exist because the release workflow publishes SemVer tags and
//! a `latest.json` a wrong comparison could make downgrade a user.

use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

/// The three automatic-check intervals, upstream's `UpdateInterval` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateInterval {
    /// Every day (86 400 s).
    Daily,
    /// Every week (604 800 s), the default.
    Weekly,
    /// Every month, upstream's fixed 2 592 000 s (30 days).
    Monthly,
}

impl UpdateInterval {
    /// Every interval, in the order a settings control shows them.
    pub const ALL: [Self; 3] = [Self::Daily, Self::Weekly, Self::Monthly];

    /// The stored string (`"daily"`, `"weekly"`, `"monthly"`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Daily => "daily",
            Self::Weekly => "weekly",
            Self::Monthly => "monthly",
        }
    }

    /// The interval a stored string names, `None` for anything else.
    pub fn from_str(value: &str) -> Option<Self> {
        match value {
            "daily" => Some(Self::Daily),
            "weekly" => Some(Self::Weekly),
            "monthly" => Some(Self::Monthly),
            _ => None,
        }
    }

    /// The interval in seconds (upstream's `INTERVALS`).
    pub fn seconds(self) -> f64 {
        match self {
            Self::Daily => 86_400.0,
            Self::Weekly => 604_800.0,
            Self::Monthly => 2_592_000.0,
        }
    }
}

/// The Python `datetime` range, in Unix seconds: years 1..=9999. A
/// `last_check` outside it made upstream's `fromtimestamp` raise, which it
/// treated as "due"; the same bound keeps that behaviour and precision.
const MIN_DATETIME_TS: f64 = -62_135_596_800.0;
/// See [`MIN_DATETIME_TS`].
const MAX_DATETIME_TS: f64 = 253_402_300_799.0;

/// Whether an automatic check is due, exactly as upstream's `is_due`:
///
/// * `0.0` (or `-0.0`) is "never checked" and is due;
/// * a `last_check` outside the Python `datetime` range is due (upstream's
///   `fromtimestamp` raised and it returned `true`);
/// * a clock that went backwards (`now < last_check`) is due;
/// * otherwise due once `now - last_check >= interval`.
///
/// The comparison is in **integer microseconds** on both timestamps: upstream
/// `datetime` keeps microseconds and a `.001` boundary at epoch `1.7e9` must
/// not be lost to f64 subtraction.
pub fn is_due(last_check: f64, interval: UpdateInterval, now_ts: f64) -> bool {
    if last_check == 0.0 {
        return true;
    }
    if !(MIN_DATETIME_TS..=MAX_DATETIME_TS).contains(&last_check) {
        return true;
    }
    if now_ts < last_check {
        return true;
    }
    let interval_us = (interval.seconds() * 1_000_000.0).round() as i128;
    let now_us = (now_ts * 1_000_000.0).round() as i128;
    let last_us = (last_check * 1_000_000.0).round() as i128;
    now_us - last_us >= interval_us
}

/// Parse a **strict** SemVer version: no leading `v`, no leading zeroes in a
/// numeric component, exactly three components. A leading `v` is invalid here
/// by design (it belongs to the tag); it is not a lenient parser.
pub fn parse_semver(text: &str) -> Result<semver::Version, String> {
    semver::Version::parse(text).map_err(|error| format!("{text:?} is not a SemVer version: {error}"))
}

/// Compare two release versions by **SemVer precedence** (build metadata
/// ignored), the rule `latest.json` needs: `0.2.0-rc.1 < 0.2.0`,
/// `0.1.10 < 0.2.0`, `0.99.99 < 1.0.0`.
pub fn compare_precedence(left: &str, right: &str) -> Result<Ordering, String> {
    let left = parse_semver(left)?;
    let right = parse_semver(right)?;
    Ok(left.cmp_precedence(&right))
}

/// Whether `candidate` is a newer release than `current` by SemVer precedence.
///
/// Equal versions are **not** newer (`0.2.0` against `0.2.0`), a prerelease is
/// older than its release (`0.2.0-rc.1` against `0.2.0`), and a build-metadata
/// difference is no difference at all (`1.0.0+build.2` against `1.0.0`).
pub fn is_newer(current: &str, candidate: &str) -> Result<bool, String> {
    Ok(compare_precedence(candidate, current)? == Ordering::Greater)
}

/// Strip a leading `v` from a release tag, but only when a digit follows it:
/// `v0.2.0` → `0.2.0`, while `vv0.2.0`, `v` and `latest` are unchanged.
pub fn strip_v_tag(tag: &str) -> &str {
    let bytes = tag.as_bytes();
    if bytes.len() >= 2 && bytes[0] == b'v' && bytes[1].is_ascii_digit() {
        &tag[1..]
    } else {
        tag
    }
}

/// What a release **tag** means for the release job and the manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagInfo {
    /// Whether the stripped tag is a strict SemVer version.
    pub valid: bool,
    /// The bare version (the stripped tag) when valid.
    pub version: Option<String>,
    /// Whether the version carries a prerelease part; `None` when invalid.
    pub is_prerelease: Option<bool>,
    /// Whether a stable release may publish/overwrite `latest.json`.
    pub updates_latest_json: bool,
}

/// Classify a tag: strip the optional `v`, parse it strictly, note whether it
/// is a prerelease. Only a **stable** tag updates `latest.json`, so a
/// prerelease release never replaces the stable channel.
pub fn tag_info(tag: &str) -> TagInfo {
    let version = strip_v_tag(tag);
    match parse_semver(version) {
        Ok(parsed) => {
            let prerelease = !parsed.pre.is_empty();
            TagInfo {
                valid: true,
                version: Some(version.to_owned()),
                is_prerelease: Some(prerelease),
                updates_latest_json: !prerelease,
            }
        }
        Err(_) => TagInfo {
            valid: false,
            version: None,
            is_prerelease: None,
            updates_latest_json: false,
        },
    }
}

// ---------------------------------------------------------------------------
// Upstream gridplayer helpers (`utils/update_check.py`)
// ---------------------------------------------------------------------------

/// A version matched by upstream's regex: `x.y.z`, optionally telling a dev
/// build with the short commit after `.dev.`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpstreamVersion {
    /// The `x.y.z` triple.
    pub numbers: [i64; 3],
    /// The dev build's short commit (`""` for a release).
    pub commit: String,
}

impl UpstreamVersion {
    /// Whether this is a dev build (`commit != ""`).
    pub fn is_dev(&self) -> bool {
        !self.commit.is_empty()
    }

    /// Upstream's `Version.order` tuple: `(x, y, z, is_dev)`; a dev build of
    /// the same triple sorts **after** its release.
    pub fn order(&self) -> (i64, i64, i64, bool) {
        (self.numbers[0], self.numbers[1], self.numbers[2], self.is_dev())
    }

    /// The git ref upstream compares dev commits with: the commit itself, or
    /// `v{x.y.z}` for a release.
    pub fn git_ref(&self) -> String {
        if self.is_dev() {
            self.commit.clone()
        } else {
            format!("v{}", self.text())
        }
    }

    /// Upstream's `str(version)`: `x.y.z` or `x.y.z.dev.<commit>`.
    pub fn text(&self) -> String {
        let mut text = format!("{}.{}.{}", self.numbers[0], self.numbers[1], self.numbers[2]);
        if self.is_dev() {
            text.push_str(".dev.");
            text.push_str(&self.commit);
        }
        text
    }
}

/// Upstream's `VERSION_PATTERN.search(...)` in pure Rust:
/// `(\d+)\.(\d+)\.(\d+)(?:\.dev\.([0-9a-f]+))?`.
///
/// The search is **unanchored**: `"GridPlayer 0.7.0.dev.abcdef"` and
/// `"1.2.3.4"` both match, and only the first match counts. `\d+` is greedy
/// and the optional dev suffix only matches lowercase hex, so
/// `"0.8.0.dev.zz99"` parses as the release `0.8.0` — exactly what upstream's
/// regex did.
pub fn upstream_parse_version(text: &str) -> Option<UpstreamVersion> {
    let bytes = text.as_bytes();
    let mut start = 0;
    while start < bytes.len() {
        if !bytes[start].is_ascii_digit() {
            start += 1;
            continue;
        }
        if let Some(version) = match_at(bytes, start) {
            return Some(version);
        }
        start += 1;
    }
    None
}

/// Match the full pattern starting exactly at `start`.
fn match_at(bytes: &[u8], start: usize) -> Option<UpstreamVersion> {
    let (first, after_first) = digits_at(bytes, start)?;
    if bytes.get(after_first) != Some(&b'.') {
        return None;
    }
    let (second, after_second) = digits_at(bytes, after_first + 1)?;
    if bytes.get(after_second) != Some(&b'.') {
        return None;
    }
    let (third, mut end) = digits_at(bytes, after_second + 1)?;

    let mut commit = String::new();
    if bytes.len() >= end + 6 && &bytes[end..end + 5] == b".dev." {
        let mut index = end + 5;
        let hex_start = index;
        while index < bytes.len() && bytes[index].is_ascii_hexdigit() && !bytes[index].is_ascii_uppercase()
        {
            index += 1;
        }
        if index > hex_start {
            commit = String::from_utf8_lossy(&bytes[hex_start..index]).into_owned();
            end = index;
        }
    }
    let _ = end;
    Some(UpstreamVersion {
        numbers: [first, second, third],
        commit,
    })
}

/// Greedy `\d+` at `start`, as the matched number and the index after it.
fn digits_at(bytes: &[u8], start: usize) -> Option<(i64, usize)> {
    if !bytes.get(start).is_some_and(u8::is_ascii_digit) {
        return None;
    }
    let mut index = start;
    while bytes.get(index).is_some_and(u8::is_ascii_digit) {
        index += 1;
    }
    let text = std::str::from_utf8(&bytes[start..index]).ok()?;
    let value: i64 = text.parse().ok()?;
    Some((value, index))
}

/// An upstream release as `parse_release` builds it: a parsed version and the
/// release page URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpstreamRelease {
    /// The parsed version (`x.y.z[.dev.commit]`).
    pub version: UpstreamVersion,
    /// The release page URL (upstream's `html_url`, `""` when absent).
    pub url: String,
}

/// Upstream's `parse_release(answer, is_dev)` from a GitHub release JSON
/// object:
///
/// * a draft is ignored (`None`);
/// * the version text is `name` for dev builds and `tag_name` otherwise;
/// * when nothing parses, or the parsed build kind differs from `is_dev`, the
///   release is `None` (a stable release is never offered as a dev build, and
///   the reverse);
/// * `url` is `html_url`, `""` when the answer has none.
pub fn upstream_parse_release(answer: &serde_json::Value, is_dev: bool) -> Option<UpstreamRelease> {
    if answer.get("draft").and_then(serde_json::Value::as_bool).unwrap_or(false) {
        return None;
    }
    let key = if is_dev { "name" } else { "tag_name" };
    let text = answer.get(key)?.as_str()?;
    let version = upstream_parse_version(text)?;
    if version.is_dev() != is_dev {
        return None;
    }
    let url = answer
        .get("html_url")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_owned();
    Some(UpstreamRelease { version, url })
}

/// Upstream's `newest(releases)`: the release with the greatest `order`,
/// keeping the **first** on a tie (a strict `>` fold, not `max_by_key`, which
/// would keep the last).
pub fn upstream_newest(releases: &[Option<UpstreamRelease>]) -> Option<UpstreamRelease> {
    let mut best: Option<&UpstreamRelease> = None;
    for release in releases.iter().flatten() {
        match best {
            None => best = Some(release),
            Some(current) if release.version.order() > current.version.order() => {
                best = Some(release);
            }
            Some(_) => {}
        }
    }
    best.cloned()
}

/// Upstream's `is_newer(current, release, compare_fn)`, with the `git rev-list`
/// answer injected as `compare`.
///
/// A dev build of the same triple is compared only through `compare` on the
/// two git refs (`"ahead"` means newer); releases and differing triples compare
/// by `order` without calling `compare`. An unparsable current version is never
/// newer. The closure receives `(ours.git_ref, theirs.git_ref)`, exactly the
/// pair the oracle records.
pub fn upstream_is_newer<F>(current: &str, release: &UpstreamRelease, compare: F) -> bool
where
    F: FnOnce(&str, &str) -> Option<String>,
{
    let Some(ours) = upstream_parse_version(current) else {
        return false;
    };
    let theirs = &release.version;
    if theirs.numbers != ours.numbers || !theirs.is_dev() {
        return theirs.order() > ours.order();
    }
    if theirs.commit == ours.commit {
        return false;
    }
    compare(&ours.git_ref(), &theirs.git_ref())
        .is_some_and(|answer| answer == "ahead")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intervals_match_upstream_seconds() {
        assert_eq!(UpdateInterval::Daily.seconds(), 86_400.0);
        assert_eq!(UpdateInterval::Weekly.seconds(), 604_800.0);
        assert_eq!(UpdateInterval::Monthly.seconds(), 2_592_000.0);
        for interval in UpdateInterval::ALL {
            assert_eq!(UpdateInterval::from_str(interval.as_str()), Some(interval));
        }
        assert_eq!(UpdateInterval::from_str("never"), None);
    }

    #[test]
    fn is_due_handles_never_backwards_and_boundaries() {
        let weekly = UpdateInterval::Weekly;
        assert!(is_due(0.0, weekly, 1_700_000_000.0));
        assert!(is_due(-0.0, weekly, 1_700_000_000.0));
        // A clock that went backwards is due (upstream's rule).
        assert!(is_due(1_700_000_000.0, weekly, 1_600_000_000.0));
        // Exactly the interval is due, one microsecond less is not.
        assert!(is_due(1_000_000.0, weekly, 1_000_000.0 + 604_800.0));
        assert!(!is_due(
            1_000_000.0,
            weekly,
            1_000_000.0 + 604_800.0 - 0.000_001
        ));
        // Python's datetime range: outside it, due; inside, computed.
        assert!(is_due(-1e20, weekly, 1_700_000_000.0));
        assert!(is_due(1e30, weekly, 1_700_000_000.0));
        assert!(!is_due(-100.0, weekly, -100.0 + 1.0));
    }

    #[test]
    fn semver_rules_match_issue_examples() {
        assert!(is_newer("0.1.10", "0.2.0").unwrap());
        assert!(is_newer("0.99.99", "1.0.0").unwrap());
        assert!(is_newer("0.2.0-rc.1", "0.2.0").unwrap());
        assert!(!is_newer("0.2.0", "0.2.0-rc.1").unwrap());
        assert!(!is_newer("0.2.0", "0.2.0").unwrap());
        assert_eq!(compare_precedence("1.0.0+build.2", "1.0.0").unwrap(), Ordering::Equal);
        assert!(parse_semver("v0.2.0").is_err());
        assert!(parse_semver("01.2.3").is_err());
        assert!(parse_semver("0.7.0.dev.abc").is_err());
        assert_eq!(parse_semver("1.2.3-rc.1+build.7").unwrap().to_string(), "1.2.3-rc.1+build.7");
    }

    #[test]
    fn tags_strip_only_a_v_before_a_digit() {
        assert_eq!(strip_v_tag("v0.2.0"), "0.2.0");
        assert_eq!(strip_v_tag("0.2.0"), "0.2.0");
        assert_eq!(strip_v_tag("vv0.2.0"), "vv0.2.0");
        assert_eq!(strip_v_tag("v"), "v");
        assert_eq!(strip_v_tag("latest"), "latest");
        let info = tag_info("v0.2.0-rc.1");
        assert!(info.valid);
        assert_eq!(info.is_prerelease, Some(true));
        assert!(!info.updates_latest_json);
        assert!(tag_info("v0.3.0+build.5").updates_latest_json);
        assert!(!tag_info("v01.2.3").valid);
    }

    #[test]
    fn upstream_parse_version_is_an_unanchored_hex_aware_search() {
        let parsed = upstream_parse_version("GridPlayer 0.7.0.dev.abcdef").unwrap();
        assert_eq!(parsed.numbers, [0, 7, 0]);
        assert_eq!(parsed.commit, "abcdef");
        assert_eq!(parsed.text(), "0.7.0.dev.abcdef");
        assert_eq!(parsed.git_ref(), "abcdef");
        assert_eq!(upstream_parse_version("1.2.3.4").unwrap().text(), "1.2.3");
        assert_eq!(upstream_parse_version("0.7.0-rc.1").unwrap().text(), "0.7.0");
        // `z` is not lowercase hex: the suffix is not a dev build.
        let release = upstream_parse_version("0.8.0.dev.zz99").unwrap();
        assert_eq!(release.text(), "0.8.0");
        assert!(!release.is_dev());
        assert!(upstream_parse_version("1.2").is_none());
        assert!(upstream_parse_version("").is_none());
        assert!(upstream_parse_version("latest").is_none());
    }

    #[test]
    fn upstream_release_and_newest_keep_first_on_ties() {
        let answer = serde_json::json!({
            "html_url": "https://example.invalid/tag/v0.8.0",
            "tag_name": "v0.8.0"
        });
        let release = upstream_parse_release(&answer, false).unwrap();
        assert_eq!(release.version.text(), "0.8.0");
        assert_eq!(release.url, "https://example.invalid/tag/v0.8.0");
        assert!(upstream_parse_release(&answer, true).is_none());
        assert!(
            upstream_parse_release(&serde_json::json!({"draft": true, "tag_name": "v0.8.0"}), false)
                .is_none()
        );
        assert!(upstream_parse_release(&serde_json::json!({"tag_name": "bad-tag"}), false).is_none());

        let a = upstream_parse_release(&serde_json::json!({"tag_name": "v0.8.0", "html_url": "a"}), false).unwrap();
        let b = upstream_parse_release(&serde_json::json!({"tag_name": "v0.8.0", "html_url": "b"}), false).unwrap();
        let newest = upstream_newest(&[Some(a), Some(b)]).unwrap();
        assert_eq!(newest.url, "a", "ties keep the first release");
        assert!(upstream_newest(&[None, None]).is_none());
    }

    #[test]
    fn upstream_is_newer_calls_compare_only_for_the_same_dev_triple() {
        let release = |text: &str| UpstreamRelease {
            version: upstream_parse_version(text).unwrap(),
            url: "u".to_owned(),
        };
        let mut calls = 0;
        assert!(upstream_is_newer("0.7.0", &release("0.8.0"), |_, _| {
            calls += 1;
            None
        }));
        assert_eq!(calls, 0, "different triples never call compare");
        assert!(!upstream_is_newer("0.7.0", &release("v0.7.0"), |_, _| {
            calls += 1;
            Some("ahead".to_owned())
        }));
        assert_eq!(calls, 0, "releases never call compare");
        assert!(upstream_is_newer("0.7.0", &release("0.7.0.dev.abc222"), |ours, theirs| {
            assert_eq!((ours, theirs), ("v0.7.0", "abc222"));
            Some("ahead".to_owned())
        }));
        assert!(!upstream_is_newer("bad", &release("0.8.0"), |_, _| Some("ahead".to_owned())));
    }
}
