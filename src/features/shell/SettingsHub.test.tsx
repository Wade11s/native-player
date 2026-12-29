// Pure headless tests of the Settings Hub (issue #83, ADR 0032), mounted through
// `AppShellPreview.tsx` over `createMemoryShellDeps` — the same host
// `AppShell.test.tsx` uses, so every observation goes through rendered testIDs.
//
// What this file owns (the Hub's own contract, separate from the shell wiring):
//
// 1. The GridPlayer paged-dialog shape: a searchable left index of icon+label
//    pages beside one current page with its icon, title, subtitle and scroll.
// 2. The one-active-page rule: a page's controls exist only while it is shown,
//    so no `testID` and no visible label is ever mounted twice.
// 3. The index search filters deterministically and keeps a visible page
//    selected.
// 4. `Done` closes the Hub and leaves the player untouched.

import { type App, expect, open, test } from "nsh/test";

const PREVIEW = "./AppShellPreview.tsx";

const PAGE_IDS = [
  "general",
  "playback",
  "audio",
  "decoding",
  "overlay",
  "mouse",
  "grid",
  "library",
  "shortcuts",
  "language",
  "system",
] as const;

async function openPreview(): Promise<App> {
  return open(PREVIEW, { platform: "macos", width: 1440, height: 960 });
}

async function closePreview(app: App): Promise<void> {
  try {
    await app.window("shell-preview").pressClose();
  } catch {
    // Window already closed.
  }
  app.dispose();
}

const localPause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

async function untilLocal(app: App, cond: () => boolean, ms: number, label: string): Promise<void> {
  const start = Date.now();
  while (!cond()) {
    if (Date.now() - start > ms) {
      throw new Error(`timed out after ${ms}ms waiting for ${label}`);
    }
    await localPause(25);
  }
}

async function openHub(app: App): Promise<void> {
  await app.press("id:shell-open-settings");
  await untilLocal(app, () => app.shows("id:settings-dialog"), 15_000, "the Settings Hub");
}

/**
 * Whether the right pane shows a page.
 *
 * A page's TITLE also appears in the left index, so the assertion reads its
 * SUBTITLE instead: every subtitle is written once, for that page only.
 */
function showsPage(app: App, subtitle: string): boolean {
  return app.shows("id:settings-page-subtitle") && app.texts().includes(subtitle);
}

/** Every page's subtitle, by page id (the deterministic page identity). */
const SUBTITLES: Record<(typeof PAGE_IDS)[number], string> = {
  general: "Theme, language, screenshots and the idle pointer",
  playback: "Speed, volume limit, fit and what happens at the end",
  audio: "Master mute and the volume of every open cell",
  decoding: "Decode mode, the GPU frame pool and the media keys",
  overlay: "When a cell's controls appear and how opaque they are",
  mouse: "Clicks, drops and the seek step sizes",
  grid: "Grid mode, single-mode strip and what a playlist saves",
  library: "Intake, bookmarks and moving a file to the Trash",
  shortcuts: "Rebind any action to a chord of your own",
  language: "Interface language, translator credits and update policy",
  system: "Checkup, GridPlayer import and translation credits",
};

