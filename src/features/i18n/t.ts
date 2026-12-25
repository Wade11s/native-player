// The app's translation helpers (P3.4, issue #28): English source strings in,
// text in the language the app shows out, with a fallback that can never leak a
// raw key or a `<locale>.<key>` marker into the UI.
//
// Why a layer above `nsh/i18n`'s `t`:
//
// - **English message keys.** GridPlayer's catalog `msgid`s are English source
//   strings, so the app's keys are those strings (`tSource("Open Files…")`) and
//   the two catalogs map 1:1. The bundled `locales/*.yml` keys (`settings.title`)
//   stay as they are; `LOCAL_KEY_SOURCES` maps the few the dialog shows.
// - **Context.** A source that Qt translates differently per context needs the
//   context: `tc("Video Error", "File")` looks up `"Video Error::File"`, and a
//   plain `"File"` key stays the context-free one.
// - **No markers.** `t` answers `<locale>.<key>` for a key no language has.
//   The issue forbids showing that, so the helpers consult the generated
//   dictionaries first and fall back to the English source themselves.
// - **Reactivity.** Every helper reads `locale()` and calls `t` synchronously
//   while it runs, so a view that shows its result re-renders when the
//   language or the dictionaries change. Never freeze a translation into a
//   module-level constant (upstream `ARCHITECTURE_REVIEW.md` Finding #19).
//
// `Intl` is **not** available in the app's JS runtime (measured: `Intl` has no
// members on NSH 0.10.1), so the plural category comes from `pluralCategory`
// below rather than `Intl.PluralRules`.

import { locale } from "nsh";
import { t } from "nsh/i18n";

import { UPSTREAM_ADD_TRANSLATIONS } from "./catalogs";

/** The language every catalog falls back to (the app's source language). */
export const ENGLISH_TAG = "en-US";

/** The ASCII separator of a context-qualified key (`"Video Error::File"`). */
export const CONTEXT_SEPARATOR = "::";

/** The values a source string's placeholders take. */
export interface SourceParams {
  /**
   * Positional values for the `{}` placeholders of an upstream Qt source
   * string (`"Videos: {}"`). Applied to the translated text after the lookup,
   * so the dictionary keys stay the verbatim upstream `msgid`s.
   */
  args?: readonly (string | number)[];
  /** Named values for the app's own `%{name}` placeholders. */
  [name: string]: string | number | undefined | null | readonly (string | number)[];
}

/** The canonical tag of each dictionary (the tag `addTranslations` used). */
const TAG_BY_LOWER: Map<string, string> = new Map(
  Object.keys(UPSTREAM_ADD_TRANSLATIONS).map((tag) => [tag.toLowerCase(), tag]),
);

/** One dictionary by its lower-case tag. */
const DICTIONARY_BY_LOWER: Map<string, Record<string, string>> = new Map(
  Object.entries(UPSTREAM_ADD_TRANSLATIONS).map(([tag, dictionary]) => [
    tag.toLowerCase(),
    dictionary,
  ]),
);

/** A BCP 47 tag in the form the catalogs are keyed by (`zh_cn` → `zh-CN`). */
export function normalizeTag(tag: string): string {
  return tag.trim().replace(/_/g, "-");
}

/**
 * The tags a lookup tries, in order: the tag itself, then each shorter form
 * (`zh-Hant-TW`, `zh-Hant`, `zh`), then English — `nsh/i18n`'s documented
 * fallback chain, restricted to the languages this build actually ships.
 */
export function dictionaryChain(tag: string): string[] {
  const chain: string[] = [];
  let candidate = normalizeTag(tag);
  while (candidate !== "") {
    chain.push(candidate);
    const cut = candidate.lastIndexOf("-");
    candidate = cut === -1 ? "" : candidate.slice(0, cut);
  }
  if (!chain.includes(ENGLISH_TAG)) chain.push(ENGLISH_TAG);
  return chain;
}

/** A translation the build ships, with the tag whose catalog holds it. */
export interface FoundText {
  /** The canonical tag of the catalog that has the key. */
  tag: string;
  /** Its non-empty text. */
  text: string;
}

/** The text `tag`'s language has for `key`, `null` when none has it. */
export function translatedText(tag: string, key: string): FoundText | null {
  for (const candidate of dictionaryChain(tag)) {
    const lower = candidate.toLowerCase();
    const canonical = TAG_BY_LOWER.get(lower);
    const dictionary = DICTIONARY_BY_LOWER.get(lower);
    if (canonical === undefined || dictionary === undefined) continue;
    if (!Object.prototype.hasOwnProperty.call(dictionary, key)) continue;
    const text = dictionary[key];
    if (text !== undefined && text !== "") return { tag: canonical, text };
  }
  return null;
}

