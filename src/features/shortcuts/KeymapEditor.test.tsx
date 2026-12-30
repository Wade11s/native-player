// The Keyboard Shortcuts editor's mounted pure-headless tests (P3.3, issue
// #27).
//
// The screen (`./ShortcutsPreview.tsx`) runs the real store, the real live
// binding port (`keymap.bind` over the app the test opened), the real editor
// and recorder. Settings and file panels are in memory, and the engine is a
// recording stand-in, so no `settings.json` is written, no panel opens and no
// session starts.
//
// # Why the recorder is fed `KeyEvent`s by the harness
//
// NSH's headless engine routes `app.keyboard.press` to the app's keymap, then
// the application menu, then the focused input, then Escape — it never
// synthesizes a hardware key event into a view's `onKeyDown` (the probe is in
// `docs/spike/p3.3-shortcuts-verification.md`). So recording is driven through
// the harness's `feed-*` controls, which call the recorder's own capture handler
// with the same `KeyEvent` shape the platform sends. The **keyboard** is still
// used for the acceptance criterion that matters most: while the recorder is
// open, `space` and `mod+right` fire nothing.
//
// The preview's module scope is shared by every test in this file (NSH loads a
// test file's modules once), so each test starts from `resetPreview`: the
// overrides cleared and the engine's call log emptied.

import { type App, expect, open, test } from "nsh/test";

/** Open the preview. */
async function openPreview(): Promise<App> {
  return open("./ShortcutsPreview.tsx", { platform: "macos", width: 980, height: 860 });
}

/** One diagnostics line by prefix. */
function line(app: App, prefix: string): string {
  const text = app.texts().find((entry) => entry.startsWith(prefix));
  if (text === undefined) throw new Error(`no diagnostics line starting with ${prefix}`);
  return text.slice(prefix.length);
}

/** The parsed JSON of one diagnostics line. */
function json<T>(app: App, prefix: string): T {
  return JSON.parse(line(app, prefix)) as T;
}

/** Clear the overrides and the engine's call log, then open the editor. */
async function resetPreview(app: App): Promise<void> {
  await app.press("id:reset-store");
  await app.press("id:reset-calls");
}

/** Clear the store and open the editor dialog. */
async function openEditor(app: App): Promise<void> {
  await resetPreview(app);
  await app.press("id:open-editor");
  await app.waitFor("text:Keyboard Shortcuts");
}

/** Replace the search field's text. */
async function search(app: App, text: string): Promise<void> {
  await app.clear("label:Search");
  await app.type("label:Search", text);
}

/** Press a row's Change (or Add) button and wait for the recorder. */
async function record(app: App, id: string, which: "change" | "add" = "change"): Promise<void> {
  await app.press(`id:keymap-${which}-${id.replace(/[^A-Za-z0-9]+/g, "-")}`);
  await app.waitFor("id:keymap-record-capture");
}

/** The recorder's preview text. */
function previewText(app: App): string {
  return app.texts().find((text) => text.length > 0 && text.startsWith("⌘")) ?? "";
}

test("the editor lists every action and the filters select them", async () => {
  const app = await openPreview();
  try {
    await openEditor(app);

    // A search by title.
    await search(app, "play/pause");
    await app.waitFor("id:keymap-row-playback-playPause");
    expect(app.count("id:keymap-row-file-openFiles")).toBe(0);

    // A search by category label, then the category select.
    await search(app, "");
    await app.press("id:keymap-category-select");
    await app.waitFor("text:Gestures");
    await app.press("text:Gestures");
    for (const gesture of ["move-video", "drop-switch", "pan", "zoom-select"]) {
      await app.waitFor(`id:keymap-row-gesture-${gesture}`);
    }

    // The keyboard tab hides the gestures; the gestures tab shows only them.
    await app.press("id:keymap-tab-keyboard");
    expect(app.count("id:keymap-row-gesture-pan")).toBe(0);
    await app.press("id:keymap-tab-gestures");
    await app.waitFor("id:keymap-row-gesture-pan");

    // A gesture is not recorded from keys: it has a picker of what it can be,
    // and the fixed one has none at all.
    expect(app.count("id:keymap-change-gesture-pan")).toBe(0);
    expect(app.enabled("id:keymap-gesture-select-gesture-pan")).toBe(true);
    expect(app.enabled("id:keymap-gesture-select-gesture-drop-switch")).toBe(true);
    expect(app.count("id:keymap-gesture-select-gesture-move-video")).toBe(0);

    // A row bound to a default shows its label and Reset is off.
    await app.press("id:keymap-tab-all");
    await app.press("id:keymap-category-select");
    await app.waitFor("text:All Categories");
    await app.press("text:All Categories");
    await search(app, "play/pause");
    expect(app.enabled("id:keymap-reset-playback-playPause")).toBe(false);

    await app.press("id:keymap-done");
    await app.waitFor("text:Keyboard Shortcuts", { state: "gone" });
  } finally {
    app.dispose();
  }
});

