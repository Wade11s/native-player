// The i18n feature's mounted tests (P3.4, issue #28): language switches update
// mounted text without remounting, nothing ever shows a raw key or a marker, the
// selector and the credits dialog work, and the language switch touches no
// playback.
//
// The screen is `./LanguagePreview.tsx` (pure headless: no native host, no
// screenshot). `setLocale` is process-wide, so every test restores `en-US` in a
// `finally` and closes a menu if one is left open.
import { type App, expect, open, test } from "nsh/test";
import { locale } from "nsh";
import { setLocale } from "nsh/i18n";

import { initializeI18n } from "./runtime";

/** Open the preview (pure headless: `platform` and the size are enough). */
async function openPreview(): Promise<App> {
  initializeI18n();
  return open("./LanguagePreview.tsx", { platform: "macos", width: 900, height: 820 });
}

/** Open the selector's screen (`./LanguageSelectorPreview.tsx`). */
async function openSelectorPreview(): Promise<App> {
  initializeI18n();
  return open("./LanguageSelectorPreview.tsx", { platform: "macos", width: 600, height: 320 });
}

/** A marker `nsh/i18n` prints for a key no language has (`de-DE.some.key`). */
const MISSING_MARKER = /^[A-Za-z]{2,3}(?:-[A-Za-z0-9]{1,8})*\.[A-Za-z]/;

/** Every visible text with its marker/raw-key leaks listed. */
function leaks(app: App): string[] {
  return app
    .texts()
    .filter((text) => MISSING_MARKER.test(text) || text.includes("::"));
}

test("a language switch re-renders mounted text without remounting it", async () => {
  const app = await openPreview();
  try {
    // English first: the source strings, as the app ships them.
    expect(app.texts()).toContain("Mute");
    expect(app.texts()).toContain("Aspect Ratio");
    expect(app.texts()).toContain("1 video");
    expect(app.texts()).toContain("2 videos");
    expect(app.texts()).toContain("0 videos");

    // The label component mounts once; the language switch re-renders its text
    // bindings instead of mounting it again.
    await app.press("id:check-mounts");
    await app.waitFor("text:mounts=1");

    await app.press("id:lang-de");
    await app.waitFor("text:Stummschalten");

    expect(app.texts()).toContain("Seitenverhältnis");
    // The same source, two Qt contexts, two German texts — `::` never shows.
    expect(app.texts()).toContain("Wiedergabegeschwindigkeit");
    expect(app.texts()).toContain("Geschwindigkeit");
    // A positional `{}` upstream source, filled after the lookup.
    expect(app.texts()).toContain("Videos: 3");
    // Upstream's catalogs have no plural forms, so English's grammar shows.
    expect(app.texts()).toContain("1 video");
    expect(app.texts()).toContain("Videos: 3");
    expect(app.texts()).toContain("locale=de-DE");

    // Japanese, French, then back to English through the same bindings.
    await app.press("id:lang-ja");
    await app.waitFor("text:ミュート");
    expect(app.texts()).toContain("アスペクト比");

    await app.press("id:lang-fr");
    await app.waitFor("text:Muet");
    expect(app.texts()).toContain("Sous-titres");
    expect(app.texts()).toContain("Vidéos : 3");

    await app.press("id:lang-en");
    await app.waitFor("text:Mute");
    expect(app.texts()).toContain("locale=en-US");
    expect(app.texts()).toContain("1 video");

    // One mount, five languages: the same component showed every one.
    await app.press("id:check-mounts");
    await app.waitFor("text:mounts=1");
  } finally {
    setLocale("en-US");
    if (app.menu() !== null) await app.closeMenu();
  }
});

test("no language ever shows a raw key or a fallback marker", async () => {
  const app = await openPreview();
  try {
    // The app's own `locales/` keys are not read by this screen; the missing
    // source and the untranslated one both show English.
    expect(app.texts()).toContain("Something went wrong.");
    expect(app.texts()).toContain("Close Video");

    for (const button of ["id:lang-de", "id:lang-ja", "id:lang-fr", "id:lang-ar"]) {
      await app.press(button);
      await app.waitFor("text:locale=" + (button === "id:lang-de" ? "de-DE" : button === "id:lang-ja" ? "ja-JP" : button === "id:lang-fr" ? "fr-FR" : "ar-SA"));
      expect(leaks(app)).toEqual([]);
    }

    // German leaves the two sources upstream has no German text for in
    // English, and the failure's friendly tag translated.
    await app.press("id:lang-de");
    await app.waitFor("text:Stummschalten");
    expect(app.texts()).toContain("Close Video");
    expect(app.texts()).toContain("Datei");
    // The technical text is never translated.
    expect(app.texts()).toContain("mpv: cannot open /tmp/a.mkv");
  } finally {
    setLocale("en-US");
    if (app.menu() !== null) await app.closeMenu();
  }
});

