// The i18n feature's runtime (P3.4, issue #28): loading the imported catalogs,
// the system-language mapping and the `player/language` setting's values.
//
// The catalogs come from `scripts/i18n/import_upstream_qm.py` (GridPlayer's Qt
// translations, filtered to the strings this UI uses) and reach the runtime
// only through `initializeI18n()`, which merges them with
// `nsh/i18n`'s `addTranslations` once. Nothing here runs at import time: the
// dictionary surface is process-wide, so a module side effect would change
// every other test and feature that shares the process.
//
// Why `addTranslations` and not `locales/*.yml`: `nsh-i18n` collects every
// `.yml`/`.yaml`/`.json`/`.toml` file in `locales/` as a locale file
// (`nsh-i18n-0.10.1/src/lib.rs`, `LOCALES_DIR`), so 18 generated languages
// there would also make `nsh check` type-check 18 more bundles, and the
// manifest JSON could not live beside them. The generated TS modules keep the
// app's own two bundles and their keys untouched (ADR `0021`).

import { localeSettings, signal, type Accessor } from "nsh";
import { addTranslations, availableLocales, setLocale } from "nsh/i18n";

import { languageSettingFor, localeTagFor, SYSTEM_LANGUAGE } from "../settings/i18n";
import { UPSTREAM_ADD_TRANSLATIONS } from "./catalogs";
import { LOCALE_MANIFEST, type LocaleMeta } from "./manifest";
import { ENGLISH_TAG, normalizeTag } from "./t";

/** Whether `initializeI18n` already merged the catalogs (process-wide). */
let initialized = false;

/** The language tags this build ships, sorted (English included). */
export function availableLocaleTags(): readonly string[] {
  return LOCALE_MANIFEST.map((locale) => locale.tag);
}

/**
 * Merge the imported catalogs into `nsh/i18n`'s dictionary, once.
 *
 * Idempotent: a second call is a no-op. Call it once at startup (or from a
 * component the shell always mounts, such as `LocalizedApplicationMenuHost`)
 * before showing text; the returned tags are the languages now available.
 */
export function initializeI18n(): readonly string[] {
  if (!initialized) {
    addTranslations(UPSTREAM_ADD_TRANSLATIONS);
    initialized = true;
  }
  return availableLocaleTags();
}

/** `initializeI18n()`, for a component that needs the catalogs mounted. */
export function ensureI18nInitialized(): readonly string[] {
  return initializeI18n();
}

/** Whether the catalogs were merged (tests and diagnostics read it). */
export function isI18nInitialized(): boolean {
  return initialized;
}

/** The metadata of one language (`null` for a tag this build does not ship). */
export function localeMeta(tag: string): LocaleMeta | null {
  const wanted = normalizeTag(tag).toLowerCase();
  return LOCALE_MANIFEST.find((locale) => locale.tag.toLowerCase() === wanted) ?? null;
}

/** The BCP 47 tag of an upstream language code (`de_DE` → `de-DE`). */
export function tagForLanguageCode(code: string): string {
  return code.replace(/_/g, "-");
}

/** The upstream language code of a BCP 47 tag (`de-DE` → `de_DE`). */
export function languageCodeForTag(tag: string): string {
  return localeTagMapping(tag);
}

/**
 * The upstream language code a preferred language maps to, or `"en_US"`.
 *
 * Upstream's `get_system_language()` asks `QLocale().system().name()` for an
 * **exact** code and otherwise answers `"en_US"`. This table is more generous
 * where a language has one shipped catalog, because that is unambiguous:
 * `de-AT`/`de-CH` → `de_DE` (the only German catalog), `fr-CA` → `fr_FR`,
 * `es-MX`/`es-419` → `es_ES`. Chinese follows the script (`zh-Hans` → `zh_CN`,
 * `zh-Hant` → `zh_TW`, a bare `zh` → simplified) and Portuguese the region
 * (`pt-BR` and a bare `pt`/`pt-PT` → `pt_BR`: the only Portuguese catalog).
 * Anything unknown is English, as upstream does.
 */
function localeTagMapping(tag: string): string {
  const parts = normalizeTag(tag)
    .split("-")
    .filter((part) => part !== "");
  const language = (parts[0] ?? "").toLowerCase();
  const script = parts
    .slice(1)
    .find((part) => /^[A-Za-z]{4}$/.test(part))
    ?.toLowerCase();
  const region = parts
    .slice(1)
    .find((part) => /^[A-Za-z]{2}$/.test(part) || /^[0-9]{3}$/.test(part))
    ?.toUpperCase();

  switch (language) {
    case "zh":
      if (script === "hant") return "zh_TW";
      if (script === "hans") return "zh_CN";
      if (region === "TW" || region === "HK" || region === "MO") return "zh_TW";
      return "zh_CN";
    case "pt":
      return "pt_BR";
    case "en":
      return "en_US";
    case "no":
    case "nb":
    case "nn":
      return "no_NO";
    case "ar":
      return "ar_SA";
    case "cs":
      return "cs_CZ";
    case "de":
      return "de_DE";
    case "es":
      return "es_ES";
    case "fr":
      return "fr_FR";
    case "hu":
      return "hu_HU";
    case "it":
      return "it_IT";
    case "ja":
      return "ja_JP";
    case "ko":
      return "ko_KR";
    case "nl":
      return "nl_NL";
    case "pl":
      return "pl_PL";
    case "ru":
      return "ru_RU";
    case "sv":
      return "sv_SE";
    case "vi":
      return "vi_VN";
    default:
      return "en_US";
  }
}