test("recording a shortcut shows it, binds it and persists it", async () => {
  const app = await openPreview();
  try {
    await openEditor(app);
    await search(app, "play/pause");

    await record(app, "playback.playPause");
    // The app keymap is suspended while the recorder is open.
    expect(line(app, "bound=")).toBe("false");
    expect(line(app, "recording=")).toBe("true");

    // A plain letter, then Save.
    await app.press("id:feed-p");
    await app.waitFor("text:P");
    expect(app.enabled("id:keymap-record-save")).toBe(true);
    await app.press("id:keymap-record-save");
    await app.waitFor("text:Keyboard Shortcuts");

    const pause = json<{ bindings: string[]; labels: string[]; isOverridden: boolean }>(
      app,
      "pause=",
    );
    expect(pause.bindings).toEqual(["P"]);
    expect(pause.labels).toEqual(["P"]);
    expect(pause.isOverridden).toBe(true);
    expect(json<Record<string, string[]>>(app, "overrides=")).toEqual({
      "playback.playPause": ["P"],
    });

    // The row's badge followed, and Reset is available now.
    await search(app, "play/pause");
    await app.waitFor("id:keymap-row-playback-playPause");
    expect(app.enabled("id:keymap-reset-playback-playPause")).toBe(true);

    // Reset removes the override and restores the defaults.
    await app.press("id:keymap-reset-playback-playPause");
    expect(json<Record<string, string[]>>(app, "overrides=")).toEqual({});
    // The Active Cell's own Play/Pause default is the physical Control+Space
    // plus upstream's click (issue #87: `Space` itself belongs to [ALL]).
    expect(json<{ bindings: string[] }>(app, "pause=").bindings).toEqual(["Meta+Space", "Click"]);
  } finally {
    app.dispose();
  }
});

test("the recorder suspends the app keymap, so Space and mod+right fire nothing", async () => {
  const app = await openPreview();
  try {
    await openEditor(app);
    await search(app, "play/pause");

    // With no recorder open, Space reaches the Active Cell through the keymap.
    await app.press("id:keymap-done");
    await app.waitFor("text:Keyboard Shortcuts", { state: "gone" });
    await app.keyboard.press("space");
    expect(line(app, "calls=")).toBe("pause");
    await app.press("id:reset-calls");

    // While recording, the keymap is unbound: nothing runs.
    await app.press("id:open-editor");
    await app.waitFor("text:Keyboard Shortcuts");
    await search(app, "play/pause");
    await record(app, "playback.playPause");
    expect(line(app, "bound=")).toBe("false");
    await app.keyboard.press("space");
    await app.keyboard.press("mod+right");
    expect(line(app, "calls=")).toBe("");
    // The recorder itself never saw them (headless), but the app ran nothing.

    // Cancel rebinds; Space works again.
    await app.press("id:keymap-record-cancel");
    await app.waitFor("text:Keyboard Shortcuts");
    expect(line(app, "bound=")).toBe("true");
    await app.press("id:keymap-done");
    await app.waitFor("text:Keyboard Shortcuts", { state: "gone" });
    await app.keyboard.press("space");
    expect(line(app, "calls=")).toBe("pause");
  } finally {
    app.dispose();
  }
});

test("Escape cancels once, binds on the second press, and Bind Escape is one press", async () => {
  const app = await openPreview();
  try {
    await openEditor(app);
    await search(app, "play/pause");

    // One Escape: armed, nothing to save.
    await record(app, "playback.playPause");
    await app.press("id:feed-escape");
    await app.waitFor("id:keymap-record-status");
    expect(app.enabled("id:keymap-record-save")).toBe(false);
    // A second Escape binds the Escape key itself.
    await app.press("id:feed-escape");
    expect(app.enabled("id:keymap-record-save")).toBe(true);
    await app.press("id:keymap-record-save");
    await app.waitFor("text:Keyboard Shortcuts");
    expect(json<{ bindings: string[] }>(app, "pause=").bindings).toEqual(["Esc"]);

    // Bind Escape does it in one press.
    await record(app, "playback.playPause");
    await app.press("id:keymap-bind-escape");
    expect(app.enabled("id:keymap-record-save")).toBe(true);
    await app.press("id:keymap-record-cancel");
    await app.waitFor("text:Keyboard Shortcuts");

    // Cancel writes nothing.
    expect(json<Record<string, string[]>>(app, "overrides=")).toEqual({
      "playback.playPause": ["Esc"],
    });
  } finally {
    app.dispose();
  }
});