/**
 * `nsh/i18n`'s `t`, as a function over a plain key.
 *
 * `t`'s key type is the union of the bundled `locales/*.yml` keys (and its
 * parameter list becomes `never` for a key outside that union), while the
 * `addTranslations` dictionaries are dynamic: this one cast is the whole
 * boundary, so no component or feature ever casts a key itself. Calling the
 * same `t` keeps its reactivity (a `locale`/dictionary read inside a render).
 */
const translateKey = t as unknown as (
  key: string,
  options?: Record<string, unknown>,
) => string;

/** `nsh/i18n`'s `t`, with a key from a generated catalog. */
export function rawT(key: string, params?: SourceParams | null, localeTag?: string | null): string {
  const named = namedParams(params);
  const options: Record<string, unknown> = named === null ? {} : { ...named };
  if (localeTag !== null && localeTag !== undefined) options["locale"] = localeTag;
  if (Object.keys(options).length === 0) return translateKey(key);
  return translateKey(key, options);
}

/** The named (`%{name}`) values of `params`; `null` when there are none. */
function namedParams(params?: SourceParams | null): Record<string, string | number> | null {
  if (params === null || params === undefined) return null;
  const named: Record<string, string | number> = {};
  for (const [name, value] of Object.entries(params)) {
    if (value === undefined || value === null) continue;
    if (typeof value === "string" || typeof value === "number") named[name] = value;
  }
  return Object.keys(named).length === 0 ? null : named;
}

/**
 * Whether `text` is `nsh/i18n`'s marker for a key no language has:
 * `<locale>.<key>`, measured as `"de-DE.__nope__"` on NSH 0.10.1. A real
 * translation may contain a dot and may even end with the key, so the part
 * before it must look like a locale tag and the whole must not be the key.
 */
export function isMissingMarker(text: string, key: string): boolean {
  if (text === key) return false;
  const suffix = `.${key}`;
  if (!text.endsWith(suffix)) return false;
  const prefix = text.slice(0, text.length - suffix.length);
  return /^[A-Za-z]{2,3}(?:[-_][A-Za-z0-9]{1,8})*$/.test(prefix);
}

/** `text` with each `{}` replaced by the next of `params.args`. */
export function applyPositional(text: string, params?: SourceParams | null): string {
  const args = params?.args;
  if (args === undefined || args.length === 0) return text;
  let index = 0;
  return text.replace(/\{\}/g, () => {
    const value = args[index];
    index += 1;
    return value === undefined ? "{}" : String(value);
  });
}

/** `text` with `%{name}` replaced from `params` (for the English fallbacks). */
export function interpolate(text: string, params?: SourceParams | null): string {
  if (params === null || params === undefined) return text;
  return text.replace(/%\{([A-Za-z0-9_]+)\}/g, (match, name: string) => {
    const value = params[name];
    return typeof value === "string" || typeof value === "number" ? String(value) : match;
  });
}

/**
 * The text of an English source string in the language the app shows.
 *
 * Lookup: the current language's catalog, then its shorter tags, then English.
 * A string no catalog translates renders as the English source itself, so the
 * UI never shows a key or a marker. Reads `locale()` and calls `t` while it
 * runs: call it in a render or an event handler, never into a constant.
 */
export function tSource(source: string, params?: SourceParams | null): string {
  const current = locale();
  const found = translatedText(current, source);
  if (found !== null) {
    const rendered = rawT(source, params, found.tag);
    if (!isMissingMarker(rendered, source)) return applyPositional(rendered, params);
  }
  const english = translatedText(ENGLISH_TAG, source);
  if (english !== null) {
    const rendered = rawT(source, params, english.tag);
    if (!isMissingMarker(rendered, source)) return applyPositional(rendered, params);
  }
  // A string no catalog knows (a probe, or a source added after the last
  // regeneration): English, interpolated here so `t` logs no missing key.
  return applyPositional(interpolate(source, params), params);
}

/** The context-qualified key of a `tc` lookup. */
export function contextKey(context: string, source: string): string {
  return `${context}${CONTEXT_SEPARATOR}${source}`;
}

/**
 * The text of `source` in Qt `context`, in the language the app shows.
 *
 * Fallback chain: `"<context>::<source>"` in the current language, the
 * context-free `source` in it, then English's `"<context>::<source>"`, then
 * the English source with its placeholders filled. Never a marker.
 */
