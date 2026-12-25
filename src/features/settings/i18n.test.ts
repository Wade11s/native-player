// The settings feature's locale seams (P1.9, issue #15): the selector's options
// and the setting ↔ BCP 47 tag conversion.
//
// These are pure functions over `nsh/i18n`'s bundles; nothing here changes the
// running app's locale (`setLocale` is app-wide and would leak into the shared
// test process), and no native module is involved.
import { expect, test } from "nsh/test";

import {
  languageOptions,
  languageSettingFor,
  localeTagFor,
  shippedLocales,
  SYSTEM_LANGUAGE,
} from "./i18n";

test("the selector offers the system choice and one option per shipped language", () => {
  const options = languageOptions();
  const values = options.map((option) => option.value);

  // No duplicates: two entries that write the same setting would only confuse.
  expect(new Set(values).size).toBe(values.length);
  expect(values.filter((value) => value === SYSTEM_LANGUAGE)).toEqual([SYSTEM_LANGUAGE]);
  expect(values.filter((value) => value === "en_US")).toEqual(["en_US"]);
  expect(values.filter((value) => value === "zh_CN")).toEqual(["zh_CN"]);

  // `availableLocales()` answers `en-US`; it must never become a second English
  // entry titled with its raw tag.
  expect(values).not.toContain("en-US");
  expect(values).not.toContain("en");
  expect(shippedLocales()).not.toContain("en-US");

  // Every option after the system one names a language, not a raw tag.
  for (const value of values.slice(1)) {
    expect(value).toBe(value.replace(/-/g, "_"));
  }

  // Every visible title is non-empty.
  for (const option of options) {
    expect(option.title.length).toBeGreaterThan(0);
  }
});

test("a locale tag and its setting value convert both ways", () => {
  expect(languageSettingFor("zh-CN")).toBe("zh_CN");
  expect(languageSettingFor("en-US")).toBe("en_US");

  expect(localeTagFor("zh_CN")).toBe("zh-CN");
  expect(localeTagFor("en_US")).toBe("en-US");
  expect(localeTagFor("")).toBeNull();
  expect(localeTagFor(SYSTEM_LANGUAGE)).toBeNull();
  expect(localeTagFor(" system ")).toBeNull();
});
