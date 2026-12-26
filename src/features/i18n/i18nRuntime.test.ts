// The i18n runtime's pure tests (P3.4, issue #28): the generated catalogs, the
// fallback rules behind `tSource`/`tc`/`tPlural`, the plural categories and the
// system-language mapping table.
//
// These run with no app open. `setLocale` is process-wide, so every test that
// changes it restores `"en-US"` in a `finally`; `initializeI18n` is idempotent,
// so the first test that needs the catalogs merges them and the rest reuse them.
import { expect, test } from "nsh/test";
import { locale } from "nsh";
import { setLocale } from "nsh/i18n";

import { setLocale as setLocaleForTest } from "nsh/i18n";
import { LOCALE_MANIFEST, CROWDIN_PROJECT_URL, UPSTREAM_COMMIT } from "./manifest";
import {
  REQUIRED_CONTEXT_SOURCES,
  REQUIRED_SOURCES,
} from "./requiredSources";
import {
  applyLanguageSetting,
  availableLocaleTags,
  initializeI18n,
  isI18nInitialized,
  languageChoices,
  localeMeta,
  resolveSystemLocaleTag,
  runtimeAvailableLocales,
  systemLanguageSetting,
} from "./runtime";
import {
  applyPositional,
  contextKey,
  dictionaryChain,
  interpolate,
  isMissingMarker,
  pluralCategory,
  tPlural,
  tSource,
  tc,
  tp,
  translatedText,
} from "./t";
import { errorDetails, friendlyErrorText, friendlyErrorTextFor } from "./errors";
import {
  localizedOverlayLabels,
  overlayLabel,
  overlayMuteLabel,
  overlayPlaybackLabel,
} from "./overlayLabels";

/** Run `body` with the app in `tag`, restoring English whatever happens. */
function inLocale(tag: string, body: () => void): void {
  try {
    initializeI18n();
    setLocaleForTest(tag);
    expect(locale()).toBe(tag);
    body();
  } finally {
    setLocaleForTest("en-US");
  }
}

test("initializeI18n merges the catalogs once and names the 19 languages", () => {
  const tags = initializeI18n();
  expect(tags.length).toBe(19);
  expect(tags).toContain("de-DE");
  expect(tags).toContain("ar-SA");
  expect(tags).toContain("zh-CN");
  expect(tags).toContain("en-US");
  expect(isI18nInitialized()).toBe(true);

  // Idempotent: a second call changes nothing and answers the same languages.
  const again = initializeI18n();
  expect(again).toEqual(tags);
  expect(runtimeAvailableLocales()).toContain("de-DE");
});

test("the manifest carries upstream's attribution, progress and commit", () => {
  expect(UPSTREAM_COMMIT).toBe("0d395209d6a59a98c64019ab0fbe92d147602f83");
  expect(CROWDIN_PROJECT_URL).toBe("https://crowdin.com/project/gridplayer");
  expect(LOCALE_MANIFEST.length).toBe(19);
  expect(LOCALE_MANIFEST.filter((entry) => entry.tag !== "en-US").length).toBe(18);

  const german = localeMeta("de-DE");
  expect(german).not.toBeNull();
  expect(german?.code).toBe("de_DE");
  expect(german?.nativeName).toBe("Deutsch");
  expect(german?.englishName).toBe("German");
  expect(german?.checked).toBe(9);
  expect(german?.ai).toBe(91);
  expect(german?.runtimeCompiledCount).toBe(2364);
  expect(german?.authors.map((author) => author.name)).toContain("DominikPott");

  // No flag emoji anywhere: the issue forbids them as language icons.
  const flags = /[\u{1F1E6}-\u{1F1FF}]/u;
  for (const entry of LOCALE_MANIFEST) {
    expect(flags.test(entry.nativeName)).toBe(false);
    expect(flags.test(entry.englishName)).toBe(false);
  }

  // The order is upstream's: by code, English included.
  const codes = LOCALE_MANIFEST.map((entry) => entry.code);
  expect(codes).toEqual([
    "ar_SA",
    "cs_CZ",
    "de_DE",
    "en_US",
    "es_ES",
    "fr_FR",
    "hu_HU",
    "it_IT",
    "ja_JP",
    "ko_KR",
    "nl_NL",
    "no_NO",
    "pl_PL",
    "pt_BR",
    "ru_RU",
    "sv_SE",
    "vi_VN",
    "zh_CN",
    "zh_TW",
  ]);
});

