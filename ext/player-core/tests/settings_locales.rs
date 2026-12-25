//! The app's locale files (issue #15): `locales/en-US.yml` and
//! `locales/zh-CN.yml` must carry the same keys, the same `%{name}` parameters
//! and real translations.
//!
//! nsh reads `locales/` itself (`nsh-i18n-0.10.1`: `LOCALES_DIR` beside
//! `nsh.json`, `_version: 1` per-language files), so there is no generator to
//! keep them in step: this test is that keeper. It parses the two-space-indented
//! YAML subset the files are written in — keys only, no values interpreted —
//! which is enough to prove parity and is dependency-free (the crate adds no
//! YAML parser for a test).

use std::collections::{BTreeMap, BTreeSet};

const ENGLISH: &str = include_str!("../../../locales/en-US.yml");
const CHINESE: &str = include_str!("../../../locales/zh-CN.yml");

/// One locale file's flat keys (`section.key` or `key`) and their values.
fn parse_locale(text: &str) -> BTreeMap<String, String> {
    let mut entries = BTreeMap::new();
    let mut path: Vec<&str> = Vec::new();

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        let indent = line.len() - line.trim_start().len();
        let Some((name, value)) = trimmed.split_once(':') else {
            panic!("a locale line without a colon: {line:?}");
        };
        let name = name.trim();
        let depth = indent / 2;

        // `-` list items are not used in the files; a quoted value's own colons
        // come after the first one, so splitting once is enough.
        let value = value.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'))
            .unwrap_or(value)
            .to_owned();

        path.truncate(depth);
        path.push(name);

        if name == "_version" {
            continue;
        }

        if value.is_empty() {
            // A section heading; its keys follow.
            continue;
        }

        entries.insert(path.join("."), value);
    }

    entries
}

/// The `%{name}` placeholders a translation uses, sorted.
fn placeholders(value: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut rest = value;

    while let Some(start) = rest.find("%{") {
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            break;
        };
        found.insert(after[..end].to_owned());
        rest = &after[end + 1..];
    }

    found
}

#[test]
fn both_locale_files_are_version_1_and_hold_the_same_keys() {
    assert!(
        ENGLISH.contains("_version: 1"),
        "en-US.yml declares the per-language format"
    );
    assert!(
        CHINESE.contains("_version: 1"),
        "zh-CN.yml declares the per-language format"
    );

    let english = parse_locale(ENGLISH);
    let chinese = parse_locale(CHINESE);

    assert!(
        english.len() >= 90,
        "the English catalog covers the P1 UI strings: {}",
        english.len(),
    );
    assert_eq!(
        chinese.keys().collect::<Vec<_>>(),
        english.keys().collect::<Vec<_>>(),
        "the two locales carry exactly the same keys",
    );
}

#[test]
fn every_key_uses_the_same_placeholders_in_both_languages() {
    let english = parse_locale(ENGLISH);
    let chinese = parse_locale(CHINESE);
    let mut compared = 0;

    for (key, value) in &english {
        let translation = chinese.get(key).unwrap_or_else(|| panic!("{key} is translated"));
        assert_eq!(
            placeholders(translation),
            placeholders(value),
            "{key} must use the same %{{name}} parameters in both languages",
        );
        compared += 1;
    }

    assert!(compared >= 90);
}

#[test]
fn the_chinese_file_really_is_chinese_and_the_english_one_is_not() {
    let english = parse_locale(ENGLISH);
    let chinese = parse_locale(CHINESE);

    let has_cjk = |text: &str| text.chars().any(|character| ('\u{4e00}'..='\u{9fff}').contains(&character));

    assert!(
        !english.values().any(|value| has_cjk(value)),
        "no English value holds Chinese characters",
    );

    let translated = chinese.values().filter(|value| has_cjk(value)).count();
    assert!(
        translated >= 80,
        "the Chinese catalog is translated, not copied: {translated} values hold Chinese",
    );
}

#[test]
fn the_keys_the_settings_feature_uses_are_all_there() {
    let english = parse_locale(ENGLISH);

    for key in [
        "settings.title",
        "settings.description",
        "settings.done",
        "settings.reset",
        "settings.overridden",
        "settings.sectionGeneral",
        "settings.sectionPlayback",
        "settings.sectionOverlay",
        "settings.sectionMouse",
        "settings.sectionGrid",
        "settings.language",
        "settings.languageSystem",
        "settings.appearance",
        "settings.unsavedChanges",
        "settings.unsavedAsk",
        "settings.unsavedDiscard",
        "settings.unsavedAutoSaveDiscard",
        "settings.unsavedAutoSaveAsk",
        "notices.remoteSkipped",
        "notices.missingSkipped",
        "notices.unreadableSkipped",
        "notices.playlistSaveFailed",
        "notices.playlistSaved",
        "notices.missingFile",
        "unsaved.title",
        "unsaved.titleUntitled",
        "unsaved.description",
        "unsaved.save",
        "unsaved.discard",
        "unsaved.cancel",
    ] {
        assert!(english.contains_key(key), "{key} is in the catalog");
    }
}
