//! The `latest.json` release manifest (P3.8, issue #32, Option B).
//!
//! The update check reads one small JSON document from
//! `releases/latest/download/latest.json` and shows the found version with a
//! link to its GitHub release page. It never downloads or runs a binary: the
//! user opens the releases page in their browser, downloads the DMG and drags
//! the app out, which is the normal Gatekeeper flow (ADR `0003`). Because the
//! document is only *displayed*, every field is still validated strictly —
//! a malformed manifest is an error, not a partially shown update:
//!
//! | field | rule |
//! |---|---|
//! | `version` | bare strict SemVer (no leading `v`, no leading zeroes) |
//! | `tag` | a string whose [`strip_v_tag`] equals `version` and is valid SemVer |
//! | `notes_url` | a non-empty string (the GitHub release page, opened in the browser) |
//! | `notes` | optional string: the release notes excerpt, when the release job wrote one |
//! | `macos_arm64.url` | an `https://` URL |
//! | `macos_arm64.sha256` | exactly 64 lowercase hex characters |
//!
//! Unknown keys are ignored, so the manifest can grow (a Windows asset, a
//! signature) without breaking older clients; a non-object is an error. The
//! error text is shown in the manual check's polite message, never a stack
//! trace.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::version::{parse_semver, strip_v_tag};

/// One platform release asset entry in `latest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacosAsset {
    /// The archive/installer `https://` URL.
    pub url: String,
    /// The file's SHA-256, lowercase hex.
    pub sha256: String,
}

/// Alias for platform-neutral asset entries (`linux_x86_64`, `windows_x86_64`).
pub type ReleaseAsset = MacosAsset;

/// A validated `latest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LatestManifest {
    /// The bare SemVer version (`0.2.0`, `0.2.0-rc.1`).
    pub version: String,
    /// The git tag (`v0.2.0`), whose stripped form is [`Self::version`].
    pub tag: String,
    /// The GitHub release page URL, opened in the browser.
    pub notes_url: String,
    /// The release notes excerpt, when the release job wrote one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// The macOS arm64 DMG.
    pub macos_arm64: MacosAsset,
    /// Optional Linux x86_64 release asset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linux_x86_64: Option<ReleaseAsset>,
    /// Optional Windows x86_64 release asset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows_x86_64: Option<ReleaseAsset>,
}

fn parse_asset_entry(object: &serde_json::Map<String, Value>, key: &str) -> Result<ReleaseAsset, String> {
    let asset = object
        .get(key)
        .ok_or_else(|| format!("latest.json.{key} is missing"))?
        .as_object()
        .ok_or_else(|| format!("latest.json.{key} must be an object"))?;
    let url = asset
        .get("url")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("latest.json.{key}.url must be a string"))?
        .to_owned();
    if !url.starts_with("https://") {
        return Err(format!("latest.json.{key}.url must start with https://"));
    }
    let sha256 = asset
        .get("sha256")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("latest.json.{key}.sha256 must be a string"))?
        .to_owned();
    if !is_sha256_hex(&sha256) {
        return Err(format!(
            "latest.json.{key}.sha256 must be 64 lowercase hex characters"
        ));
    }
    Ok(ReleaseAsset { url, sha256 })
}

fn parse_optional_asset(
    object: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<Option<ReleaseAsset>, String> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(_) => parse_asset_entry(object, key).map(Some),
    }
}