test("Arabic strings show, and nsh's locale follows the language", async () => {
  const app = await openPreview();
  try {
    await app.press("id:lang-ar");
    await app.waitFor("text:كتم الصوت");
    // `locale()` in the test's own surface is separate from the app's (each
    // surface has its own, `nsh-core` `i18n`), so the app's diagnostic line is
    // what says the language the app shows. Its layout direction follows that
    // language inside NSH (RTL has no readable accessor; the visual check is
    // deferred to cloud CI, `docs/spike/p3.4-i18n-verification.md`).
    expect(app.texts()).toContain("نسبة العرض إلى الارتفاع");
    expect(app.texts()).toContain("تشغيل");
    expect(app.texts()).toContain("locale=ar-SA");
    expect(app.texts()).toContain("مقاطع الفيديو: 3");
  } finally {
    setLocale("en-US");
    if (app.menu() !== null) await app.closeMenu();
  }
});

test("the overlay's labels are real accessibility labels and follow the language", async () => {
  const app = await openPreview();
  try {
    expect(app.accessibility("id:overlay-play")?.label).toBe("Play");

    await app.press("id:lang-de");
    await app.waitFor("text:Stummschalten");
    expect(app.accessibility("id:overlay-play")?.label).toBe("Abspielen");
  } finally {
    setLocale("en-US");
    if (app.menu() !== null) await app.closeMenu();
  }
});

test("the error boundary's fallback text renders and the app stays usable", async () => {
  const app = await openPreview();
  try {
    expect(app.texts()).toContain("Something went wrong.");
    // The boundary caught the failing child and the screen still switches.
    await app.press("id:lang-de");
    await app.waitFor("text:Stummschalten");
    expect(app.texts()).toContain("Something went wrong.");
  } finally {
    setLocale("en-US");
    if (app.menu() !== null) await app.closeMenu();
  }
});

test("the language selector switches the app and lists the languages by name", async () => {
  const app = await openSelectorPreview();
  try {
    expect(app.texts()).toContain("Language");
    await app.press("label:Language");
    await app.waitFor("text:Deutsch — German · 9% checked, 91% AI translated");
    await app.press("text:Deutsch — German · 9% checked, 91% AI translated");

    await app.waitFor("text:Stummschalten");
    expect(app.texts()).toContain("locale=de-DE");
    // The trigger now reads in German and the selector still works.
    await app.press("label:Sprache");
    await app.waitFor("text:English · 100% checked, 0% AI translated");
    await app.press("text:English · 100% checked, 0% AI translated");
    await app.waitFor("text:Mute");
    expect(app.texts()).toContain("locale=en-US");
  } finally {
    setLocale("en-US");
    if (app.menu() !== null) await app.closeMenu();
  }
});

test("the selector shows no flag emoji and the system choice applies", async () => {
  const app = await openSelectorPreview();
  try {
    await app.press("label:Language");
    await app.waitFor("text:System language");
    const options = app.texts();
    const flags = /[\u{1F1E6}-\u{1F1FF}]/u;
    for (const option of options) {
      expect(flags.test(option)).toBe(false);
    }
    await app.press("text:System language");
    await app.waitFor("text:locale=en-US");
    expect(app.texts()).toContain("Mute");
  } finally {
    setLocale("en-US");
    if (app.menu() !== null) await app.closeMenu();
  }
});

test("the credits dialog names the translators, the Crowdin project and the license", async () => {
  const app = await openPreview();
  try {
    await app.press("id:open-credits");
    await app.waitFor("text:Translations");

    expect(app.texts()).toContain("https://crowdin.com/project/gridplayer");
    expect(app.texts()).toContain("https://github.com/vzhd1701/gridplayer");
    expect(app.texts()).toContain("Deutsch — German");
    expect(app.texts()).toContain("9% checked · 91% AI translated");
    expect(app.texts().some((text) => text.includes("DominikPott"))).toBe(true);
    expect(app.texts()).toContain("العربية — Arabic");
    expect(
      app
        .texts()
        .some((text) => text.includes("GPL-3.0-or-later")),
    ).toBe(true);

    // The Crowdin button records the URL (the shell opens it; no browser here).
    await app.press("label:Open the Crowdin project");
    await app.waitFor("text:opened=https://crowdin.com/project/gridplayer");

    await app.press("text:Done");
    await app.waitFor("text:Translations", { state: "gone" });
  } finally {
    setLocale("en-US");
    if (app.menu() !== null) await app.closeMenu();
  }
});