test("every required source has an English dictionary entry and a language one", () => {
  initializeI18n();
  for (const source of REQUIRED_SOURCES) {
    const english = translatedText("en-US", source);
    expect(english).not.toBeNull();
    expect(english?.text).toBe(source);
  }
  for (const pair of REQUIRED_CONTEXT_SOURCES) {
    const key = contextKey(pair.context, pair.source);
    const english = translatedText("en-US", key);
    expect(english).not.toBeNull();
    expect(english?.text).toBe(pair.source);
  }
});

test("tSource shows the language's text, and English when the string is missing", () => {
  inLocale("en-US", () => {
    expect(tSource("Mute")).toBe("Mute");
    expect(tSource("Aspect Ratio")).toBe("Aspect Ratio");
  });

  inLocale("de-DE", () => {
    expect(tSource("Mute")).toBe("Stummschalten");
    expect(tSource("Aspect Ratio")).toBe("Seitenverhältnis");
    expect(tSource("Subtitles")).toBe("Untertitel");
    // Upstream has no German text for these: the English source shows.
    expect(tSource("Close Video")).toBe("Close Video");
    expect(tSource("No Audio Tracks")).toBe("No Audio Tracks");
    // A string no catalog knows (a probe) is its own English text, never a
    // `<locale>.<key>` marker or a raw key.
    expect(tSource("__nonexistent_source_probe_xyz__")).toBe("__nonexistent_source_probe_xyz__");
  });

  inLocale("ja-JP", () => {
    expect(tSource("Mute")).toBe("ミュート");
    expect(tSource("Aspect Ratio")).toBe("アスペクト比");
  });

  inLocale("fr-FR", () => {
    expect(tSource("Mute")).toBe("Muet");
    expect(tSource("Subtitles")).toBe("Sous-titres");
  });

  inLocale("ar-SA", () => {
    expect(tSource("Mute")).toBe("كتم الصوت");
    expect(tSource("Subtitles")).toBe("الترجمة");
  });
});

test("tc keeps Qt's contexts apart and falls back cleanly", () => {
  inLocale("de-DE", () => {
    // German translates `Speed` differently in the menus and in the overlay.
    expect(tc("Actions", "Speed")).toBe("Wiedergabegeschwindigkeit");
    expect(tc("Show Overlay", "Speed")).toBe("Geschwindigkeit");
    expect(tc("Actions", "Speed")).not.toBe(tc("Show Overlay", "Speed"));

    // A context the catalogs lack falls back to the context-free text.
    expect(tc("No Such Context", "Mute")).toBe("Stummschalten");
    // …and a source neither has falls back to English, never a marker.
    expect(tc("No Such Context", "__nonexistent_source_probe_xyz__")).toBe(
      "__nonexistent_source_probe_xyz__",
    );
    // The separator never reaches the UI.
    expect(tc("Actions", "Speed")).not.toContain("::");
    expect(tSource("Mute")).not.toContain("::");
  });

  inLocale("de-DE", () => {
    expect(tc("Video Error", "File")).toBe("Datei");
    expect(tc("Video Error", "Network")).toBe("Netzwerk");
  });
});

test("a missing translation is detected by its marker, not by its text", () => {
  // nsh/i18n answers `<locale>.<key>` for a key no language has; measured as
  // `"de-DE.<key>"` on NSH 0.10.1.
  expect(isMissingMarker("de-DE.Mute", "Mute")).toBe(true);
  expect(isMissingMarker("en-US.__nope__", "__nope__")).toBe(true);
  expect(isMissingMarker("Mute", "Mute")).toBe(false);
  expect(isMissingMarker("Stummschalten", "Mute")).toBe(false);
  // A real translation that ends with the key after a dot is not a marker.
  expect(isMissingMarker("Bitte. Mute", "Mute")).toBe(false);
});

test("placeholders: named %{name} through t, positional {} after the lookup", () => {
  inLocale("en-US", () => {
    expect(tSource("Videos: %{count}", { count: 3 })).toBe("Videos: 3");
    expect(tSource("Videos: {}", { args: [4] })).toBe("Videos: 4");
  });

  inLocale("de-DE", () => {
    expect(tSource("Videos: {}", { args: [7] })).toBe("Videos: 7");
  });

  inLocale("fr-FR", () => {
    expect(tSource("Videos: {}", { args: ["2"] })).toBe("Vidéos : 2");
  });

  // Pure helpers, for the fallback paths.
  expect(applyPositional("A {} and {}", { args: ["b", "c"] })).toBe("A b and c");
  expect(applyPositional("A {}", null)).toBe("A {}");
  expect(interpolate("%{count} videos", { count: 2 })).toBe("2 videos");
  expect(interpolate("%{missing} left", {})).toBe("%{missing} left");
});

