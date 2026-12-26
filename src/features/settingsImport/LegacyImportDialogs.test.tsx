// The legacy import prompt and dialog, mounted pure-headless (issue #24).
//
// Every test opens `./LegacyImportPreview.tsx`, which runs the real controller
// and the real dialogs over the in-memory port: no legacy file is read, no
// `settings.json` is written, no native panel is opened. The diagnostic lines
// publish the controllers' states, so a test asserts both the screen and the
// recorded effects.
//
// What each test proves:
//
// - the prompt appears only on a first launch with a legacy file, imports, and
//   never comes back (neither after importing nor after "Start Fresh");
// - an existing `settings.json` suppresses the prompt;
// - the manual dialog reviews first, applies on confirm, and reports the
//   automatic `settings.json.pre-import-backup`;
// - a parse failure shows the error with no summary of bogus counts;
// - an import whose settings write succeeded but whose one-time record failed
//   says so, and never claims that nothing was changed (review L1);
// - the summary lists skipped categories, unmapped keys, dropped shortcut
//   groups, stored-but-unbound shortcuts, unparseable shortcuts and
//   keystroke collisions;
// - the injected picker's file is reviewed.
import { keymap } from "nsh";
import { type App, expect, open, test } from "nsh/test";

import { convertLegacyKeymap } from "./qtKeymap";

async function openPreview(): Promise<App | null> {
  try {
    return await open("./LegacyImportPreview.tsx", {
      platform: "macos",
      width: 980,
      height: 760,
    });
  } catch (error) {
    if ((error as { code?: string }).code === "ERR_NSH_TEST_UNSUPPORTED") {
      return null;
    }
    throw error;
  }
}

/** A controller's published state, from its diagnostic line. */
function stateOf(app: App, name: "fresh" | "existing" | "failing" | "partial"): Record<string, unknown> {
  const line = app.texts().find((text) => text.startsWith(`${name}=`));
  if (line === undefined) throw new Error(`no ${name}= diagnostic line`);
  return JSON.parse(line.slice(name.length + 1)) as Record<string, unknown>;
}

/** The applied patches the preview recorded, parsed. */
function appliedOf(app: App): { patch: Record<string, unknown>; overrides: Record<string, string[]> }[] {
  const line = app.texts().find((text) => text.startsWith("applied="));
  if (line === undefined) throw new Error("no applied= diagnostic line");
  const entries = JSON.parse(line.slice("applied=".length)) as string[];
  return entries.map(
    (entry) =>
      JSON.parse(entry) as {
        patch: Record<string, unknown>;
        overrides: Record<string, string[]>;
      },
  );
}

test("the first launch prompt imports, summarizes, and never returns", async () => {
  const app = await openPreview();
  if (app === null) return;

  expect(app.shows("id:legacy-import-prompt")).toBe(false);

  await app.press("id:preview-start");
  await app.waitFor("id:legacy-import-prompt");
  expect(app.shows("text:Import settings from GridPlayer?")).toBe(true);
  // The candidate's path is shown, so the user knows which installation it is.
  expect(app.shows("id:legacy-import-source")).toBe(true);

  await app.press("id:legacy-import-run");
  await app.waitFor("id:legacy-import-summary-settings");
  await app.wait(0);

  expect(stateOf(app, "fresh")["phase"]).toBe("done");
  expect(app.shows("id:legacy-import-summary-keymap")).toBe(true);
  expect(appliedOf(app)).toHaveLength(1);
  expect(appliedOf(app)[0].patch["playlist/grid_rows"]).toBe(2);
  expect(appliedOf(app)[0].overrides["playback.playPause"]).toContain("mod+space");

  await app.press("id:legacy-import-done");
  await app.waitFor("id:legacy-import-summary-settings", { state: "gone" });

  // A re-render (or the same controller's `start`) does not offer again: the
  // decision was persisted.
  await app.press("id:preview-start-again");
  expect(app.shows("id:legacy-import-prompt")).toBe(false);
  expect(stateOf(app, "fresh")["offered"]).toBe(true);
});

