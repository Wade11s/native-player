// The Sync Offset dialog and sync controls on the headless host (P2.4, issue
// #19).
//
// The screen is `./SyncPreview.tsx`: the real `SyncOffsetDialog` and the real
// `SyncModeControls` over a real `SyncController` and the in-memory port. No
// video, no decoder, no sound, no native window and no `--target`: this is pure
// headless `nsh test`, so it can run on a machine someone is using.
//
// What it proves, by pressing what a user would:
//
// - the dialog opens for a cell and shows its offset in upstream's format;
// - ±1 frame moves by the file's frame time (20 ms at 50 fps), ±0.1 s and ±1 s
//   by their exact steps, and the readouts follow;
// - a typed offset applies, an invalid one shows the error and changes nothing;
// - Reset takes this cell back to 0:00 and Clear sync offsets takes them all;
// - the seek-sync select offers the three upstream modes and sets one;
// - the three switches toggle and the state follows;
// - Escape closes the dialog and it reopens (the `open` signal stayed in
//   sync with the dialog);
// - in timecode mode an offset step moves the cell at once and the frame
//   comparison names where it moved to.
import { type App, expect, open, test } from "nsh/test";

/** Open the preview (in-memory port; `width`/`height` are headless-only). */
async function openPreview(): Promise<App | null> {
  try {
    return await open("./SyncPreview.tsx", {
      platform: "macos",
      width: 760,
      height: 720,
    });
  } catch (error) {
    if ((error as { code?: string }).code === "ERR_NSH_TEST_UNSUPPORTED") {
      return null;
    }
    throw error;
  }
}

/** The controller's published state, from the preview's diagnostic line. */
function stateOf(app: App): {
  config: { seekSyncMode: string; viewSync: boolean; pauseSync: boolean; rateSync: boolean };
  cells: { cell: string; syncOffsetMs: number; offsetTxt: string; positionMs: number }[];
} {
  const line = app.texts().find((text) => text.startsWith("sync="));
  if (line === undefined) throw new Error("no sync= diagnostic line");
  return JSON.parse(line.slice("sync=".length));
}

/** The last outcome, from the diagnostic line. */
function outcomeOf(app: App): { commands: { kind: string; cell: string; positionMs?: number }[] } | null {
  const line = app.texts().find((text) => text.startsWith("outcome="));
  if (line === undefined) throw new Error("no outcome= diagnostic line");
  return JSON.parse(line.slice("outcome=".length));
}

/** Open the dialog for a cell and wait for it. */
async function openDialog(app: App, cell: "a" | "b"): Promise<void> {
  await app.press(`id:open-${cell}`);
  await app.waitFor("text:Set sync offset");
}

test("the dialog opens on the cell's offset in upstream's format", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await openDialog(app, "b");

    expect(app.texts()).toContain("Set sync offset");
    await app.waitFor("id:sync-offset-value");
    expect(app.texts()).toContain("-0:03");
    expect(app.texts()).toContain("-3000 ms");
    expect(app.texts()).toContain("Shared moment: 0:10.000");
    expect(app.texts()).toContain("This cell: 0:07.000");
  } finally {
    app?.dispose();
  }
});

test("a frame step moves by the file's frame time", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;
    await openDialog(app, "b");

    await app.press("id:sync-offset-frame-forward");
    await app.waitFor("text:-0:02.980");
    expect(stateOf(app).cells[1].syncOffsetMs).toBe(-2980);

    await app.press("id:sync-offset-frame-back");
    await app.waitFor("text:-0:03");
    expect(stateOf(app).cells[1].syncOffsetMs).toBe(-3000);
  } finally {
    app?.dispose();
  }
});

test("the second and tenth steps are their exact milliseconds", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;
    await openDialog(app, "b");

    await app.press("id:sync-offset-step-100");
    await app.waitFor("text:-0:02.900");
    expect(stateOf(app).cells[1].syncOffsetMs).toBe(-2900);

    await app.press("id:sync-offset-step-1000");
    await app.waitFor("text:-0:01.900");
    expect(stateOf(app).cells[1].syncOffsetMs).toBe(-1900);

    await app.press("id:sync-offset-step--1000");
    await app.waitFor("text:-0:02.900");
    expect(stateOf(app).cells[1].syncOffsetMs).toBe(-2900);
  } finally {
    app?.dispose();
  }
});