test("a conflict offers Cancel, Keep Both and Reassign, and Reassign moves the chord", async () => {
  const app = await openPreview();
  try {
    await openEditor(app);
    await search(app, "faster");

    await record(app, "playback.rateUp");
    await app.press("id:feed-space");
    await app.press("id:keymap-record-save");
    await app.waitFor("id:keymap-conflict-dialog");
    expect(app.texts()).toContain("Shortcut already in use");

    // Cancel writes nothing.
    await app.press("id:keymap-conflict-cancel");
    await app.waitFor("id:keymap-conflict-dialog", { state: "gone" });
    expect(json<Record<string, string[]>>(app, "overrides=")).toEqual({});

    // Reassign: the chord moves off `Play / Pause [ALL]`, which owned `Space`
    // (issue #87) and keeps nothing else; the Active Cell's own Play/Pause keeps
    // its Control+Space and upstream's click, untouched.
    await record(app, "playback.rateUp");
    await app.press("id:feed-space");
    await app.press("id:keymap-record-save");
    await app.waitFor("id:keymap-conflict-dialog");
    await app.press("id:keymap-conflict-reassign");
    await app.waitFor("id:keymap-conflict-dialog", { state: "gone" });

    expect(json<{ bindings: string[] }>(app, "rate=").bindings).toEqual(["Space"]);
    expect(json<{ bindings: string[] }>(app, "pause=").bindings).toEqual(["Meta+Space", "Click"]);
    // The group action keeps upstream's two media keys, which it cannot bind but
    // does display, so its override is no longer the default.
    expect(json<Record<string, string[]>>(app, "overrides=")).toEqual({
      "playback.rateUp": ["Space"],
      "playback.playPauseAll": ["Media Play", "Toggle Media Play/Pause"],
    });
    await app.waitFor("text:/Reassigned from Play \\/ Pause All/");

    // The new binding is the live one: Space now runs Faster. (The old owner is
    // still a manifest action and still runs from a menu — `keymapStore.test.ts`
    // dispatches it through `dispatchAction` after the same reassignment.)
    await app.press("id:keymap-done");
    await app.waitFor("text:Keyboard Shortcuts", { state: "gone" });
    await app.press("id:reset-calls");
    await app.keyboard.press("space");
    expect(line(app, "calls=")).toBe("rate:1.1");
  } finally {
    app.dispose();
  }
});

test("Keep Both tells the truth about upstream's priority", async () => {
  const app = await openPreview();
  try {
    await openEditor(app);

    // First give Rate Up the Space chord by reassigning it.
    await search(app, "faster");
    await record(app, "playback.rateUp");
    await app.press("id:feed-space");
    await app.press("id:keymap-record-save");
    await app.waitFor("id:keymap-conflict-dialog");
    await app.press("id:keymap-conflict-reassign");
    await app.waitFor("id:keymap-conflict-dialog", { state: "gone" });

    // Now a second action takes Space too; Keep Both keeps one owner and says so.
    await search(app, "slower");
    await record(app, "playback.rateDown");
    await app.press("id:feed-space");
    await app.press("id:keymap-record-save");
    await app.waitFor("id:keymap-conflict-dialog");
    await app.press("id:keymap-conflict-keepboth");
    await app.waitFor("id:keymap-conflict-dialog", { state: "gone" });
    await app.waitFor("text:/Upstream priority keeps Space on Play\\/Pause|Upstream priority keeps Space on Faster/");

    // Exactly one owner has it, and it is the first in the manifest's order.
    const overrides = json<Record<string, string[]>>(app, "overrides=");
    const owners = Object.entries(overrides)
      .filter(([, chords]) => chords.includes("Space"))
      .map(([id]) => id);
    expect(owners).toEqual(["playback.rateUp"]);
  } finally {
    app.dispose();
  }
});