export function tc(context: string, source: string, params?: SourceParams | null): string {
  const current = locale();
  const key = contextKey(context, source);

  const exact = translatedText(current, key);
  if (exact !== null) {
    const rendered = rawT(key, params, exact.tag);
    if (!isMissingMarker(rendered, key)) return applyPositional(rendered, params);
  }
  const plain = translatedText(current, source);
  if (plain !== null) {
    const rendered = rawT(source, params, plain.tag);
    if (!isMissingMarker(rendered, source)) return applyPositional(rendered, params);
  }
  const english = translatedText(ENGLISH_TAG, key);
  if (english !== null) {
    const rendered = rawT(key, params, english.tag);
    if (!isMissingMarker(rendered, key)) return applyPositional(rendered, params);
  }
  return tSource(source, params);
}

/** A plural category (CLDR's names). */
export type PluralCategory = "zero" | "one" | "two" | "few" | "many" | "other";

/**
 * The CLDR plural category of `count` in `tag`'s language.
 *
 * `Intl.PluralRules` does not exist in the app's runtime, so the rules of the
 * languages this build ships are written out (CLDR's integer rules). A
 * language without a rule here takes English's (one for 1, other otherwise).
 * Upstream's Qt catalogs carry no `numerusform` messages, so `tPlural` today
 * selects between the two English source strings; the category is still
 * computed so a catalog with plural forms can be added without an API change.
 */
export function pluralCategory(tag: string, count: number): PluralCategory {
  const language = normalizeTag(tag).split("-")[0]?.toLowerCase() ?? "";
  const integer = Number.isInteger(count);
  const n = Math.abs(count);

  switch (language) {
    case "ar": {
      if (!integer) return "other";
      const mod100 = n % 100;
      if (n === 0) return "zero";
      if (n === 1) return "one";
      if (n === 2) return "two";
      if (mod100 >= 3 && mod100 <= 10) return "few";
      if (mod100 >= 11 && mod100 <= 99) return "many";
      return "other";
    }
    case "ru": {
      if (!integer) return "other";
      const mod10 = n % 10;
      const mod100 = n % 100;
      if (mod10 === 1 && mod100 !== 11) return "one";
      if (mod10 >= 2 && mod10 <= 4 && (mod100 < 12 || mod100 > 14)) return "few";
      if (mod10 === 0 || (mod10 >= 5 && mod10 <= 9) || (mod100 >= 11 && mod100 <= 14)) return "many";
      return "other";
    }
    case "pl": {
      if (!integer) return "other";
      if (n === 1) return "one";
      const mod10 = n % 10;
      const mod100 = n % 100;
      if (mod10 >= 2 && mod10 <= 4 && (mod100 < 12 || mod100 > 14)) return "few";
      return "many";
    }
    case "cs": {
      if (!integer) return "other";
      if (n === 1) return "one";
      if (n >= 2 && n <= 4) return "few";
      return "many";
    }
    case "fr":
    case "pt":
      // CLDR: French counts 0 as one; Portuguese's one covers 0 and 1.
      return n === 0 || n === 1 ? "one" : "other";
    case "zh":
    case "ja":
    case "ko":
    case "vi":
    case "th":
    case "id":
      return "other";
    default:
      return n === 1 ? "one" : "other";
  }
}

/** `params` with `count` set (a named parameter of the source strings). */
function withCount(params: SourceParams | null | undefined, count: number): SourceParams {
  return { ...(params ?? {}), count };
}

/**
 * The singular or plural form for `count` (the app's plural helper).
 *
 * Both arguments are English source strings with `%{count}` where the number
 * goes: `tPlural("%{count} video", "%{count} videos", 2)` → `"2 videos"`, `1`
 * → `"1 video"`, `0` → `"0 videos"`. A catalog may carry a plural form under
 * `"<singular>#plural:<category>"` (the forward-compatible convention
 * `docs/i18n.md` documents). Upstream's catalogs have none, so the English
 * fallback keeps **English** grammar (1 singular, anything else plural) even in
 * a language whose own CLDR rules count 0 as singular: the text shown is
 * English, so it reads as English until a catalog translates the forms.
 */
export function tPlural(
  singular: string,
  plural: string,
  count: number,
  params?: SourceParams | null,
): string {
  const current = locale();
  const category = pluralCategory(current, count);
  // English grammar, because the fallback text is English.
  const base = count === 1 ? singular : plural;
  const key = `${singular}#plural:${category}`;
  const found = translatedText(current, key);
  if (found !== null) {
    const rendered = rawT(key, params, found.tag);
    if (!isMissingMarker(rendered, key)) {
      return applyPositional(interpolate(rendered, withCount(params, count)), params);
    }
  }
  return tSource(base, withCount(params, count));
}

/** `tPlural`, under the short name the help uses. */
export const tp = tPlural;