test("a typed offset applies and an invalid one changes nothing", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;
    await openDialog(app, "b");

    await app.type("label:Offset", "1500");
    await app.press("id:sync-offset-apply");
    await app.waitFor("text:+0:01.500");
    expect(stateOf(app).cells[1].syncOffsetMs).toBe(1500);

    await app.type("label:Offset", "abc");
    await app.press("id:sync-offset-apply");
    await app.waitFor("text:Type a whole number of milliseconds.");
    expect(stateOf(app).cells[1].syncOffsetMs).toBe(1500);
  } finally {
    app?.dispose();
  }
});

test("Reset takes this cell to 0:00 and Clear sync offsets takes them all", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await openDialog(app, "a");
    await app.press("id:sync-offset-step-1000");
    await app.waitFor("id:sync-offset-value");

    await app.press("id:sync-offset-reset");
    await app.waitFor("text:0:00");
    expect(stateOf(app).cells[0].syncOffsetMs).toBe(0);

    await app.press("id:sync-offset-close");
    await app.waitFor("text:Set sync offset", { state: "gone" });

    await openDialog(app, "b");
    await app.press("id:sync-offset-reset-all");
    await app.waitFor("text:0:00");
    expect(stateOf(app).cells.every((cell) => cell.syncOffsetMs === 0)).toBe(true);
  } finally {
    app?.dispose();
  }
});

test("the seek-sync select offers the three upstream modes", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;
    await openDialog(app, "a");

    await app.press("label:Seek sync");
    await app.waitFor("text:Sync by percent");
    expect(app.texts()).toContain("Disabled");
    expect(app.texts()).toContain("Sync by timecode");

    await app.press("text:Sync by timecode");
    await app.waitFor("label:Seek sync");
    expect(stateOf(app).config.seekSyncMode).toBe("timecode");
  } finally {
    app?.dispose();
  }
});

test("the three switches toggle and the state follows", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;
    await openDialog(app, "a");

    await app.press("label:Play / pause");
    expect(stateOf(app).config.pauseSync).toBe(true);
    await app.press("label:Play / pause");
    expect(stateOf(app).config.pauseSync).toBe(false);

    await app.press("label:Speed");
    expect(stateOf(app).config.rateSync).toBe(true);

    await app.press("label:Zoom and position");
    expect(stateOf(app).config.viewSync).toBe(true);
  } finally {
    app?.dispose();
  }
});

test("in timecode mode an offset step moves the cell at once", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await openDialog(app, "b");
    await app.press("label:Seek sync");
    await app.waitFor("text:Sync by timecode");
    await app.press("text:Sync by timecode");
    await app.waitFor("label:Seek sync");

    await app.press("id:sync-offset-frame-forward");

    await app.waitFor("id:sync-offset-moved-to");
    const outcome = outcomeOf(app);
    expect(outcome?.commands).toContainEqual({
      kind: "seek",
      cell: "b",
      positionMs: 7020,
    });
    expect(app.texts()).toContain("Moved to 0:07.020");
    expect(stateOf(app).cells[1].positionMs).toBe(7020);
  } finally {
    app?.dispose();
  }
});

test("Escape closes the dialog and it reopens", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await openDialog(app, "a");
    await app.keyboard.press("escape");
    await app.waitFor("text:Set sync offset", { state: "gone" });

    await openDialog(app, "b");
    await app.waitFor("id:sync-offset-value");
    expect(app.texts()).toContain("-0:03");
  } finally {
    app?.dispose();
  }
});

test("Line up here makes what the two cells show now the same moment", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.press("id:line-up");
    await app.waitFor("id:sync-state");

    const state = stateOf(app);
    expect(state.cells[0].syncOffsetMs).toBe(0);
    expect(state.cells[1].syncOffsetMs).toBe(-3000);
    expect(state.config.seekSyncMode).toBe("timecode");
  } finally {
    app?.dispose();
  }
});
