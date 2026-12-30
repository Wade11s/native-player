// Pure-headless UI tests for the canvas's native file drop (issue #85, ADR 0033).
//
// Two hosts, both pure headless (no libmpv, no native panel, no OS window):
//
// 1. `CanvasDropPreview.tsx` — the overlay itself: every label variant, and the
//    proof that a full-canvas overlay with `pointerEvents: "none"` never takes
//    a press away from what is beneath it.
// 2. `AppShellPreview.tsx` — the integrated shell over `createMemoryShellDeps`:
//    `app.dropFiles` (NSH's Finder-drop driver) reaches the ONE listener set on
//    `playback-canvas`, the memory intake port records
//    `intake:drop:<count>:<target>:<action>`, cells appear, the footer states
//    the outcome, and a `.gpls` drop opens the playlist port instead of adding
//    cells.

import { type App, expect, open, test } from "nsh/test";

async function closeRoot(app: App): Promise<void> {
  try {
    await app.window("shell-preview").pressClose();
  } catch {
    // Window already closed.
  }
  app.dispose();
}

const localPause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

async function untilLocal(cond: () => boolean, ms: number, label: string): Promise<void> {
  const start = Date.now();
  while (!cond()) {
    if (Date.now() - start > ms) throw new Error(`timed out waiting for ${label}`);
    await localPause(25);
  }
}

test("the drag-over overlay shows each drop variant and never blocks the canvas beneath", async () => {
  const app = await open("./CanvasDropPreview.tsx", {
    platform: "macos",
    width: 900,
    height: 600,
  });
  try {
    // Idle: no overlay at all, no pill, nothing to read.
    expect(app.shows("id:canvas-drop-overlay")).toBe(false);
    expect(app.shows("id:canvas-drop-label")).toBe(false);
    expect(app.texts()).toContain("presses=0");

    // Add (insert): the default drop, with the drag's count.
    await app.press("id:drop-preview-add");
    await untilLocal(() => app.shows("id:canvas-drop-overlay"), 5_000, "the drop overlay");
    expect(app.texts()).toContain("Drop to add videos");
    expect(app.texts()).toContain("2 items");
    expect(app.shows("id:canvas-drop-frame")).toBe(true);
    expect(app.shows("id:icon-canvas-drop")).toBe(true);

    // The overlay covers the whole canvas, yet a press goes through it: the
    // button underneath is the one that hears it (`pointerEvents: "none"`).
    await app.press("id:drop-preview-under");
    await untilLocal(() => app.texts().includes("presses=1"), 5_000, "a press under the overlay");
    expect(app.shows("id:canvas-drop-overlay")).toBe(true);
    expect(app.texts()).toContain("Drop to add videos");

    // Replace: what the same drop would do with `drop_action_external=replace`.
    await app.press("id:drop-preview-replace");
    await untilLocal(() => app.texts().includes("Drop to replace"), 5_000, "the replace label");
    expect(app.texts()).toContain("1 item");
    expect(app.texts().some((text) => text === "1 items")).toBe(false);

    // Playlist: a `.gpls` drag opens the document instead of adding cells.
    await app.press("id:drop-preview-playlist");
    await untilLocal(() => app.texts().includes("Open dropped playlist"), 5_000, "the playlist label");
    expect(app.shows("id:icon-canvas-drop")).toBe(true);

    // Cleared: back to no overlay, and the canvas still hears presses.
    await app.press("id:drop-preview-clear");
    await untilLocal(() => !app.shows("id:canvas-drop-overlay"), 5_000, "the overlay to clear");
    await app.press("id:drop-preview-under");
    await untilLocal(() => app.texts().includes("presses=2"), 5_000, "a press after the overlay");
  } finally {
    await closeRoot(app);
  }
});