test("plurals: English grammar, CLDR categories, %{count} filled", () => {
  inLocale("en-US", () => {
    expect(tp("%{count} video", "%{count} videos", 0)).toBe("0 videos");
    expect(tp("%{count} video", "%{count} videos", 1)).toBe("1 video");
    expect(tp("%{count} video", "%{count} videos", 2)).toBe("2 videos");
    expect(tPlural("%{count} video", "%{count} videos", 21)).toBe("21 videos");
  });

  expect(pluralCategory("en", 1)).toBe("one");
  expect(pluralCategory("en", 0)).toBe("other");
  expect(pluralCategory("de-DE", 1)).toBe("one");
  expect(pluralCategory("fr-FR", 0)).toBe("one");
  expect(pluralCategory("ja-JP", 2)).toBe("other");
  expect(pluralCategory("zh-CN", 1)).toBe("other");
  expect(pluralCategory("ru-RU", 1)).toBe("one");
  expect(pluralCategory("ru-RU", 2)).toBe("few");
  expect(pluralCategory("ru-RU", 5)).toBe("many");
  expect(pluralCategory("pl-PL", 2)).toBe("few");
  expect(pluralCategory("cs-CZ", 4)).toBe("few");
  expect(pluralCategory("ar-SA", 0)).toBe("zero");
  expect(pluralCategory("ar-SA", 1)).toBe("one");
  expect(pluralCategory("ar-SA", 2)).toBe("two");
  expect(pluralCategory("ar-SA", 5)).toBe("few");
  expect(pluralCategory("ar-SA", 20)).toBe("many");
});

test("the dictionary chain follows nsh/i18n's documented fallbacks", () => {
  expect(dictionaryChain("de-DE")).toEqual(["de-DE", "de", "en-US"]);
  expect(dictionaryChain("zh-Hant-TW")).toEqual(["zh-Hant-TW", "zh-Hant", "zh", "en-US"]);
  expect(dictionaryChain("en-US")).toEqual(["en-US", "en"]);
  expect(dictionaryChain("en-GB")).toEqual(["en-GB", "en", "en-US"]);
});

test("the system language mapping covers every shipped language and region", () => {
  // Exact and shorter tags, then the region/script rules the issue names.
  const cases: [string, string][] = [
    ["de-DE", "de_DE"],
    ["de", "de_DE"],
    ["de-AT", "de_DE"],
    ["de-CH", "de_DE"],
    ["fr-FR", "fr_FR"],
    ["fr-CA", "fr_FR"],
    ["es-ES", "es_ES"],
    ["es-MX", "es_ES"],
    ["es-419", "es_ES"],
    ["it-IT", "it_IT"],
    ["nl-NL", "nl_NL"],
    ["nl-BE", "nl_NL"],
    ["sv-SE", "sv_SE"],
    ["no-NO", "no_NO"],
    ["nb-NO", "no_NO"],
    ["nn", "no_NO"],
    ["pl-PL", "pl_PL"],
    ["cs-CZ", "cs_CZ"],
    ["hu-HU", "hu_HU"],
    ["ru-RU", "ru_RU"],
    ["ja-JP", "ja_JP"],
    ["ko-KR", "ko_KR"],
    ["vi-VN", "vi_VN"],
    ["ar-SA", "ar_SA"],
    ["ar-EG", "ar_SA"],
    ["zh-Hans", "zh_CN"],
    ["zh-CN", "zh_CN"],
    ["zh-SG", "zh_CN"],
    ["zh-Hant", "zh_TW"],
    ["zh-TW", "zh_TW"],
    ["zh-HK", "zh_TW"],
    ["zh-MO", "zh_TW"],
    ["zh", "zh_CN"],
    ["pt-BR", "pt_BR"],
    ["pt", "pt_BR"],
    ["pt-PT", "pt_BR"],
    ["en", "en_US"],
    ["en-US", "en_US"],
    ["en-GB", "en_US"],
    ["uk-UA", "en_US"],
    ["th-TH", "en_US"],
    ["xx-YY", "en_US"],
    ["", "en_US"],
  ];

  for (const [preferred, expected] of cases) {
    expect(systemLanguageSetting([preferred])).toBe(expected);
  }

  // The first preferred language this build ships wins.
  expect(resolveSystemLocaleTag(["uk-UA", "de-AT", "en-US"])).toBe("de-DE");
  expect(resolveSystemLocaleTag(["zh-Hant-HK"])).toBe("zh-TW");
  expect(resolveSystemLocaleTag(["xx-YY"])).toBe("en-US");
  expect(resolveSystemLocaleTag([])).toBe("en-US");
  // A restricted availability list is honoured.
  expect(resolveSystemLocaleTag(["de-CH"], ["en-US"])).toBe("en-US");
});

