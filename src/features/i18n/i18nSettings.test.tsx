// The i18n feature over the real Settings dialog (P3.4, issue #28): switching
// the language through this build's selector updates the dialog's labels live
// and persists `player/language` — without an edit to `src/features/settings/`.
//
// `./SettingsI18nPreview.tsx` runs the real controller over an in-memory store,
// so no `settings.json` is written. The last test uses the real Rust store on a
// unique temporary data directory to prove persistence (and the store-handle
// count comes back to its baseline).
import { type App, expect, open, test } from "nsh/test";
import { setLocale } from "nsh/i18n";
import { SettingsStore } from "player-core";

import { initializeI18n } from "./runtime";
import { rustSettingsPort } from "../settings";

/** Open the settings preview (pure headless). */
async function openPreview(): Promise<App> {
  initializeI18n();
  return open("./SettingsI18nPreview.tsx", { platform: "macos", width: 900, height: 760 });
}

/** A diagnostics line by prefix. */
function readLine(app: App, prefix: string): string {
  const line = app.texts().find((text) => text.startsWith(prefix));
  if (line === undefined) throw new Error(`no diagnostics line starting with ${prefix}`);
  return line;
}

/** The setting value the store holds (the preview's diagnostic line). */
function languageOf(app: App): string {
  return readLine(app, "language=").slice("language=".length);
}

test("the dialog's labels follow a language switch through the selector", async () => {
  const app = await openPreview();
  try {
    // English first, from the app's own `locales/en-US.yml`.
    await app.waitFor("text:Settings");
    expect(app.texts()).toContain("General & Interface");
    expect(languageOf(app)).toBe("en_US");

    // Chinese, from the app's own `locales/zh-CN.yml` (issue #15's bundles).
    await app.press("id:i18n-settings-language");
    await app.waitFor("text:简体中文 — Chinese (Simplified) · 9% checked, 91% AI translated");
    await app.press("text:简体中文 — Chinese (Simplified) · 9% checked, 91% AI translated");
    await app.waitFor("text:设置");
    await app.waitFor("text:language=zh_CN");
    // The dialog was not closed and reopened: its sections are still there.
    expect(app.texts()).toContain("通用与界面");

    // German, from the imported catalog (`settings.title` mapped from
    // upstream's German translation of `Settings`).
    await app.press("id:i18n-settings-language");
    await app.waitFor("text:Deutsch — German · 9% checked, 91% AI translated");
    await app.press("text:Deutsch — German · 9% checked, 91% AI translated");
    await app.waitFor("text:Einstellungen");
    await app.waitFor("text:language=de_DE");
    expect(app.texts()).toContain("locale=de-DE");
    // `settings.done` came from the same upstream catalog: the dialog's
    // primary button reads German too.
    expect(app.texts()).toContain("Fertig");
    // A section key upstream has no German text for stays English (clean
    // fallback, acceptance criterion 3).
    expect(app.texts()).toContain("General & Interface");

    // Back to English through the same selector.
    await app.press("id:i18n-settings-language");
    await app.waitFor("text:English · 100% checked, 0% AI translated");
    await app.press("text:English · 100% checked, 0% AI translated");
    await app.waitFor("text:Settings");
    await app.waitFor("text:language=en_US");
    expect(app.texts()).toContain("General & Interface");
  } finally {
    setLocale("en-US");
    if (app.menu() !== null) await app.closeMenu();
  }
});

test("the system choice follows the user's languages and keeps the dialog usable", async () => {
  const app = await openPreview();
  try {
    await app.waitFor("text:Settings");
    await app.press("id:i18n-settings-language");
    await app.waitFor("text:System language");
    await app.press("text:System language");

    // This host's language is English, so the dialog stays English and — the
    // point — stays usable instead of being stuck on a bogus tag.
    await app.waitFor("text:language=system");
    expect(app.texts()).toContain("locale=en-US");
    await app.waitFor("text:Settings");
    expect(app.texts()).toContain("General & Interface");

    // The selector pins English again.
    await app.press("id:i18n-settings-language");
    await app.waitFor("text:English · 100% checked, 0% AI translated");
    await app.press("text:English · 100% checked, 0% AI translated");
    await app.waitFor("text:language=en_US");
  } finally {
    setLocale("en-US");
    if (app.menu() !== null) await app.closeMenu();
  }
});

test("player/language persists through the real store and re-applies on open", () => {
  const directory = `/tmp/np-i28-i18n-settings-${Date.now()}-${Math.floor(Math.random() * 1e6)}`;
  const baseline = SettingsStore.count();
  const port = rustSettingsPort();
  let handle = "";
  let reopened = "";

  try {
    handle = port.create(directory);
    expect(SettingsStore.count()).toBe(baseline + 1);

    port.set(handle, "player/language", "de_DE");
    expect(port.get(handle, "player/language")).toBe("de_DE");
    expect(port.languageTag(handle)).toBe("de-DE");

    // A new store on the same directory reads the value back: the setting is
    // on disk, not only in memory.
    port.destroy(handle);
    handle = "";
    reopened = port.create(directory);
    expect(port.get(reopened, "player/language")).toBe("de_DE");
    expect(port.languageTag(reopened)).toBe("de-DE");
  } finally {
    if (handle !== "") port.destroy(handle);
    if (reopened !== "") port.destroy(reopened);
    expect(SettingsStore.count()).toBe(baseline);
  }
});