test("Reset All Shortcuts and Reset All Gestures ask first and honour both answers", async () => {
  const app = await openPreview();
  try {
    await openEditor(app);

    // Make one shortcut and one gesture override.
    await search(app, "faster");
    await record(app, "playback.rateUp");
    await app.press("id:feed-mod-p");
    await app.press("id:keymap-record-save");
    await app.waitFor("text:Keyboard Shortcuts");
    await search(app, "move picture");
    await app.press("id:keymap-gesture-select-gesture-pan");
    await app.waitFor("text:Ctrl+Drag");
    await app.press("text:Ctrl+Drag");
    expect(Object.keys(json<Record<string, string[]>>(app, "overrides=")).sort()).toEqual([
      "gesture:pan",
      "gesture:zoom_select",
      "playback.rateUp",
    ]);

    // Cancel changes nothing.
    app.onDialog(() => "Cancel");
    await app.press("id:keymap-reset-all-shortcuts");
    expect(Object.keys(json<Record<string, string[]>>(app, "overrides=")).length).toBe(3);

    // Confirm resets the shortcuts and keeps the gestures.
    app.onDialog(() => "Reset");
    await app.press("id:keymap-reset-all-shortcuts");
    await app.waitFor("text:/Reset to the defaults/");
    expect(Object.keys(json<Record<string, string[]>>(app, "overrides=")).sort()).toEqual([
      "gesture:pan",
      "gesture:zoom_select",
    ]);
    expect(json<{ bindings: string[] }>(app, "rate=").bindings).toEqual(["C"]);

    // And the gestures reset on their own.
    app.onDialog(() => "Reset");
    await app.press("id:keymap-reset-all-gestures");
    await app.waitFor("text:/Reset to the defaults/");
    expect(json<Record<string, string[]>>(app, "overrides=")).toEqual({});
    expect(json<string[]>(app, "gestures=")).toEqual(["Middle-Drag"]);
    // Dismissing with no action (`null`) is not a confirmation either.
    app.onDialog(() => null);
    await app.press("id:keymap-reset-all-gestures");
    expect(json<Record<string, string[]>>(app, "overrides=")).toEqual({});
  } finally {
    app.dispose();
  }
});

test("Export writes the file and Import restores it", async () => {
  const app = await openPreview();
  try {
    await openEditor(app);

    await search(app, "faster");
    await record(app, "playback.rateUp");
    await app.press("id:feed-mod-p");
    await app.press("id:keymap-record-save");
    await app.waitFor("text:Keyboard Shortcuts");
    const before = json<Record<string, string[]>>(app, "overrides=");

    await app.press("id:keymap-export");
    await app.waitFor("text:/Exported to/");

    // Wipe through the store, then import the exported text.
    await app.press("id:keymap-done");
    await app.waitFor("text:Keyboard Shortcuts", { state: "gone" });
    await app.press("id:reset-store");
    expect(json<Record<string, string[]>>(app, "overrides=")).toEqual({});
    await app.press("id:open-editor");
    await app.waitFor("text:Keyboard Shortcuts");
    await app.press("id:keymap-import");
    await app.waitFor("text:/Imported/");
    expect(json<Record<string, string[]>>(app, "overrides=")).toEqual(before);
    expect(json<{ bindings: string[] }>(app, "rate=").bindings).toEqual(["Ctrl+P"]);
  } finally {
    app.dispose();
  }
});

test("a P2.9 map imports into the editor's rows with no format errors", async () => {
  const app = await openPreview();
  try {
    await resetPreview(app);
    // The file panel's in-memory content, set before the dialog opens.
    await app.press("id:import-p29");
    await app.press("id:open-editor");
    await app.waitFor("text:Keyboard Shortcuts");

    await app.press("id:keymap-import");
    await app.waitFor("text:/Imported/");
    expect(json<Record<string, string[]>>(app, "overrides=")).toEqual({
      "playback.playPause": ["Ctrl+Shift+P"],
      // A menu-owned action's imported chord is visible and editable too.
      "file.openFiles": ["Ctrl+Alt+P"],
    });

    await search(app, "open files");
    await app.waitFor("id:keymap-row-file-openFiles");
    expect(app.texts()).toContain("⌥⌘P");
    expect(app.enabled("id:keymap-change-file-openFiles")).toBe(true);
  } finally {
    app.dispose();
  }
});

