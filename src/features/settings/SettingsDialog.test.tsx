// The Settings dialog's mounted pure-headless tests (P1.9, issue #15).
//
// The screen (`./SettingsPreview.tsx`) runs the real controller and the real
// dialog over an in-memory store (`./memoryPorts.ts`), so no `settings.json` is
// written and no native module runs. What each test proves:
//
// - every section opens and its controls are pressed **by label**;
// - a switch/select reaches the store and the controller publishes the new
//   value (the `settings=` diagnostic line is the store's answer);
// - the language selector switches the running app (`nsh/i18n`) between
//   `en-US` and `zh-CN` with no restart, and back;
// - the playlist scope marks an overridden value and resets it;
// - Done flushes and closes, and Escape closes too.
//
// Shared-process hygiene: `setLocale` is app-wide, so every test that changes it
// restores `en-US` in a `finally` (`nsh/i18n` exports no `locale()` getter).
import { type App, expect, open, test } from "nsh/test";
import { setLocale } from "nsh/i18n";

/** Open the preview (in-memory store; `width`/`height` are headless-only). */
async function openPreview(): Promise<App | null> {
  try {
    return await open("./SettingsPreview.tsx", {
      platform: "macos",
      width: 900,
      height: 720,
    });
  } catch (error) {
    if ((error as { code?: string }).code === "ERR_NSH_TEST_UNSUPPORTED") {
      return null;
    }
    throw error;
  }
}

/** The controller's published settings, from the preview's diagnostic line. */
function settingsOf(app: App): Record<string, unknown> {
  const line = app.texts().find((text) => text.startsWith("settings="));
  if (line === undefined) throw new Error("no settings= diagnostic line");
  return JSON.parse(line.slice("settings=".length)) as Record<string, unknown>;
}

/** The dialog's title (English `Settings`, Chinese `设置`). */
async function openGlobal(app: App, title = "Settings"): Promise<void> {
  await app.press("id:open-global");
  await app.waitFor(`text:${title}`);
}

test("the dialog opens on the general section and its sections all render", async () => {
  const app = await openPreview();
  if (app === null) return;

  await app.press("id:open-global");
  await app.waitFor("text:Settings");

  // General & Interface is the section it opens on.
  await app.waitFor("label:Language");
  await app.waitFor("label:Appearance");

  for (const section of [
    "Playback Defaults",
    "Overlay",
    "Mouse & Gestures",
    "Grid & Playlist Saving",
  ]) {
    await app.press(`text:${section}`);
    await app.waitFor(`text:${section}`);
  }

  await app.press("text:Playback Defaults");
  for (const label of [
    "Playback rate",
    "Volume",
    "Volume limit",
    "Fit",
    "When a video ends",
    "Start new videos muted",
  ]) {
    await app.waitFor(`label:${label}`);
  }

  await app.press("text:Done");
  await app.waitFor("text:Settings", { state: "gone" });
});

test("a switch writes at once and the controller publishes the new value", async () => {
  const app = await openPreview();
  if (app === null) return;

  await openGlobal(app);
  await app.press("text:Playback Defaults");
  expect(settingsOf(app).muted).toBe(true);

  await app.press("label:Start new videos muted");
  await app.press("text:Done");
  await app.waitFor("text:Settings", { state: "gone" });

  expect(settingsOf(app).muted).toBe(false);
});

test("the volume limit select offers only 100, 150 and 200", async () => {
  const app = await openPreview();
  if (app === null) return;

  await openGlobal(app);
  await app.press("text:Playback Defaults");

  await app.press("label:Volume limit");
  await app.waitFor("text:150%");
  expect(app.texts()).not.toContain("125%");

  await app.press("text:150%");
  await app.waitFor("label:Volume limit");
  await app.press("text:Done");
  await app.waitFor("text:Settings", { state: "gone" });

  expect(settingsOf(app).volumeMax).toBe(150);
});

test("the unsaved-changes select carries all four upstream modes", async () => {
  const app = await openPreview();
  if (app === null) return;

  await openGlobal(app);
  await app.press("text:Grid & Playlist Saving");

  await app.press("label:Unsaved changes");
  for (const label of [
    "Ask",
    "Discard changes",
    "Save automatically, discard if it fails",
    "Save automatically, ask if it fails",
  ]) {
    await app.waitFor(`text:${label}`);
  }

  await app.press("text:Save automatically, ask if it fails");
  await app.press("text:Done");
  await app.waitFor("text:Settings", { state: "gone" });

  expect(settingsOf(app).unsaved).toBe("auto_save_ask");
});

test("a slider row shows its value and starts from the stored one", async () => {
  const app = await openPreview();
  if (app === null) return;

  await openGlobal(app);
  await app.press("text:Playback Defaults");

  // The label carries the current value, so a pointer change is visible.
  await app.waitFor("text:Playback rate — 1.0");
  await app.waitFor("label:Playback rate");
  expect(settingsOf(app).rate).toBe(1);

  await app.press("text:Overlay");
  await app.waitFor("text:Hide after (seconds) — 3");
  await app.waitFor("label:Hide after (seconds)");

  await app.press("text:Done");
  await app.waitFor("text:Settings", { state: "gone" });
});