test("the Hub renders the paged-dialog shape: searchable index, one current page, one Done", async () => {
  const app = await openPreview();
  try {
    // The shipped window has no options; the gear is the one entrance.
    expect(app.shows("id:settings-dialog")).toBe(false);
    expect(app.shows("id:switch-mute")).toBe(false);
    await openHub(app);

    // The left index: the search field and every page's icon+label button.
    expect(app.shows("id:search-settings")).toBe(false);
    expect(app.accessibility("label:Search settings")?.label).toBe("Search settings");
    for (const page of PAGE_IDS) {
      expect(app.shows(`id:settings-nav-${page}`)).toBe(true);
      expect(app.shows(`id:icon-settings-nav-${page}`)).toBe(true);
    }

    // The right pane: the page icon, its title, its subtitle and a scroll.
    expect(app.shows("id:settings-page-icon")).toBe(true);
    expect(app.shows("id:settings-page-title")).toBe(true);
    expect(app.shows("id:settings-page-subtitle")).toBe(true);
    expect(app.shows("id:settings-page-scroll")).toBe(true);
    expect(showsPage(app, SUBTITLES.general)).toBe(true);
    // General is the appearance page: the toggle and its visible label.
    expect(app.shows("id:theme-toggle")).toBe(true);
    expect(app.texts().some((text) => text.startsWith("Appearance: "))).toBe(true);
    expect(app.shows("id:core-version")).toBe(true);

    // The Hub is the wide paged surface (838 pt inside the 880 pt box), now
    // 540 pt tall so a page of row cards fits without scrolling first (issue
    // #87's modern layout).
    const hub = app.layout("id:settings-hub");
    expect(hub).not.toBeNull();
    if (hub !== null) {
      expect(hub.width).toBeGreaterThanOrEqual(800);
      expect(hub.height).toBe(540);
    }

    // Done closes it and the player is exactly as it was.
    await app.press("id:settings-hub-done");
    await untilLocal(app, () => !app.shows("id:settings-dialog"), 15_000, "the Hub to close");
    expect(app.shows("id:playback-canvas")).toBe(true);
    expect(app.shows("id:theme-toggle")).toBe(false);
  } finally {
    await closePreview(app);
  }
});

test("only the active page's body is mounted, so no label or testID is duplicated", async () => {
  const app = await openPreview();
  try {
    await openHub(app);

    // General: appearance rows, no audio controls, no intake, no decode mode.
    expect(app.shows("id:switch-mute")).toBe(false);
    expect(app.shows("id:slider-volume")).toBe(false);
    expect(app.shows("id:decode-mode")).toBe(false);
    expect(app.shows("id:intake-panel")).toBe(false);
    expect(app.shows("id:shell-add-bookmark")).toBe(false);

    await app.press("id:settings-nav-audio");
    await untilLocal(app, () => app.shows("id:switch-mute"), 15_000, "the audio page");
    expect(showsPage(app, SUBTITLES.audio)).toBe(true);
    expect(app.shows("id:slider-volume")).toBe(true);
    // `Volume` is the master slider here and nowhere else on this page.
    expect(app.count("label:Volume")).toBe(1);
    expect(app.shows("id:theme-toggle")).toBe(false);
    expect(app.shows("id:decode-mode")).toBe(false);

    await app.press("id:settings-nav-decoding");
    await untilLocal(app, () => app.shows("id:decode-mode"), 15_000, "the decoding page");
    expect(showsPage(app, SUBTITLES.decoding)).toBe(true);
    // The media-keys switch lives here, with the decode policy it belongs to.
    expect(app.shows("id:media-session-background-switch")).toBe(true);
    expect(app.shows("id:switch-mute")).toBe(false);

    await app.press("id:settings-nav-library");
    await untilLocal(app, () => app.shows("id:intake-panel"), 15_000, "the library page");
    expect(showsPage(app, SUBTITLES.library)).toBe(true);
    expect(app.shows("id:shell-add-bookmark")).toBe(true);
    expect(app.shows("id:shell-move-to-trash")).toBe(true);
    expect(app.shows("id:decode-mode")).toBe(false);

    await app.press("id:settings-nav-playback");
    await untilLocal(app, () => app.shows("id:settings-page-title"), 15_000, "the playback page");
    expect(showsPage(app, SUBTITLES.playback)).toBe(true);
    // The playback page's own `Volume` row is the only one here.
    expect(app.count("label:Volume")).toBe(1);

    await app.press("id:settings-nav-general");
    await untilLocal(app, () => app.shows("id:theme-toggle"), 15_000, "the general page again");
    expect(showsPage(app, SUBTITLES.general)).toBe(true);
  } finally {
    await closePreview(app);
  }
});