test("Start Fresh is remembered and the prompt never comes back", async () => {
  const app = await openPreview();
  if (app === null) return;

  await app.press("id:preview-start");
  await app.waitFor("id:legacy-import-prompt");

  await app.press("id:legacy-import-start-fresh");
  await app.waitFor("id:legacy-import-prompt", { state: "gone" });

  expect(stateOf(app, "fresh")["phase"]).toBe("idle");
  expect(stateOf(app, "fresh")["offered"]).toBe(true);

  const decisions = app.texts().find((text) => text.startsWith("decisions="));
  expect(decisions).toContain("start_fresh");

  await app.press("id:preview-start-again");
  expect(app.shows("id:legacy-import-prompt")).toBe(false);
  expect(appliedOf(app)).toHaveLength(0);
});

test("an existing settings.json suppresses the first-launch prompt", async () => {
  const app = await openPreview();
  if (app === null) return;

  await app.press("id:preview-start-existing");
  expect(app.shows("id:legacy-import-prompt")).toBe(false);
  expect(stateOf(app, "existing")["phase"]).toBe("idle");
});

test("the manual import reviews first, then applies with the automatic backup", async () => {
  const app = await openPreview();
  if (app === null) return;

  await app.press("id:preview-manual-existing");
  await app.waitFor("id:legacy-import-review-settings");

  expect(app.shows("text:Import from GridPlayer")).toBe(true);
  expect(app.shows("id:legacy-import-review-settings")).toBe(true);
  expect(app.shows("id:legacy-import-review-keymap")).toBe(true);
  // The warning that importing replaces the current settings is on screen.
  expect(app.shows("text:/replaces your current NativePlayer settings/i")).toBe(true);

  await app.press("id:legacy-import-run");
  await app.waitFor("id:legacy-import-summary-settings");
  await app.wait(0);

  expect(app.shows("id:legacy-import-backup")).toBe(true);
  expect(app.texts().join("\n")).toContain("settings.json.pre-import-backup");
  expect(stateOf(app, "existing")["phase"]).toBe("done");
  expect(appliedOf(app)).toHaveLength(1);
});

test("a parse failure shows the error, no summary, and applies nothing", async () => {
  const app = await openPreview();
  if (app === null) return;

  await app.press("id:preview-manual-fail");
  await app.waitFor("id:legacy-import-error");

  expect(app.shows("id:legacy-import-review-settings")).toBe(false);
  expect(app.shows("id:legacy-import-summary-settings")).toBe(false);
  expect(app.texts().join("\n")).toContain("no memory plan");
  // A parse failure genuinely changed nothing, so the error step says so.
  expect(app.shows("id:legacy-import-error-unchanged")).toBe(true);
  expect(app.texts().join("\n")).toContain("Nothing was changed");
  expect(stateOf(app, "failing")["phase"]).toBe("error");
  expect(stateOf(app, "failing")["errorApplied"]).toBe(false);
  expect(appliedOf(app)).toHaveLength(0);

  await app.press("id:legacy-import-close");
  await app.waitFor("id:legacy-import-error", { state: "gone" });
});

test("an import whose record write failed says the settings were imported", async () => {
  const app = await openPreview();
  if (app === null) return;

  await app.press("id:preview-manual-partial");
  await app.waitFor("id:legacy-import-review-settings");
  await app.press("id:legacy-import-run");
  await app.waitFor("id:legacy-import-error");
  await app.wait(0);

  const text = app.texts().join("\n");

  // The settings went in before the record failed: the dialog must not lie.
  expect(text).not.toContain("Nothing was changed");
  expect(text).toContain("were imported");
  expect(app.shows("id:legacy-import-error-applied")).toBe(true);
  expect(app.shows("id:legacy-import-error-unchanged")).toBe(false);
  // It points at the backup the import wrote before replacing the settings.
  expect(text).toContain("settings.json.pre-import-backup");
  expect(stateOf(app, "partial")["phase"]).toBe("error");
  expect(stateOf(app, "partial")["errorApplied"]).toBe(true);
  // No summary of counts is shown for a failed step.
  expect(app.shows("id:legacy-import-summary-settings")).toBe(false);

  await app.press("id:legacy-import-close");
  await app.waitFor("id:legacy-import-error", { state: "gone" });
});