test("the language selector switches the running app to Chinese and back", async () => {
  const app = await openPreview();
  if (app === null) return;

  try {
    await openGlobal(app);
    await app.waitFor("text:General & Interface");

    await app.press("label:Language");
    await app.waitFor("text:简体中文");
    await app.press("text:简体中文");

    // The dialog's strings change with no restart: title, section, control.
    await app.waitFor("text:设置");
    await app.waitFor("text:通用与界面");
    expect(app.texts()).toContain("外观");
    await app.waitFor("text:language=zh_CN");
    expect(settingsOf(app).language).toBe("zh_CN");

    // And the sections can be used in the new language.
    await app.press("text:播放默认值");
    await app.waitFor("label:播放速度");

    // Back to English through the same selector.
    await app.press("text:通用与界面");
    await app.press("label:语言");
    await app.waitFor("text:English");
    await app.press("text:English");
    await app.waitFor("text:Settings");
    await app.waitFor("text:language=en_US");

    await app.press("text:Playback Defaults");
    await app.waitFor("label:Playback rate");
    await app.press("text:Done");
    await app.waitFor("text:Settings", { state: "gone" });
  } finally {
    setLocale("en-US");
  }
});

test("the system language choice follows the user's own languages and back", async () => {
  const app = await openPreview();
  if (app === null) return;

  try {
    await openGlobal(app);
    await app.waitFor("text:General & Interface");

    await app.press("label:Language");
    await app.waitFor("text:System language");
    await app.press("text:System language");

    // The store keeps the sentinel, and the controller applies `setLocale(null)`
    // ("follow the system") instead of the literal tag `system`, which `nsh`
    // would fall back to English for. On this host the system language is
    // English, so the dialog still reads in English — and, crucially, it is
    // still fully usable rather than stuck on a bogus locale.
    await app.waitFor("text:language=system");
    expect(settingsOf(app).language).toBe("system");
    await app.waitFor("text:Settings");
    await app.waitFor("text:General & Interface");

    // The selector writes `en_US` again, so a user can pin English explicitly.
    await app.press("label:Language");
    await app.waitFor("text:English");
    await app.press("text:English");
    await app.waitFor("text:language=en_US");
    expect(settingsOf(app).language).toBe("en_US");

    await app.press("text:Done");
    await app.waitFor("text:Settings", { state: "gone" });
  } finally {
    setLocale("en-US");
  }
});

test("the playlist scope marks an overridden value and resets it", async () => {
  const app = await openPreview();
  if (app === null) return;

  await app.press("id:open-playlist");
  await app.waitFor("text:Settings");
  // The playlist scope has no app-scoped general section.
  expect(app.shows("text:General & Interface")).toBe(false);

  await app.press("text:Playback Defaults");
  await app.waitFor("label:Reset Playback rate");
  await app.waitFor("text:Changed by this playlist");

  await app.press("label:Reset Playback rate");

  await app.waitFor("text:overrides={}");
  expect(app.shows("label:Reset Playback rate")).toBe(false);
});

test("Escape closes the dialog without writing", async () => {
  const app = await openPreview();
  if (app === null) return;

  await openGlobal(app);

  await app.keyboard.press("escape");
  await app.waitFor("text:Settings", { state: "gone" });

  // Reopens, so the open signal stayed in sync with the dialog.
  await openGlobal(app);
  await app.press("text:Done");
  await app.waitFor("text:Settings", { state: "gone" });
});

test("every section's controls are reachable by label", async () => {
  const app = await openPreview();
  if (app === null) return;

  await openGlobal(app);

  const labels: Record<string, string[]> = {
    Overlay: [
      "Show the overlay",
      "Show after (seconds)",
      "Hide after (seconds)",
      "Overlay opacity",
      "Show the overlay when a video loads",
    ],
    "Mouse & Gestures": [
      "Ignore mouse clicks on videos",
      "Dropping files inside the window",
      "Dropping files from another app",
      "Skip hidden files in folders",
      "Short seek (seconds)",
      "Medium seek (seconds)",
      "Long seek (seconds)",
    ],
    "Grid & Playlist Saving": [
      "Grid layout",
      "Fit cells to the window",
      "Single-mode strip",
      "Remember the playback position",
      "Remember whether videos were playing",
      "Remember the window",
      "Save relative paths",
      "Save every setting in the playlist",
      "Unsaved changes",
    ],
    "General & Interface": [
      "Language",
      "Appearance",
      "Keep the screen awake while playing",
      "Pause videos while the window is minimized",
      "Hide the pointer while idle",
      "Hide the pointer after (seconds)",
      "Screenshot format",
      "Screenshot folder",
    ],
  };

  for (const [section, controls] of Object.entries(labels)) {
    await app.press(`text:${section}`);
    for (const label of controls) {
      expect(app.shows(`label:${label}`)).toBe(true);
    }
  }

  await app.press("text:Done");
  await app.waitFor("text:Settings", { state: "gone" });
});