/**
 * The language tag the app shows for the user's preferred languages: the
 * first one this build ships a catalog for, else English.
 *
 * Pure (`docs/SPEC.md` §6.8 asks for a unit-tested mapping table); the caller
 * passes `localeSettings().languages` in production and an array in tests.
 */
export function resolveSystemLocaleTag(
  preferredLanguages: readonly string[],
  availableTags: readonly string[] = availableLocaleTags(),
): string {
  const available = new Map(availableTags.map((tag) => [tag.toLowerCase(), tag]));
  for (const preferred of preferredLanguages) {
    if (!isKnownLanguage(preferred)) continue;
    const mapped = available.get(tagForLanguageCode(localeTagMapping(preferred)).toLowerCase());
    if (mapped !== undefined) return mapped;
  }
  return available.get(ENGLISH_TAG.toLowerCase()) ?? ENGLISH_TAG;
}

/**
 * The `player/language` value the user's preferred languages name.
 *
 * A language this build has no catalog for (`uk-UA`, `th-TH`) is skipped: the
 * next preferred language may be one it ships, and English is the answer only
 * when none is. Upstream asks `QLocale().system().name()` for one code and
 * answers `en_US` when it is not in its list; with a list of preferences the
 * skip is the same rule applied in order.
 */
export function systemLanguageSetting(preferredLanguages: readonly string[]): string {
  for (const preferred of preferredLanguages) {
    if (!isKnownLanguage(preferred)) continue;
    return localeTagMapping(preferred);
  }
  return "en_US";
}

/** Whether a preferred language maps to a language this build ships. */
function isKnownLanguage(preferred: string): boolean {
  if (preferred.trim() === "") return false;
  const language = normalizeTag(preferred).split("-")[0]?.toLowerCase() ?? "";
  if (language === "en") return true;
  return localeTagMapping(preferred) !== "en_US";
}

/**
 * Apply a `player/language` value: `"system"` follows the user's languages,
 * a code such as `de_DE` shows that language. Answers the tag applied (or
 * `null` for system), which is also what the controller records.
 *
 * `nsh/i18n`'s `setLocale` is app-wide and immediate: no restart, no session
 * touched (the issue's improvement over upstream's Qt restart).
 */
export function applyLanguageSetting(setting: string): string | null {
  const tag = localeTagFor(setting);
  if (tag !== null) {
    setLocale(tag);
    return tag;
  }
  // Follow the user's languages. NSH 0.10.1 keeps the previous explicit locale
  // when `setLocale(null)` follows one (measured in the pure-headless runner),
  // so the resolved tag is applied as well: the same language `null` names, and
  // the UI is never left in the language the user just left.
  const resolved = resolveSystemLocaleTag(localeSettings().languages);
  setLocale(null);
  setLocale(resolved);
  return null;
}

/**
 * Apply a language the way issue #15's controller asks (`applyLocale`): a BCP
 * 47 tag, or `null` for "follow the user's languages" (resolved through
 * `applyLanguageSetting("system")`, which handles NSH's `null` limit).
 */
export function applyLocaleTag(tag: string | null): void {
  if (tag === null) {
    applyLanguageSetting(SYSTEM_LANGUAGE);
    return;
  }
  setLocale(tag);
}

/** One language the selector offers, with its attribution and progress. */
export interface LanguageChoice {
  /** The `player/language` value (`system`, `en_US`, `de_DE`). */
  value: string;
  /** The BCP 47 tag (`de-DE`), `null` for the system choice. */
  tag: string | null;
  /** The language's own name (`Deutsch`); empty for the system choice. */
  nativeName: string;
  /** Its English name (`German`); empty for the system choice. */
  englishName: string;
  /** The share of strings people checked on Crowdin, in percent. */
  checked: number;
  /** The share of strings AI translated, in percent. */
  ai: number;
}

/**
 * The selector's choices: the system choice, English, then every other
 * language upstream ships, by code (the same order as upstream's
 * `sorted(LANGUAGES, key=code)`). English is `en_US` because that is the
 * setting value the app's own bundle uses.
 */
export function languageChoices(): LanguageChoice[] {
  const choiceOf = (locale: LocaleMeta): LanguageChoice => ({
    value: languageSettingFor(locale.tag),
    tag: locale.tag,
    nativeName: locale.nativeName,
    englishName: locale.englishName,
    checked: locale.checked,
    ai: locale.ai,
  });

  return [
    {
      value: SYSTEM_LANGUAGE,
      tag: null,
      nativeName: "",
      englishName: "",
      checked: 100,
      ai: 0,
    },
    ...LOCALE_MANIFEST.filter((locale) => locale.tag === ENGLISH_TAG).map(choiceOf),
    ...LOCALE_MANIFEST.filter((locale) => locale.tag !== ENGLISH_TAG).map(choiceOf),
  ];
}

/** The `nsh/i18n` dictionary tags available now (bundled ones included). */
export function runtimeAvailableLocales(): string[] {
  return availableLocales();
}

/** The controller the selector and the Settings section drive. */
export interface I18nController {
  /** The `player/language` value in effect (a signal: read it in a binding). */
  readonly language: Accessor<string>;
  /** Apply a setting value now (`setLocale`), and remember it. */
  setLanguage(setting: string): void;
  /** The tag applied last, `null` when following the system. */
  readonly appliedTag: Accessor<string | null>;
}

/** A controller over `nsh/i18n`, for a screen the shell owns. */
export function createI18nController(initial: string = "en_US"): I18nController {
  const language = signal(initial);
  const appliedTag = signal<string | null>(localeTagFor(initial));
  return {
    language,
    appliedTag,
    setLanguage: (setting: string) => {
      language.set(setting);
      appliedTag.set(applyLanguageSetting(setting));
    },
  };
}