test("the index search filters pages by title and keyword and keeps a visible page selected", async () => {
  const app = await openPreview();
  try {
    await openHub(app);
    expect(app.shows("id:settings-nav-audio")).toBe(true);
    expect(app.shows("id:settings-nav-system")).toBe(true);

    // `gesture` is the mouse page's own word (title and keyword list).
    await app.type("label:Search settings", "gesture");
    await untilLocal(app, () => !app.shows("id:settings-nav-system"), 15_000, "the index to filter");
    expect(app.shows("id:settings-nav-mouse")).toBe(true);
    expect(app.shows("id:settings-nav-general")).toBe(false);
    // The current page follows the filter: the mouse page is the only match.
    await untilLocal(app, () => showsPage(app, SUBTITLES.mouse), 15_000, "the page to follow the search");

    // A keyword match, too: `checkup` belongs to the system page. (`type`
    // appends to the field, so the previous query is cleared first.)
    await app.clear("label:Search settings");
    await app.type("label:Search settings", "checkup");
    await untilLocal(
      app,
      () => app.shows("id:settings-nav-system") && !app.shows("id:settings-nav-mouse"),
      15_000,
      "the index to match the system page",
    );
    await untilLocal(app, () => showsPage(app, SUBTITLES.system), 15_000, "the system page");
    expect(app.shows("id:shell-open-checkup")).toBe(true);

    // Clearing the search brings every page back and keeps the current one.
    await app.clear("label:Search settings");
    await untilLocal(app, () => app.shows("id:settings-nav-audio"), 15_000, "the full index to return");
    await untilLocal(app, () => showsPage(app, SUBTITLES.system), 15_000, "the current page to stay");
    expect(app.shows("id:settings-nav-general")).toBe(true);
    expect(app.shows("id:settings-nav-mouse")).toBe(true);
  } finally {
    await closePreview(app);
  }
});

test("the Hub always opens on General with a cleared search, never a stale page", async () => {
  const app = await openPreview();
  try {
    // Leave the Hub on the Library page with a filtered index, then close it.
    await openHub(app);
    await app.press("id:settings-nav-library");
    await untilLocal(app, () => app.shows("id:intake-panel"), 15_000, "the library page");
    await app.type("label:Search settings", "checkup");
    await untilLocal(
      app,
      () => !app.shows("id:settings-nav-audio"),
      15_000,
      "the index to filter to the system page",
    );
    await app.press("id:settings-hub-done");
    await untilLocal(app, () => !app.shows("id:settings-dialog"), 15_000, "the Hub to close");

    // Reopening takes the one entrance path (`openSettingsHub("general")`): the
    // General page and the full index, never the page or query of the last visit.
    await openHub(app);
    await untilLocal(app, () => showsPage(app, SUBTITLES.general), 15_000, "General again");
    expect(app.shows("id:settings-nav-audio")).toBe(true);
    expect(app.shows("id:settings-nav-system")).toBe(true);
    expect(app.shows("id:intake-panel")).toBe(false);
  } finally {
    await closePreview(app);
  }
});

test("each page's action button opens the shipped sub-dialog after the Hub closes", async () => {
  const app = await openPreview();
  try {
    // Library: Bookmarks opens the bookmarks dialog, never both at once.
    await openHub(app);
    await app.press("id:settings-nav-library");
    await untilLocal(app, () => app.shows("id:shell-open-bookmarks"), 15_000, "the bookmarks action");
    await app.press("id:shell-open-bookmarks");
    await untilLocal(app, () => app.shows("id:shell-bookmarks-dialog"), 15_000, "the bookmarks dialog");
    expect(app.shows("id:settings-dialog")).toBe(false);
    await app.press("id:bookmarks-done");
    await untilLocal(app, () => !app.shows("id:shell-bookmarks-dialog"), 15_000, "the bookmarks dialog to close");

    // System: Checkup opens, and Escape-equivalent Done closes it.
    await openHub(app);
    await app.press("id:settings-nav-system");
    await untilLocal(app, () => app.shows("id:shell-open-checkup"), 15_000, "the checkup action");
    await app.press("id:shell-open-checkup");
    await untilLocal(app, () => app.shows("id:checkup-dialog"), 15_000, "the checkup dialog");
    expect(app.shows("id:settings-dialog")).toBe(false);
    await app.press("id:checkup-close");
    await untilLocal(app, () => !app.shows("id:checkup-dialog"), 15_000, "the checkup dialog to close");

    // The player is untouched by all of it.
    expect(app.shows("id:playback-canvas")).toBe(true);
  } finally {
    await closePreview(app);
  }
});