test("applying a setting switches the app's language immediately", () => {
  try {
    initializeI18n();
    expect(applyLanguageSetting("de_DE")).toBe("de-DE");
    expect(locale()).toBe("de-DE");
    expect(tSource("Mute")).toBe("Stummschalten");

    // `system` follows the user's languages; this host's is English.
    expect(applyLanguageSetting("system")).toBeNull();
    expect(locale()).toBe("en-US");
    expect(tSource("Mute")).toBe("Mute");
  } finally {
    setLocaleForTest("en-US");
  }
});

test("the selector's choices list the system, English and 18 languages", () => {
  initializeI18n();
  const choices = languageChoices();
  expect(choices.length).toBe(20);
  expect(choices[0]?.value).toBe("system");
  expect(choices[0]?.tag).toBeNull();
  expect(choices[1]?.value).toBe("en_US");
  expect(choices[1]?.nativeName).toBe("English");

  const german = choices.find((choice) => choice.value === "de_DE");
  expect(german?.nativeName).toBe("Deutsch");
  expect(german?.englishName).toBe("German");
  expect(german?.checked).toBe(9);
  expect(german?.ai).toBe(91);

  // The 18 translated languages, by upstream code order, after English.
  const codes = choices.slice(2).map((choice) => choice.tag);
  expect(codes.length).toBe(18);
  expect(codes).not.toContain("en-US");
  expect(codes).toContain("ar-SA");
  expect(codes).toContain("zh-TW");
});

test("friendly error text translates while the technical text stays verbatim", () => {
  inLocale("de-DE", () => {
    expect(friendlyErrorText("file")).toBe("Datei");
    expect(friendlyErrorText("network")).toBe("Netzwerk");
    expect(friendlyErrorTextFor("plain message")).toBe("plain message");

    const details = errorDetails("file", "mpv: cannot open /tmp/x.mkv");
    expect(details.message).toBe("Datei");
    expect(details.technicalDetails).toBe("mpv: cannot open /tmp/x.mkv");
    expect(details.message).not.toBe(details.technicalDetails);
  });

  inLocale("en-US", () => {
    expect(friendlyErrorText("file")).toBe("File");
    expect(errorDetails("player", "  ").technicalDetails).toBe("Player");
  });
});

test("the overlay labels follow the language and the cell's state", () => {
  inLocale("de-DE", () => {
    expect(overlayLabel("play")).toBe("Abspielen");
    expect(overlayLabel("pause")).toBe("Pause");
    expect(overlayPlaybackLabel(true)).toBe("Pause");
    expect(overlayPlaybackLabel(false)).toBe("Abspielen");
    expect(overlayMuteLabel(false)).toBe("Stummschalten");
    expect(overlayMuteLabel(true)).toBe("Stummschaltung aufheben");

    const labels = localizedOverlayLabels();
    expect(labels.volume).toBe("Lautstärke");
    // No upstream German text: English, the documented fallback.
    expect(labels.closeVideo).toBe("Close Video");
  });
});

test("the generated catalogs never carry an empty or raw-key value", () => {
  initializeI18n();
  for (const tag of availableLocaleTags()) {
    for (const source of REQUIRED_SOURCES) {
      const found = translatedText(tag, source);
      if (found !== null) {
        expect(found.text.length).toBeGreaterThan(0);
        expect(found.text).not.toContain("::");
      }
    }
  }
  // The English catalog is complete, so the fallback always has text.
  for (const source of ["Mute", "Subtitles", "Videos: {}", "%{count} videos"]) {
    expect(translatedText("en-US", source)?.text).toBe(source);
  }
});

test("the system choice resolves the user's language past a setLocale(null) limit", () => {
  try {
    initializeI18n();
    setLocaleForTest("de-DE");
    expect(locale()).toBe("de-DE");

    // Measured on NSH 0.10.1: `setLocale(null)` after an explicit tag keeps
    // that tag (`locale()` still answers `de-DE`), although the docs say it
    // follows the user again. `applyLanguageSetting("system")` therefore
    // resolves the user's languages itself after setting `null`.
    setLocaleForTest(null);
    expect(locale()).toBe("de-DE");

    expect(applyLanguageSetting("system")).toBeNull();
    expect(locale()).toBe("en-US");
    expect(tSource("Mute")).toBe("Mute");
  } finally {
    setLocale("en-US");
  }
});