test("the summary lists ignored categories, unmapped keys, dropped groups, unbound shortcuts and collisions", async () => {
  const app = await openPreview();
  if (app === null) return;

  // The manual path reaches the summary without the prompt.
  await app.press("id:preview-manual");
  await app.waitFor("id:legacy-import-review-settings");

  await app.press("id:legacy-import-run");
  await app.waitFor("id:legacy-import-summary-settings");
  await app.wait(0);

  const text = app.texts().join("\n");

  // Skipped by category and the unmapped key with its reason.
  expect(text).toContain("streaming (yt-dlp/streamlink) (2)");
  expect(text).toContain("network and proxy (1)");
  expect(app.shows("id:legacy-import-summary-unmapped")).toBe(true);
  expect(text).toContain("last_playlist: a GridPlayer playlist path");

  // Dropped groups: unknown action, gesture, mouse sequence and all-cells name.
  expect(app.shows("id:legacy-import-summary-dropped")).toBe(true);
  expect(text).toContain("gesture:pan (1)");
  expect(text).toContain("Play / Pause (1)");

  // Shortcuts stored for actions this build does not bind yet.
  expect(app.shows("id:legacy-import-summary-unbound")).toBe(true);
  expect(text).toContain("View Mode Fill (1)");
  expect(text).toContain("Play [ALL] (1)");

  // The refused shortcut and its reason.
  expect(text).toContain("Ctrl+Hyper+Z");

  // The collision with Save Playlist's default key is reported, never silent.
  expect(app.shows("id:legacy-import-summary-collisions")).toBe(true);
  expect(text).toContain("mod+s: file.savePlaylist, playback.playPause");
});

test("the injected picker's file is analyzed and reviewed", async () => {
  const app = await openPreview();
  if (app === null) return;

  await app.press("id:preview-choose");
  await app.waitFor("id:legacy-import-review-settings");

  expect(stateOf(app, "fresh")["phase"]).toBe("review");
  const source = app.texts().find((line) => line.includes("/chosen/from/panel/settings.ini"));
  expect(source).toBeDefined();

  await app.press("id:legacy-import-cancel");
  await app.waitFor("id:legacy-import-review-settings", { state: "gone" });
  expect(stateOf(app, "fresh")["phase"]).toBe("idle");
});

test("every converted keystroke is accepted by the real NSH keymap", async () => {
  const app = await openPreview();
  if (app === null) return;

  const conversion = convertLegacyKeymap({
    "Play / Pause": ["Ctrl+Space"],
    "Faster": ["Ctrl+U"],
    "Slower": ["Ctrl+D"],
    "View Mode Fill": ["Meta+Shift+F"],
    "Zoom In": ["Ctrl+Shift+O"],
  });

  // NSH's own parser is the final authority: a keystroke it refuses would have
  // been dropped by `bindActionKeymap` at runtime, silently. Bind every
  // converted key for real, then release them so later suites are unaffected.
  const unbinds: (() => void)[] = [];
  try {
    for (const keystrokes of Object.values(conversion.overrides)) {
      for (const keystroke of keystrokes) {
        unbinds.push(keymap.bind(keystroke, () => {}, { when: "notEditing" }));
      }
    }

    expect(unbinds.length).toBe(5);
  } finally {
    for (const unbind of unbinds) unbind();
  }
});
