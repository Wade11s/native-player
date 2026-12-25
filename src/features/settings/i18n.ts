// The settings feature's link to `nsh/i18n` (P1.9, issue #15).
//
// The app's translations live in `locales/en-US.yml` and `locales/zh-CN.yml`
// (nsh's `_version: 1` per-language format). nsh bundles that directory with no
// `nsh.json` key at all (`nsh-i18n-0.10.1/src/lib.rs`: `LOCALES_DIR` beside
// `nsh.json`), so this issue never edits `nsh.json`.
//
// Three seams live here:
//
// - [`applyLocale`] — the controller's `applyLocale` hook (`setLocale`). A
//   setting value of `en_US`/`zh_CN` becomes the BCP 47 tag nsh takes.
// - [`languageOptions`] — the Settings dialog's selector: the system default
//   plus every bundled locale.
// - the prompt/notice text, so no English string is hard-coded in the session.

import { availableLocales, setLocale, t } from "nsh/i18n";

import type { SessionTexts } from "./playlistSession";
import type { RecentTexts } from "./recentLists";
import type { PlaylistSessionState, UnsavedChangesMode } from "./types";

/** The names the selector shows for the locales this build ships. */
const LOCALE_NAMES: Record<string, string> = {
  "zh-CN": "简体中文",
  "zh-TW": "繁體中文",
  en: "English",
  "en-US": "English",
};

/** The language setting's value for "follow the system". */
export const SYSTEM_LANGUAGE = "system";

/** The setting value for a BCP 47 tag (`zh-CN` → `zh_CN`). */
export function languageSettingFor(tag: string): string {
  return tag.replace(/-/g, "_");
}

/** The BCP 47 tag a `player/language` value names (`en_US` → `en-US`). */
export function localeTagFor(setting: string): string | null {
  const trimmed = setting.trim();
  if (trimmed === "" || trimmed === SYSTEM_LANGUAGE) return null;
  return trimmed.replace(/_/g, "-");
}

/** Show the app in `tag`, or in the user's own language for `null`. */
export function applyLocale(tag: string | null): void {
  setLocale(tag);
}

/** Whether a locale tag is an English variant (`en`, `en-US`, `en_GB`). */
function isEnglishTag(tag: string): boolean {
  return tag.toLowerCase().split(/[-_]/)[0] === "en";
}

/**
 * The non-English locales this build ships, for the selector.
 *
 * `nsh`'s `availableLocales()` answers the bundled tags (`en-US`, `zh-CN`), so
 * every English variant is dropped here: the selector's one English choice is
 * the fixed `English` / `en_US` entry below, and two entries that write the same
 * setting would only confuse. The rest is deduplicated by the setting value, so
 * two tags for one language can never add a second option.
 */
export function shippedLocales(): string[] {
  const seen = new Set<string>();
  const tags: string[] = [];

  for (const tag of availableLocales()) {
    if (isEnglishTag(tag)) continue;

    const setting = languageSettingFor(tag);
    if (seen.has(setting)) continue;

    seen.add(setting);
    tags.push(tag);
  }

  return tags;
}

/** The Settings dialog's language choices (`system`, then the shipped locales). */
export function languageOptions(): { value: string; title: string }[] {
  return [
    { value: SYSTEM_LANGUAGE, title: t("settings.languageSystem") },
    { value: "en_US", title: "English" },
    ...shippedLocales().map((tag) => ({
      value: languageSettingFor(tag),
      title: LOCALE_NAMES[tag] ?? tag,
    })),
  ];
}

/** The four unsaved-change modes, in upstream's order, with their labels. */
export function unsavedChangesOptions(): { value: UnsavedChangesMode; title: string }[] {
  return [
    { value: "ask", title: t("settings.unsavedAsk") },
    { value: "discard", title: t("settings.unsavedDiscard") },
    { value: "auto_save_discard", title: t("settings.unsavedAutoSaveDiscard") },
    { value: "auto_save_ask", title: t("settings.unsavedAutoSaveAsk") },
  ];
}

/** The Save/Discard/Cancel prompt's strings for the open document. */
export function unsavedPromptText(state: PlaylistSessionState): {
  title: string;
  description: string;
} {
  const title =
    state.currentPath === null
      ? t("unsaved.titleUntitled")
      : t("unsaved.title", { name: state.currentPath.split("/").pop() ?? state.currentPath });

  return { title, description: t("unsaved.description") };
}

/** The session's user-visible sentences, translated. */
export function sessionTexts(): SessionTexts {
  return {
    remoteSkipped: (count) => t("notices.remoteSkipped", { count }),
    missingSkipped: (count) => t("notices.missingSkipped", { count }),
    unreadableSkipped: (count) => t("notices.unreadableSkipped", { count }),
    playlistSaveFailed: (error) => `${t("notices.playlistSaveFailed")} ${error}`,
    playlistSaved: () => t("notices.playlistSaved"),
    playlistOpenFailed: (error) => `${t("notices.playlistSaveFailed")} ${error}`,
    missingFile: (path) => `${t("notices.missingFile")}: ${path}`,
  };
}

/** The recent lists' sentences, translated (their port's production default). */
export function recentTexts(): RecentTexts {
  return { missingFile: (path) => sessionTexts().missingFile(path) };
}

/** The prompt's three action labels, translated. */
export function unsavedActionLabels(): { save: string; discard: string; cancel: string } {
  return {
    save: t("unsaved.save"),
    discard: t("unsaved.discard"),
    cancel: t("unsaved.cancel"),
  };
}
