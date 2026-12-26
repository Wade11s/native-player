//! The imported translation catalogs (P3.4, issue #28): the generated
//! dictionaries must be exactly the messages upstream's `lrelease` run compiles.
//!
//! `scripts/i18n/import_upstream_qm.py` turns GridPlayer's Qt `.ts` catalogs
//! into the TS dictionaries `src/features/i18n/catalogs/` holds, and into the
//! machine-readable dump this test reads (`catalogs-data.json`, generated from
//! the same data so the TS bundle never embeds it). The golden oracle under
//! `tests/fixtures/i18n/` records, message by message, the status upstream's
//! build gives it:
//!
//! - `2` human-approved (`type` absent) → compiled by `lrelease` (no
//!   `-nounfinished`) into the runtime `.qm`;
//! - `1` `type="unfinished"` **with text** (AI) → also compiled;
//! - `0` missing/empty → not compiled, the runtime shows the English source;
//! - `3` `type="vanished"` → excluded.
//!
//! So a generated translation may only come from a `1` or `2` message with
//! non-empty text, and its text must be the oracle's. This test checks every
//! entry of every language, and reconciles the oracle's per-language counts with
//! the golden manifest, so a wrong status mapping cannot pass as green.

use std::collections::{BTreeMap, BTreeSet};

const MANIFEST: &str = include_str!("../../../src/features/i18n/manifest.json");
const CATALOGS: &str = include_str!("../../../src/features/i18n/catalogs-data.json");
const ORACLE: &str = include_str!("fixtures/i18n/i18n_oracle.json");
const ORACLE_MANIFEST: &str = include_str!("fixtures/i18n/i18n_manifest.json");
const ENGLISH_BUNDLE: &str = include_str!("../../../locales/en-US.yml");

/// The upstream commit both the oracle and the generated catalogs are pinned to.
const PINNED_COMMIT: &str = "0d395209d6a59a98c64019ab0fbe92d147602f83";

/// The 19 catalogs upstream ships, sorted by code (English included).
const CODES: [&str; 19] = [
    "ar_SA", "cs_CZ", "de_DE", "en_US", "es_ES", "fr_FR", "hu_HU", "it_IT", "ja_JP", "ko_KR",
    "nl_NL", "no_NO", "pl_PL", "pt_BR", "ru_RU", "sv_SE", "vi_VN", "zh_CN", "zh_TW",
];

/// The app's own English bundle, as `section.key -> text` (the `_version: 1`
/// two-space YAML subset the app writes; `tests/settings_locales.rs` parses the
/// same shape).
fn english_bundle() -> BTreeMap<String, String> {
    let mut entries = BTreeMap::new();
    let mut section = String::new();
    for line in ENGLISH_BUNDLE.lines() {
        if line.trim().is_empty() || line.starts_with("_version:") {
            continue;
        }
        if !line.starts_with(' ') {
            section = line.trim_end_matches(':').to_string();
            continue;
        }
        let trimmed = line.trim();
        let Some((name, raw)) = trimmed.split_once(':') else {
            panic!("an English bundle line without a colon: {line:?}");
        };
        let text = raw.trim();
        let text = text
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'))
            .unwrap_or_else(|| panic!("an English bundle value is not quoted: {line:?}"));
        entries.insert(format!("{section}.{name}"), text.replace("\\\"", "\""));
    }
    entries
}