/// Whether `text` is exactly 64 lowercase hexadecimal characters — the only
/// accepted `sha256` shape (`^[0-9a-f]{64}$`).
pub fn is_sha256_hex(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Parse and validate a `latest.json` document.
///
/// Every rule above is enforced; the first failure is returned as a short
/// reason (`macos_arm64.sha256 must be 64 lowercase hex characters`), which
/// the manual check shows after "Couldn't check for updates". A manifest with
/// a prerelease version is accepted (the release job never publishes one to
/// the stable channel, and [`super::policy::offerable`] decides whether this
/// app offers it).
pub fn parse_latest_manifest(value: &Value) -> Result<LatestManifest, String> {
    let object = value.as_object().ok_or("latest.json must be a JSON object")?;

    let version = object
        .get("version")
        .and_then(Value::as_str)
        .ok_or("latest.json.version must be a string")?
        .to_owned();
    if version.starts_with('v') {
        return Err("latest.json.version must be a bare version, without a leading 'v'".to_owned());
    }
    parse_semver(&version)?;

    let tag = object
        .get("tag")
        .and_then(Value::as_str)
        .ok_or("latest.json.tag must be a string")?
        .to_owned();
    if strip_v_tag(&tag) != version {
        return Err("latest.json.tag must be the version with an optional leading 'v'".to_owned());
    }

    let notes_url = object
        .get("notes_url")
        .and_then(Value::as_str)
        .ok_or("latest.json.notes_url must be a string")?
        .to_owned();
    if notes_url.is_empty() {
        return Err("latest.json.notes_url must not be empty".to_owned());
    }
    if !notes_url.starts_with("https://")
        || notes_url
            .chars()
            .any(|c| c.is_control() || c.is_whitespace())
    {
        return Err("latest.json.notes_url must be a valid https:// URL".to_owned());
    }

    let notes = match object.get("notes") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => return Err("latest.json.notes must be a string".to_owned()),
    };

    let macos_arm64 = parse_asset_entry(object, "macos_arm64")?;
    let linux_x86_64 = parse_optional_asset(object, "linux_x86_64")?;
    let windows_x86_64 = parse_optional_asset(object, "windows_x86_64")?;

    Ok(LatestManifest {
        version,
        tag,
        notes_url,
        notes,
        macos_arm64,
        linux_x86_64,
        windows_x86_64,
    })
}