test("a bare upstream map imports, and a bad file writes nothing", async () => {
  const app = await openPreview();

  try {
    // A bare `KeymapOverrides` object, keyed by upstream names.
    await resetPreview(app);
    await app.press("id:import-bare");
    await app.press("id:open-editor");
    await app.waitFor("text:Keyboard Shortcuts");
    await app.press("id:keymap-import");
    await app.waitFor("text:/Imported/");
    expect(json<Record<string, string[]>>(app, "overrides=")).toEqual({
      "playback.playPause": ["Ctrl+Alt+P"],
    });
    await app.press("id:keymap-done");
    await app.waitFor("text:Keyboard Shortcuts", { state: "gone" });

    // Invalid JSON: a readable error, and the map is untouched.
    await app.press("id:import-garbage");
    await app.press("id:open-editor");
    await app.waitFor("text:Keyboard Shortcuts");
    await app.press("id:keymap-import");
    await app.waitFor("id:keymap-import-error");
    expect(json<Record<string, string[]>>(app, "overrides=")).toEqual({
      "playback.playPause": ["Ctrl+Alt+P"],
    });
    await app.press("id:keymap-done");
    await app.waitFor("text:Keyboard Shortcuts", { state: "gone" });

    // A version this build does not read is refused, not guessed at.
    await app.press("id:import-bad-version");
    await app.press("id:open-editor");
    await app.waitFor("text:Keyboard Shortcuts");
    await app.press("id:keymap-import");
    await app.waitFor("text:/unsupported keymap version/");
    expect(json<Record<string, string[]>>(app, "overrides=")).toEqual({
      "playback.playPause": ["Ctrl+Alt+P"],
    });
  } finally {
    app.dispose();
  }
});

test("the Mouse & Wheel panel moves a wheel chord to another action", async () => {
  const app = await openPreview();
  try {
    await openEditor(app);

    await app.press("id:keymap-tab-gestures");
    await app.waitFor("id:keymap-mouse-panel");
    const select = "id:keymap-mouse-select-Ctrl-Wheel-Up";
    await app.waitFor(select);

    // Narrow the picker to the seek actions, then choose one.
    await app.type("label:Mouse chord action search", "seek forward");
    await app.press(select);
    await app.waitFor("text:Seek Forward (Short)");
    await app.press("text:Seek Forward (Short)");
    await app.waitFor("text:/now runs Seek Forward \\(Short\\)/");

    const mouse = json<{ chord: string; ownerId: string }[]>(app, "mouse=");
    const wheelUp = mouse.find((binding) => binding.chord === "Ctrl+Wheel-Up");
    expect(wheelUp?.ownerId).toBe("playback.seekForwardShort");
    // It left the old owner.
    expect(json<Record<string, string[]>>(app, "overrides=")["video.zoomIn"]).toEqual(["+"]);

  } finally {
    app.dispose();
  }
});

test("Only overridden narrows the list to what the user changed", async () => {
  const app = await openPreview();
  try {
    await openEditor(app);

    await search(app, "faster");
    await record(app, "playback.rateUp");
    await app.press("id:feed-mod-p");
    await app.press("id:keymap-record-save");
    await app.waitFor("text:Keyboard Shortcuts");

    await search(app, "");
    await app.press("id:keymap-only-overridden");
    await app.waitFor("id:keymap-row-playback-rateUp");
    // Only one row is left: the list renders just it.
    expect(app.count("id:keymap-row-playback-playPause")).toBe(0);
    expect(app.count("id:keymap-row-file-openFiles")).toBe(0);
    // Turning it off brings the whole catalog back (its first row at least).
    await app.press("id:keymap-only-overridden");
    await app.waitFor("id:keymap-row-file-openFiles");
  } finally {
    app.dispose();
  }
});
test("Add opens the recorder from the Add button with a truthful Escape hint, and Cancel writes nothing", async () => {
  const app = await openPreview();
  try {
    await openEditor(app);
    await search(app, "play/pause");

    await record(app, "playback.playPause", "add");
    expect(line(app, "recording=")).toBe("true");
    expect(line(app, "bound=")).toBe("false");

    const hint = "Escape clears and arms (does not close). Two Escapes or Bind Escape sets Escape; Cancel closes.";
    const texts = app.texts();
    expect(texts).toContain(hint);
    expect(texts.some((text) => text.includes("Escape cancels."))).toBe(false);

    await app.press("id:keymap-record-cancel");
    await app.waitFor("text:Keyboard Shortcuts");
    expect(line(app, "recording=")).toBe("false");
    expect(json<Record<string, string[]>>(app, "overrides=")).toEqual({});
    expect(json<{ bindings: string[] }>(app, "pause=").bindings).toEqual(["Meta+Space", "Click"]);
  } finally {
    app.dispose();
  }
});