/// Whether `key` is one of the app's own bundle keys (`settings.title`): a
/// lower-case section, a dot, and an identifier. A source string with a dot in
/// it (`2.21:1`, an aspect ratio) is not one.
fn is_bundle_key(key: &str) -> bool {
    let Some((section, rest)) = key.split_once('.') else {
        return false;
    };
    let section_ok = section
        .chars()
        .next()
        .is_some_and(|first| first.is_ascii_lowercase())
        && section.chars().all(|c| c.is_ascii_alphanumeric());
    section_ok
        && !rest.is_empty()
        && rest
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The five `locales/*.yml` keys the catalogs carry for the Settings dialog.
const LOCAL_KEYS: [&str; 5] = [
    "settings.done",
    "settings.language",
    "settings.reset",
    "settings.title",
    "settings.volume",
];

/// The text and status of one oracle message (`[text, status, …]`).
fn oracle_text(entry: &serde_json::Value) -> (&str, u64) {
    let text = entry
        .get(0)
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let status = entry
        .get(1)
        .and_then(serde_json::Value::as_u64)
        .expect("an oracle entry's status");
    (text, status)
}

#[test]
fn the_generated_manifest_names_every_upstream_language_once() {
    let manifest: serde_json::Value = serde_json::from_str(MANIFEST).expect("manifest.json parses");
    assert_eq!(
        manifest["upstreamCommit"].as_str(),
        Some(PINNED_COMMIT),
        "the manifest records the pinned upstream commit"
    );

    let locales = manifest["locales"].as_array().expect("a locales array");
    assert_eq!(locales.len(), 19, "18 translated languages plus English");

    let codes: Vec<&str> = locales
        .iter()
        .map(|locale| locale["code"].as_str().expect("a code"))
        .collect();
    assert_eq!(codes, CODES, "sorted by upstream code, as upstream sorts");

    let mut non_english = 0;
    for locale in locales {
        let code = locale["code"].as_str().expect("a code");
        let tag = locale["tag"].as_str().expect("a tag");
        assert_eq!(
            tag,
            code.replace('_', "-"),
            "{code}: the tag is the code with dashes"
        );
        assert!(
            !locale["nativeName"].as_str().unwrap_or_default().is_empty(),
            "{code}: a native name"
        );
        assert!(
            !locale["englishName"].as_str().unwrap_or_default().is_empty(),
            "{code}: an English name"
        );
        let checked = locale["checked"].as_u64().expect("a checked share");
        let ai = locale["ai"].as_u64().expect("an AI share");
        assert!(checked <= 100 && ai <= 100, "{code}: shares are percentages");
        assert!(locale["authors"].is_array(), "{code}: an authors list");
        if code == "en_US" {
            assert_eq!(
                locale["runtimeCompiledCount"].as_u64(),
                Some(0),
                "English is the source language: upstream compiles no en_US .qm"
            );
        } else {
            non_english += 1;
        }
    }
    assert_eq!(non_english, 18, "18 languages GridPlayer translates");

    // The dictionary sizes the manifest publishes are the generated catalogs'.
    let catalogs: serde_json::Value = serde_json::from_str(CATALOGS).expect("catalogs-data parses");
    assert_eq!(catalogs["upstreamCommit"].as_str(), Some(PINNED_COMMIT));
    for locale in locales {
        let tag = locale["tag"].as_str().expect("a tag");
        let dictionary = catalogs["locales"][tag]
            .as_object()
            .unwrap_or_else(|| panic!("{tag}: a generated catalog"));
        assert_eq!(
            dictionary.len() as u64,
            locale["dictionaryKeyCount"]
                .as_u64()
                .expect("a dictionary size"),
            "{tag}: dictionaryKeyCount is the catalog's key count"
        );
    }
}

#[test]
fn the_oracle_manifest_reconciles_with_the_oracle_messages() {
    // The oracle files are committed byte-for-byte (11,871 and 9,774,657 bytes
    // at the pinned commit); their sizes and commit are a cheap drift guard,
    // the `shasum` check in the verification log is the exact one.
    assert_eq!(ORACLE_MANIFEST.len(), 11_871, "the oracle manifest's bytes");
    assert_eq!(ORACLE.len(), 9_774_657, "the oracle messages' bytes");

    let oracle: serde_json::Value = serde_json::from_str(ORACLE).expect("the oracle parses");
    let oracle_manifest: serde_json::Value =
        serde_json::from_str(ORACLE_MANIFEST).expect("the oracle manifest parses");
    assert_eq!(
        oracle["manifest"]["upstream_commit"].as_str(),
        Some(PINNED_COMMIT)
    );
    assert_eq!(
        oracle_manifest["upstream_commit"].as_str(),
        Some(PINNED_COMMIT),
        "the oracle and the generated catalogs share the pinned commit"
    );

    let recorded = oracle_manifest["locales"].as_array().expect("oracle locales");
    assert_eq!(recorded.len(), 19, "the oracle covers every upstream catalog");

    // The generated manifest carries the same per-status counts the generator
    // computed from the `.ts` XML; `--check` reconciles them with this file, and
    // this test keeps the committed numbers in step too.
    let generated: serde_json::Value = serde_json::from_str(MANIFEST).expect("manifest.json");
    let generated_locales = generated["locales"].as_array().expect("manifest locales");
    assert_eq!(generated_locales.len(), recorded.len());

    for (locale, expected) in generated_locales.iter().zip(recorded) {
        let stem = expected["stem"].as_str().expect("a stem");
        assert_eq!(locale["code"].as_str(), Some(stem), "same language order");

        let messages = locale["messages"].as_object().expect("status counts");
        let count = |field: &str| messages[field].as_u64().expect("a status count");
        let oracle_count = |field: &str| {
            expected[field]
                .as_u64()
                .unwrap_or_else(|| panic!("{stem}: {field}"))
        };

        for (ours, theirs, what) in [
            ("total", "total_messages", "total messages"),
            ("status0", "missing_empty_fallback_to_source", "status 0"),
            ("status1", "ai_unfinished_with_text_compiled", "status 1"),
            ("status2", "human_finished_compiled", "status 2"),
            ("status3", "vanished_excluded_from_runtime", "status 3"),
            ("runtime", "runtime_compiled_strings", "the runtime dictionary"),
        ] {
            assert_eq!(count(ours), oracle_count(theirs), "{stem}: {what}");
        }

        // The `lrelease` rule, read off the oracle manifest itself.
        assert_eq!(
            count("total"),
            count("status0") + count("status1") + count("status2") + count("status3"),
            "{stem}: every message has one status"
        );
        assert_eq!(
            count("runtime"),
            count("status1") + count("status2"),
            "{stem}: statuses 1 and 2 are what the .qm holds"
        );
    }

    // The oracle's message map (keyed by context+source) collapses repeated
    // messages, so its unique status counts can be smaller than the manifest's
    // but never larger.
    let entries = oracle["entries_by_locale"].as_object().expect("entries");
    assert_eq!(entries.len(), 19);
    for (stem, messages) in entries {
        let messages = messages.as_object().expect("a message map");
        let mut compiled = 0usize;
        for entry in messages.values() {
            let (text, status) = oracle_text(entry);
            if status == 1 || status == 2 {
                assert!(!text.is_empty(), "{stem}: a compiled message has text");
                compiled += 1;
            }
        }
        let recorded = recorded
            .iter()
            .find(|locale| locale["stem"].as_str() == Some(stem.as_str()))
            .expect("a recorded language");
        assert!(
            compiled as u64 <= recorded["runtime_compiled_strings"].as_u64().expect("runtime"),
            "{stem}: unique compiled messages fit the runtime dictionary"
        );
    }
}


#[test]
fn every_generated_translation_is_a_compiled_upstream_message() {
    let oracle: serde_json::Value = serde_json::from_str(ORACLE).expect("the oracle parses");
    let entries = oracle["entries_by_locale"].as_object().expect("entries");
    let catalogs: serde_json::Value = serde_json::from_str(CATALOGS).expect("catalogs-data");
    let dictionaries = catalogs["locales"].as_object().expect("catalogs");

    let bundle = english_bundle();
    let mut checked = 0usize;
    let mut dotted_checked = 0usize;

    for (tag, dictionary) in dictionaries {
        let code = tag.replace('-', "_");
        let messages = entries
            .get(&code)
            .unwrap_or_else(|| panic!("{tag}: an oracle catalog"));
        let messages = messages.as_object().expect("a message map");

        for (key, value) in dictionary.as_object().expect("a dictionary") {
            let text = value
                .as_str()
                .unwrap_or_else(|| panic!("{tag}: {key} is a string"));
            assert!(!text.is_empty(), "{tag}: {key} is non-empty");
            assert!(
                !text.contains('\u{4}'),
                "{tag}: {key} carries no oracle key separator"
            );
            assert!(
                !text.contains("<numerusform"),
                "{tag}: {key} is not raw XML"
            );

            if is_bundle_key(key) {
                // An app-bundle key (the Settings dialog's `settings.*`). Every
                // added language carries the English bundle's text, except the
                // five it has a real upstream translation for.
                assert_ne!(tag, "en-US", "English keeps its own bundle's strings");
                let english = bundle.get(key).unwrap_or_else(|| {
                    panic!("{tag}: {key} is not a key of locales/en-US.yml")
                });
                if !LOCAL_KEYS.contains(&key.as_str()) {
                    // The keys without an upstream translation carry the
                    // English text verbatim (clean fallback, no marker).
                    assert_eq!(text, english, "{tag}: {key} falls back to English");
                }
                dotted_checked += 1;
                continue;
            }

            if tag == "en-US" {
                // English is the source language: a pair maps to its source,
                // a plain key to itself.
                let expected = key.split_once("::").map_or(key.as_str(), |(_, source)| source);
                assert_eq!(text, expected, "English maps {key} to its source");
                checked += 1;
                continue;
            }

            // A `context::source` key is one message; a plain key is the
            // context-free representative the importer picks, so any context
            // with that text and a compiled status backs it.
            if let Some((context, source)) = key.split_once("::") {
                let oracle_key = format!("{context}\u{4}{source}");
                let entry = messages.get(&oracle_key).unwrap_or_else(|| {
                    panic!("{tag}: {key} is not an upstream message of {context}")
                });
                let (expected, status) = oracle_text(entry);
                assert!(status == 1 || status == 2, "{tag}: {key} compiles");
                assert_eq!(text, expected, "{tag}: {key} is upstream's text");
                checked += 1;
                continue;
            }

            let backs_it = messages.iter().any(|(oracle_key, entry)| {
                let Some((_, source)) = oracle_key.split_once('\u{4}') else {
                    return false;
                };
                if source != key {
                    return false;
                }
                let (expected, status) = oracle_text(entry);
                (status == 1 || status == 2) && expected == text
            });
            assert!(
                backs_it,
                "{tag}: {key} = {text:?} has no compiled upstream message"
            );
            checked += 1;
        }
    }

    assert!(checked > 1_000, "every language's entries were checked: {checked}");
    assert_eq!(
        dotted_checked,
        bundle.len() * 17,
        "the app's English bundle keys in the 17 languages the app does not bundle"
    );
}

#[test]
fn a_language_never_carries_a_key_english_does_not_have() {
    let catalogs: serde_json::Value = serde_json::from_str(CATALOGS).expect("catalogs-data");
    let dictionaries = catalogs["locales"].as_object().expect("catalogs");
    let english: BTreeSet<&str> = dictionaries["en-US"]
        .as_object()
        .expect("English")
        .keys()
        .map(String::as_str)
        .collect();

    let bundle = english_bundle();
    for (tag, dictionary) in dictionaries {
        if tag == "en-US" {
            continue;
        }
        for key in dictionary.as_object().expect("a dictionary").keys() {
            if is_bundle_key(key) {
                assert!(
                    bundle.contains_key(key),
                    "{tag}: {key} is a key of locales/en-US.yml"
                );
                continue;
            }
            assert!(
                english.contains(key.as_str()),
                "{tag}: {key} is a source English has"
            );
        }
    }
}

#[test]
fn the_catalogs_hold_the_sources_the_ui_asks_for() {
    // The context pair that proves a context changes a translation (German
    // translates `Speed` differently in the menus and in the overlay).
    let catalogs: serde_json::Value = serde_json::from_str(CATALOGS).expect("catalogs-data");
    let german = catalogs["locales"]["de-DE"]
        .as_object()
        .expect("the German catalog");
    let actions = german
        .get("Actions::Speed")
        .and_then(serde_json::Value::as_str);
    let overlay = german
        .get("Show Overlay::Speed")
        .and_then(serde_json::Value::as_str);
    assert!(actions.is_some(), "German has the Actions Speed text");
    assert!(overlay.is_some(), "German has the overlay Speed text");
    assert_ne!(actions, overlay, "the two contexts differ in German");

    let counts: BTreeMap<&str, usize> = catalogs["locales"]
        .as_object()
        .expect("catalogs")
        .iter()
        .map(|(tag, dictionary)| (tag.as_str(), dictionary.as_object().map_or(0, |d| d.len())))
        .collect();
    assert_eq!(counts.len(), 19);
    for (tag, count) in &counts {
        assert!(*count > 50, "{tag}: a filtered, usable catalog");
    }
}