/// Whether a validated manifest describes a prerelease version.
pub fn is_prerelease(manifest: &LatestManifest) -> bool {
    parse_semver(&manifest.version)
        .map(|version| !version.pre.is_empty())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid() -> Value {
        serde_json::json!({
            "version": "0.2.0",
            "tag": "v0.2.0",
            "notes_url": "https://github.com/Wade11s/native-player/releases/tag/v0.2.0",
            "macos_arm64": {
                "url": "https://github.com/Wade11s/native-player/releases/download/v0.2.0/NativePlayer-0.2.0-arm64.dmg",
                "sha256": "a".repeat(64)
            }
        })
    }

    #[test]
    fn a_valid_manifest_round_trips() {
        let manifest = parse_latest_manifest(&valid()).unwrap();
        assert_eq!(manifest.version, "0.2.0");
        assert_eq!(manifest.tag, "v0.2.0");
        assert_eq!(manifest.notes, None);
        assert!(!is_prerelease(&manifest));
        let text = serde_json::to_string(&manifest).unwrap();
        assert!(!text.contains("\"notes\""), "an absent excerpt is omitted");
    }

    #[test]
    fn optional_notes_and_unknown_keys_are_accepted() {
        let mut value = valid();
        value["notes"] = serde_json::json!("Fixed a decoder crash.");
        value["extra"] = serde_json::json!({"windows": "ignored"});
        let manifest = parse_latest_manifest(&value).unwrap();
        assert_eq!(manifest.notes.as_deref(), Some("Fixed a decoder crash."));
        assert_eq!(manifest.linux_x86_64, None);
        assert_eq!(manifest.windows_x86_64, None);
        let serialized = serde_json::to_string(&manifest).unwrap();
        assert!(!serialized.contains("\"linux_x86_64\""));
        assert!(!serialized.contains("\"windows_x86_64\""));
    }

    #[test]
    fn optional_linux_and_windows_assets_are_validated_and_round_trip() {
        let mut value = valid();
        value["linux_x86_64"] = serde_json::json!({
            "url": "https://github.com/Wade11s/native-player/releases/download/v0.2.0/NativePlayer-0.2.0-linux-x86_64.AppImage",
            "sha256": "b".repeat(64)
        });
        value["windows_x86_64"] = serde_json::json!({
            "url": "https://github.com/Wade11s/native-player/releases/download/v0.2.0/NativePlayer-0.2.0-windows-x86_64.zip",
            "sha256": "c".repeat(64)
        });
        let manifest = parse_latest_manifest(&value).unwrap();
        assert_eq!(
            manifest.linux_x86_64.as_ref().unwrap().sha256,
            "b".repeat(64)
        );
        assert_eq!(
            manifest.windows_x86_64.as_ref().unwrap().sha256,
            "c".repeat(64)
        );
        let serialized = serde_json::to_string(&manifest).unwrap();
        assert!(serialized.contains("\"linux_x86_64\""));
        assert!(serialized.contains("\"windows_x86_64\""));

        // Explicit null is treated as absent.
        let mut nulled = valid();
        nulled["linux_x86_64"] = serde_json::json!(null);
        nulled["windows_x86_64"] = serde_json::json!(null);
        let parsed_null = parse_latest_manifest(&nulled).unwrap();
        assert_eq!(parsed_null.linux_x86_64, None);
        assert_eq!(parsed_null.windows_x86_64, None);

        // Non-object, non-https URL, and invalid SHA-256 are rejected for each optional asset.
        for key in ["linux_x86_64", "windows_x86_64"] {
            let mut non_obj = valid();
            non_obj[key] = serde_json::json!("not-an-object");
            assert!(parse_latest_manifest(&non_obj).is_err(), "{key} non-object");

            let mut http_url = valid();
            http_url[key] = serde_json::json!({
                "url": "http://example.com/asset.zip",
                "sha256": "b".repeat(64)
            });
            assert!(parse_latest_manifest(&http_url).is_err(), "{key} http URL");

            let mut bad_sha = valid();
            bad_sha[key] = serde_json::json!({
                "url": "https://example.com/asset.zip",
                "sha256": "B".repeat(64)
            });
            assert!(parse_latest_manifest(&bad_sha).is_err(), "{key} uppercase sha");
        }
    }

    #[test]
    fn every_rule_rejects_with_a_reason() {
        let cases = [
            serde_json::json!(null),
            serde_json::json!([valid()]),
            serde_json::json!("not an object"),
        ];
        for value in cases {
            assert!(parse_latest_manifest(&value).is_err());
        }

        let mut mismatched = valid();
        mismatched["tag"] = serde_json::json!("v0.2.1");
        assert!(parse_latest_manifest(&mismatched).is_err());

        let mut prefixed = valid();
        prefixed["version"] = serde_json::json!("v0.2.0");
        assert!(parse_latest_manifest(&prefixed).is_err());

        let mut empty_notes = valid();
        empty_notes["notes_url"] = serde_json::json!("");
        assert!(parse_latest_manifest(&empty_notes).is_err());

        for bad_notes_url in [
            "file:///System/Applications/Calculator.app",
            "smb://evil.invalid/share",
            "http://insecure.invalid/notes",
            "javascript:alert(1)",
            "https://github.com/Wade11s/native-player/releases/tag/v0.2.0\n",
        ] {
            let mut bad = valid();
            bad["notes_url"] = serde_json::json!(bad_notes_url);
            assert!(
                parse_latest_manifest(&bad).is_err(),
                "expected rejection for notes_url {bad_notes_url:?}"
            );
        }

        let mut missing_asset = valid();
        missing_asset.as_object_mut().unwrap().remove("macos_arm64");
        assert!(parse_latest_manifest(&missing_asset).is_err());

        let mut insecure = valid();
        insecure["macos_arm64"]["url"] = serde_json::json!("http://insecure.invalid/x.dmg");
        assert!(parse_latest_manifest(&insecure).is_err());

        let mut short_sha = valid();
        short_sha["macos_arm64"]["sha256"] = serde_json::json!("ABC123");
        assert!(parse_latest_manifest(&short_sha).is_err());

        let mut upper_sha = valid();
        upper_sha["macos_arm64"]["sha256"] = serde_json::json!("A".repeat(64));
        assert!(parse_latest_manifest(&upper_sha).is_err());

        let mut bad_notes = valid();
        bad_notes["notes"] = serde_json::json!(12);
        assert!(parse_latest_manifest(&bad_notes).is_err());
    }

    #[test]
    fn prerelease_versions_are_valid_but_flagged() {
        let mut value = valid();
        value["version"] = serde_json::json!("0.2.0-rc.1");
        value["tag"] = serde_json::json!("v0.2.0-rc.1");
        let manifest = parse_latest_manifest(&value).unwrap();
        assert!(is_prerelease(&manifest));
    }
}
