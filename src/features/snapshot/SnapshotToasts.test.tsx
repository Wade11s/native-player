// The mounted snapshot UI (P2.6, issue #21): the toast stack, its actions and
// the default shortcut, on the real NSH runtime in pure headless mode.
//
// Every test opens `./SnapshotPreview.tsx`, which mounts the real controller
// and the real `SnapshotToasts` over recording fake ports: the capture answers
// a path with spaces and non-ASCII characters, the clipboard records the file
// it would put on the pasteboard, and Finder records the argv it would run.
// **No test here touches libmpv, the user's clipboard, a process or Finder** —
// the only way out of the controller is a port.
//
// The manual clock (`open(..., { clock })` + `app.clock.runFor`) drives the
// toast's dismissal timer, so nothing sleeps.

import { type App, expect, open, test } from "nsh/test";

import { PREVIEW_FOLDER_PATH, PREVIEW_SHOT_PATH } from "./previewFixtures";

const ENTRY = "./SnapshotPreview.tsx";

function openPreview(): Promise<App> {
  return open(ENTRY, {
    platform: "macos",
    width: 900,
    height: 700,
    clock: { time: new Date(2026, 8, 24, 13, 5, 9) },
  });
}

/** One diagnostics line by prefix. */
function line(app: App, prefix: string): string {
  const found = app.texts().find((text) => text.startsWith(prefix));
  if (found === undefined) throw new Error(`no diagnostics line starting with ${prefix}`);
  return found;
}

test("a save shows a non-modal toast with a Show in Finder action", async () => {
  const app = await openPreview();

  try {
    await app.press("id:snapshot-take-file");

    expect(app.shows("text:Screenshot saved")).toBe(true);
    expect(app.shows("text:Show in Finder")).toBe(true);
    expect(app.shows("text:Dismiss")).toBe(true);
    expect(line(app, "captures=")).toBe("captures=cell-a");
    // The toast carries the saved path as its detail, never a modal.
    expect(app.texts()).toContain(PREVIEW_SHOT_PATH);
  } finally {
    app.dispose();
  }
});

test("Show in Finder reveals the exact path, spaces and non-ASCII intact", async () => {
  const app = await openPreview();

  try {
    await app.press("id:snapshot-take-file");
    await app.press("text:Show in Finder");

    expect(line(app, "revealed=")).toBe(`revealed=${PREVIEW_SHOT_PATH}`);
    // The folder action was not run, and no toast was raised in its place.
    expect(line(app, "opened=")).toBe("opened=");
  } finally {
    app.dispose();
  }
});

test("Copy Frame to Clipboard records the PNG file and says so", async () => {
  const app = await openPreview();

  try {
    await app.press("id:snapshot-copy");

    expect(line(app, "copied=")).toBe(`copied=${PREVIEW_SHOT_PATH}`);
    expect(app.shows("text:Frame copied to the clipboard")).toBe(true);
  } finally {
    app.dispose();
  }
});

test("Open Screenshots Folder opens the resolved folder", async () => {
  const app = await openPreview();

  try {
    await app.press("id:snapshot-open-folder");

    expect(line(app, "opened=")).toBe(`opened=${PREVIEW_FOLDER_PATH}`);
    expect(app.shows("text:Opened the screenshots folder")).toBe(true);
  } finally {
    app.dispose();
  }
});

test("a failed save is an error toast with the detail, never a throw", async () => {
  const app = await openPreview();

  try {
    await app.press("id:snapshot-fail-next");
    await app.press("id:snapshot-take-file");

    expect(app.shows("text:Could not save the screenshot")).toBe(true);
    expect(app.shows("text:/permission denied/")).toBe(true);
    // The app is still alive: the next press works.
    await app.press("id:snapshot-take-file");
    expect(app.shows("text:Screenshot saved")).toBe(true);
  } finally {
    app.dispose();
  }
});

test("the [ALL] batch reports one quiet warning, not a modal per cell", async () => {
  const app = await openPreview();

  try {
    await app.press("id:snapshot-fail-next");
    await app.press("id:snapshot-take-all");

    // The first cell failed quietly, the second saved.
    expect(app.shows("text:Screenshot failed")).toBe(true);
    expect(app.shows("text:Screenshot saved")).toBe(true);
    expect(app.shows("text:Could not save the screenshot")).toBe(false);
    expect(line(app, "captures=")).toBe("captures=cell-a,cell-b");
  } finally {
    app.dispose();
  }
});

test("a toast dismisses by its button and by the clock's lifetime", async () => {
  const app = await openPreview();

  try {
    await app.press("id:snapshot-take-file");
    expect(app.shows("text:Screenshot saved")).toBe(true);

    await app.press("id:snapshot-dismiss-snapshot-1");
    expect(app.shows("text:Screenshot saved")).toBe(false);

    await app.press("id:snapshot-take-file");
    expect(app.shows("text:Screenshot saved")).toBe(true);

    const clock = app.clock;
    if (clock === null) throw new Error("the manual clock was not installed");
    await clock.runFor(6000);
    expect(app.shows("text:Screenshot saved")).toBe(false);
  } finally {
    app.dispose();
  }
});

test("alt+s takes a screenshot, and the disposer stops the shortcut", async () => {
  const app = await openPreview();

  try {
    await app.keyboard.press("alt+s");
    expect(line(app, "captures=")).toBe("captures=cell-a");

    await app.press("id:snapshot-unbind");
    expect(line(app, "files=")).toContain("keymap=unbound");

    await app.keyboard.press("alt+s");
    expect(line(app, "captures=")).toBe("captures=cell-a");

    // The disposer removed every binding, not just the one that was pressed.
    await app.keyboard.press("shift+alt+s");
    expect(line(app, "captures=")).toBe("captures=cell-a");
  } finally {
    app.dispose();
  }
});