test("a Finder drop on the canvas adds cells through the intake port", async () => {
  const app = await open("../shell/AppShellPreview.tsx", {
    platform: "macos",
    width: 1440,
    height: 960,
  });
  try {
    await untilLocal(() => app.shows("id:playback-canvas"), 15_000, "the canvas");
    // The empty canvas offers the empty state; no cell is open yet.
    expect(app.shows("id:canvas-open-files")).toBe(true);
    // System-titlebar preview window (`titleBar().height === 0`): no explicit
    // hidden-bar drag strip is mounted over the canvas (issue #91 review L1).
    expect(app.shows("id:canvas-window-drag-strip")).toBe(false);
    expect(app.shows("id:canvas-drop-overlay")).toBe(false);
    expect(app.shows("id:canvas-cell-c1")).toBe(false);

    // The memory intake port plans the drop without touching the disk, so a
    // synthetic demo path is enough to prove the whole path: drop → plan →
    // cells → footer sentence → probe record.
    await app.dropFiles("id:playback-canvas", ["file:///tmp/np-shell-demo/dropped-a.mp4"]);
    await untilLocal(() => app.shows("id:canvas-cell-c1"), 15_000, "the dropped cell");

    const probe = () => app.texts().find((text) => text.includes("events=")) ?? "";
    expect(probe()).toContain("intake:drop:1:none:insert");
    expect(app.shows("id:canvas-cell-c1")).toBe(true);
    expect(app.shows("id:canvas-window-drag-strip-c1")).toBe(false);
    expect(app.shows("id:canvas-open-files")).toBe(false);
    // The global control bar (and the summary sentence in it) is hidden until
    // the pointer reaches the canvas's top band (issue #89); the drop itself
    // never reveals it, so at rest the cell has the canvas to itself.
    expect(app.shows("id:playback-canvas-summary")).toBe(false);
    await app.hover("id:canvas-top-hover-zone");
    await untilLocal(() => app.shows("id:playback-summary-pill"), 5_000, "the top control bar");
    expect(app.shows("id:playback-canvas-summary")).toBe(true);
    // …and leaving the band takes it away again.
    await app.hover("id:playback-canvas");
    await app.wait(500);
    expect(app.shows("id:playback-canvas-summary")).toBe(false);

    const status = () => app.texts().find((text) => text.startsWith("notice=")) ?? "";
    expect(status()).toContain("notice=Drop: added 1 item");
    expect(status()).toContain("intent=canvas:drop");
    // The plan reached the shell's own summary line too.
    expect(app.texts().some((text) => text.includes("intake=plan with 1 placement"))).toBe(true);
    // The overlay never stays up after a drop (the trailing FileDragLeave is a
    // no-op because the drop cleared the state synchronously).
    expect(app.shows("id:canvas-drop-overlay")).toBe(false);
    expect(app.shows("id:canvas-drop-label")).toBe(false);
    // A drop never opens a browser or a panel.
    expect(app.openedUrls()).toEqual([]);
  } finally {
    await closeRoot(app);
  }
});

test("a dropped .gpls opens the playlist port and does not also add cells", async () => {
  const app = await open("../shell/AppShellPreview.tsx", {
    platform: "macos",
    width: 1440,
    height: 960,
  });
  try {
    await untilLocal(() => app.shows("id:playback-canvas"), 15_000, "the canvas");

    // The memory playlist port holds no document for this path, so the session
    // reports its own error notice — and, crucially, no cell is planned.
    await app.dropFiles("id:playback-canvas", [
      "file:///tmp/np-shell-demo/a.mp4",
      "file:///tmp/np-shell-demo/Demo.gpls",
    ]);

    const status = () => app.texts().find((text) => text.startsWith("notice=")) ?? "";
    await untilLocal(() => status().includes("error:"), 15_000, "the playlist error notice");
    expect(status()).toContain("intent=canvas:drop");
    // Upstream `_drop_files` returns after opening the playlist: the other
    // path in the same drop is not added to cells either.
    expect(app.shows("id:canvas-cell-c1")).toBe(false);
    expect(app.shows("id:canvas-open-files")).toBe(true);
    const probe = () => app.texts().find((text) => text.includes("events=")) ?? "";
    expect(probe()).not.toContain("intake:drop");
    expect(app.openedUrls()).toEqual([]);
  } finally {
    await closeRoot(app);
  }
});
