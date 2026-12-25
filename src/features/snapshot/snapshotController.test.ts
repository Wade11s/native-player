// The snapshot controller (P2.6, issue #21): the toast stack, the quiet mode,
// timer lifetime and disposal, and the shortcut binder.
//
// Every port is a recording fake, so this file never touches libmpv, the
// system pasteboard, Finder or the filesystem. The controller's timer is a
// fake scheduler too: no test sleeps, and `dispose` is proved to cancel what is
// pending rather than leaving a toast to appear afterwards.

import { expect, test } from "nsh/test";

import { formatSnapshotToastMessage, SNAPSHOT_TEXT } from "./labels";
import {
  SNAPSHOT_ACTIONS,
  bindSnapshotShortcuts,
  runSnapshotAction,
  snapshotActionList,
  type SnapshotIntentHandlers,
  type SnapshotKeymapPort,
} from "./snapshotActions";
import {
  createSnapshotController,
  TOAST_LIFETIME_MS,
  type SnapshotController,
} from "./snapshotController";
import { nowFields, parseSnapshotEnvelope, snapshotSettingsFromStore } from "./snapshotBridge";
import {
  SNAPSHOT_DEFAULTS,
  type SnapshotResult,
  type SnapshotSettings,
} from "./types";

const SHOT_PATH = "/tmp/我的 shots/clip_01-02-03.456.png";

/** A fake scheduler that records its timers and never fires on its own. */
function fakeScheduler() {
  const pending = new Map<number, () => void>();
  let next = 1;
  return {
    scheduler: {
      schedule(run: () => void, ms: number) {
        const id = next;
        next += 1;
        pending.set(id, run);
        return () => {
          pending.delete(id);
        };
      },
    },
    /** Fire every timer still registered, as the clock would. */
    fireAll() {
      const runs = [...pending.values()];
      pending.clear();
      for (const run of runs) run();
    },
    size(): number {
      return pending.size;
    },
  };
}

interface Recorded {
  captures: { cellId: string; settings: SnapshotSettings }[];
  copied: string[];
  revealed: string[];
  opened: string[];
}

function fakePorts(recorded: Recorded, result?: SnapshotResult) {
  return {
    capture: {
      captureToFile(cellId: string, settings: SnapshotSettings): SnapshotResult {
        recorded.captures.push({ cellId, settings });
        return (
          result ?? {
            ok: true,
            path: SHOT_PATH,
            width: 160,
            height: 120,
            format: settings.format,
          }
        );
      },
    },
    clipboard: {
      writePngFile(path: string): SnapshotResult {
        recorded.copied.push(path);
        return { ok: true, path };
      },
    },
    finder: {
      revealInFinder(path: string) {
        recorded.revealed.push(path);
      },
      openFolder(path: string) {
        recorded.opened.push(path);
      },
    },
  };
}

function make(
  options: {
    result?: SnapshotResult;
    folder?: string;
    withTimers?: boolean;
  } = {},
): {
  controller: SnapshotController;
  recorded: Recorded;
  clock: ReturnType<typeof fakeScheduler>;
} {
  const recorded: Recorded = { captures: [], copied: [], revealed: [], opened: [] };
  const clock = fakeScheduler();

  const controller = createSnapshotController({
    ...fakePorts(recorded, options.result),
    settings: () => ({ ...SNAPSHOT_DEFAULTS }),
    screenshotsFolder: () => options.folder ?? "/tmp/我的 shots",
    scheduler: options.withTimers === false ? undefined : clock.scheduler,
  });

  return { controller, recorded, clock };
}

test("a save shows one non-modal toast with a Show in Finder action", async () => {
  const { controller, recorded, clock } = make();

  const result = await controller.takeToFile("cell-a");

  expect(result.ok).toBe(true);
  expect(result.path).toBe(SHOT_PATH);
  expect(recorded.captures.length).toBe(1);
  expect(recorded.captures[0].cellId).toBe("cell-a");
  // The settings reach the capture port unchanged (upstream's defaults).
  expect(recorded.captures[0].settings.filenameTemplate).toBe("%F_%P");
  expect(recorded.captures[0].settings.format).toBe("png");

  expect(controller.toasts().length).toBe(1);
  const toast = controller.toasts()[0];
  expect(toast.kind).toBe("info");
  expect(toast.message).toBe(SNAPSHOT_TEXT.saved);
  expect(toast.path).toBe(SHOT_PATH);
  expect(toast.actionLabel).toBe(SNAPSHOT_TEXT.showInFinder);
  expect(toast.quiet).toBe(false);
  // One dismissal timer, no modal anything.
  expect(clock.size()).toBe(1);
  expect(controller.liveTimerCount()).toBe(1);
});

test("Show in Finder reveals the exact path, spaces and non-ASCII intact", async () => {
  const { controller, recorded } = make();
  await controller.takeToFile("cell-a");

  controller.showInFinder(SHOT_PATH);

  expect(recorded.revealed).toEqual([SHOT_PATH]);
  // No process was spawned: the port is the only way out.
  expect(recorded.opened.length).toBe(0);
});

test("a copy captures a PNG and puts that file on the clipboard", async () => {
  const { controller, recorded } = make();

  const result = await controller.takeToClipboard("cell-a");

  expect(result.ok).toBe(true);
  expect(recorded.captures.length).toBe(1);
  // The clipboard item is always a PNG, whatever the settings say.
  expect(recorded.captures[0].settings.format).toBe("png");
  expect(recorded.copied).toEqual([SHOT_PATH]);

  const toast = controller.toasts()[0];
  expect(toast.message).toBe(SNAPSHOT_TEXT.copied);
  expect(toast.path).toBe(SHOT_PATH);
  expect(toast.actionLabel).toBe(SNAPSHOT_TEXT.showInFinder);
});

test("a failed save is an error toast carrying the error, never a throw", async () => {
  const { controller } = make({
    result: { ok: false, error: "permission denied writing /tmp/我的 shots" },
  });

  const result = await controller.takeToFile("cell-a");

  expect(result.ok).toBe(false);
  const toast = controller.toasts()[0];
  expect(toast.kind).toBe("error");
  expect(toast.message).toBe(SNAPSHOT_TEXT.saveFailed);
  expect(toast.detail).toContain("permission denied");
  expect(toast.actionLabel).toBeUndefined();
});

test("the quiet mode of [ALL] reports a brief warning, never a modal", async () => {
  const { controller } = make({ result: { ok: false, error: "no frame" } });

  const results = await controller.takeAllToFile(["cell-a", "cell-b"]);

  expect(results.length).toBe(2);
  expect(results.every((result) => !result.ok)).toBe(true);
  const toasts = controller.toasts();
  expect(toasts.length).toBe(2);
  for (const toast of toasts) {
    expect(toast.quiet).toBe(true);
    expect(toast.kind).toBe("warning");
    expect(toast.message).toBe(SNAPSHOT_TEXT.quietFailed);
  }
});

test("Open Screenshots Folder opens the resolved folder", () => {
  const { controller, recorded } = make({ folder: "/tmp/我的 shots" });

  controller.openScreenshotsFolder();

  expect(recorded.opened).toEqual(["/tmp/我的 shots"]);
  expect(recorded.revealed.length).toBe(0);
});

test("dismissing a toast cancels its timer; a fired timer removes it", async () => {
  const { controller, clock } = make();
  await controller.takeToFile("cell-a");
  const id = controller.toasts()[0].id;

  controller.dismissToast(id);
  expect(controller.toasts().length).toBe(0);
  expect(controller.liveTimerCount()).toBe(0);

  await controller.takeToFile("cell-a");
  expect(controller.toasts().length).toBe(1);
  expect(clock.size()).toBe(1);

  clock.fireAll();
  expect(controller.toasts().length).toBe(0);
});

test("dispose cancels every pending timer and later calls refuse", async () => {
  const { controller, clock, recorded } = make();
  await controller.takeToFile("cell-a");
  await controller.takeToClipboard("cell-a");
  expect(controller.liveTimerCount()).toBe(2);

  controller.dispose();

  expect(controller.isDisposed()).toBe(true);
  expect(controller.liveTimerCount()).toBe(0);
  expect(clock.size()).toBe(0);
  expect(controller.toasts().length).toBe(0);

  // A timer that somehow fired after dispose cannot bring a toast back: the
  // scheduler was cancelled through the controller's own cancels.
  const afterDispose = await controller.takeToFile("cell-a");
  expect(afterDispose.ok).toBe(false);
  expect(afterDispose.error).toBe(SNAPSHOT_TEXT.disposed);
  expect(controller.toasts().length).toBe(0);
  expect(recorded.captures.length).toBe(2);
});

test("the messages come from the labels, for every action", () => {
  expect(formatSnapshotToastMessage({ ok: true }, "file")).toBe(SNAPSHOT_TEXT.saved);
  expect(formatSnapshotToastMessage({ ok: false, error: "x" }, "file")).toBe(
    SNAPSHOT_TEXT.saveFailed,
  );
  expect(formatSnapshotToastMessage({ ok: false, error: "x" }, "file", true)).toBe(
    SNAPSHOT_TEXT.quietFailed,
  );
  expect(formatSnapshotToastMessage({ ok: true }, "clipboard")).toBe(SNAPSHOT_TEXT.copied);
  expect(formatSnapshotToastMessage({ ok: false }, "clipboard")).toBe(SNAPSHOT_TEXT.copyFailed);
  expect(formatSnapshotToastMessage({ ok: true }, "folder")).toBe(SNAPSHOT_TEXT.folderOpened);
  expect(formatSnapshotToastMessage({ ok: false }, "folder")).toBe(SNAPSHOT_TEXT.folderFailed);
});

test("the four screenshot settings are read with upstream defaults", () => {
  const settings = snapshotSettingsFromStore((key) => {
    const values: Record<string, unknown> = {
      "screenshots/dir": "/tmp/shots",
      "screenshots/filename_template": "%f_%n",
      "screenshots/format": "jpg",
      "screenshots/jpg_quality": 55,
    };
    return values[key];
  });
  expect(settings).toEqual({
    dir: "/tmp/shots",
    filenameTemplate: "%f_%n",
    format: "jpg",
    jpgQuality: 55,
  });

  // A malformed store never reaches Rust.
  const fallback = snapshotSettingsFromStore(() => undefined);
  expect(fallback).toEqual(SNAPSHOT_DEFAULTS);

  const clamped = snapshotSettingsFromStore((key) => {
    if (key === "screenshots/format") return "webp";
    if (key === "screenshots/jpg_quality") return 500;
    return undefined;
  });
  expect(clamped.format).toBe("png");
  expect(clamped.jpgQuality).toBe(100);
});

test("an envelope that is not JSON, or says no, is a failure", () => {
  expect(parseSnapshotEnvelope<string>("not json").ok).toBe(false);
  expect(parseSnapshotEnvelope<string>('{"ok":false,"error":"boom"}')).toEqual({
    ok: false,
    error: "boom",
  });
  expect(parseSnapshotEnvelope<string>('{"ok":true,"value":"clip"}')).toEqual({
    ok: true,
    value: "clip",
  });
  expect(parseSnapshotEnvelope<string>("null").ok).toBe(false);
});

test("the local clock fields are one-based months and real hours", () => {
  const fields = nowFields(new Date(2026, 8, 24, 13, 5, 9));
  expect(fields).toEqual({
    year: 2026,
    month: 9,
    day: 24,
    hour: 13,
    minute: 5,
    second: 9,
  });
});

test("the action descriptors carry upstream's keys and names", () => {
  expect(SNAPSHOT_ACTIONS.takeScreenshot.defaultKey).toBe("alt+s");
  expect(SNAPSHOT_ACTIONS.takeScreenshot.upstreamKey).toBe("Alt+S");
  expect(SNAPSHOT_ACTIONS.takeScreenshot.action).toBe("snapshot_to_file");
  expect(SNAPSHOT_ACTIONS.takeScreenshot.title).toBe("Take Screenshot");
  expect(SNAPSHOT_ACTIONS.takeScreenshotAll.defaultKey).toBe("shift+alt+s");
  expect(SNAPSHOT_ACTIONS.takeScreenshotAll.quiet).toBe(true);
  expect(SNAPSHOT_ACTIONS.copyFrameToClipboard.action).toBe("snapshot_to_clipboard");
  expect(SNAPSHOT_ACTIONS.openScreenshotsFolder.action).toBe("open_screenshots_folder");
  expect(SNAPSHOT_ACTIONS.openScreenshotsFolder.activeCell).toBe(false);
  expect(snapshotActionList().length).toBe(4);
});

test("the shortcut binder binds every default and unbinds once", () => {
  const bound: { keystroke: string; run: () => void }[] = [];
  const unbound: string[] = [];
  const port: SnapshotKeymapPort = {
    bind(keystroke, run) {
      bound.push({ keystroke, run });
      return () => unbound.push(keystroke);
    },
  };

  const ran: string[] = [];
  const unbind = bindSnapshotShortcuts(port, (key) => ran.push(key));

  expect(bound.map((entry) => entry.keystroke)).toEqual([
    "alt+s",
    "shift+alt+s",
    "alt+shift+c",
  ]);

  for (const entry of bound) entry.run();
  expect(ran).toEqual(["takeScreenshot", "takeScreenshotAll", "copyFrameToClipboard"]);

  unbind();
  unbind();
  expect(unbound).toEqual(["alt+s", "shift+alt+s", "alt+shift+c"]);
});

test("an intent runs only for an active cell that has a video", () => {
  const calls: string[] = [];
  let active: string | null = null;
  let hasVideo = false;

  const handlers: SnapshotIntentHandlers = {
    activeCell: () => active,
    allCells: () => ["a", "b"],
    takeToFile: (cellId) => calls.push(`file:${cellId}`),
    takeToClipboard: (cellId) => calls.push(`copy:${cellId}`),
    takeAllToFile: (ids) => calls.push(`all:${ids.join(",")}`),
    openScreenshotsFolder: () => calls.push("folder"),
    hasActiveVideo: () => hasVideo,
  };

  runSnapshotAction("takeScreenshot", handlers);
  expect(calls).toEqual([]);

  active = "a";
  runSnapshotAction("takeScreenshot", handlers);
  expect(calls).toEqual([]);

  hasVideo = true;
  runSnapshotAction("takeScreenshot", handlers);
  runSnapshotAction("copyFrameToClipboard", handlers);
  runSnapshotAction("takeScreenshotAll", handlers);
  runSnapshotAction("openScreenshotsFolder", handlers);

  expect(calls).toEqual(["file:a", "copy:a", "all:a,b", "folder"]);
});

test("an async capture port raises its toast when the worker answers", async () => {
  // The production shape: `Snapshot.captureToFile` runs on NSH's blocking
  // pool, so the controller must never assume the answer is already there —
  // and it must not block on it either.
  const recorded = { captures: 0, copied: 0 };
  const controller = createSnapshotController({
    capture: {
      async captureToFile(_cellId, settings) {
        recorded.captures += 1;
        return {
          ok: true,
          path: SHOT_PATH,
          width: 160,
          height: 120,
          format: settings.format,
        };
      },
    },
    clipboard: {
      async writePngFile(path) {
        recorded.copied += 1;
        return { ok: true, path };
      },
    },
    finder: { revealInFinder: () => {}, openFolder: () => {} },
    settings: () => ({ ...SNAPSHOT_DEFAULTS }),
    screenshotsFolder: () => "/tmp/我的 shots",
  });

  const pending = controller.takeToFile("cell-a");
  // Nothing has answered yet, so nothing has been announced: the caller is
  // free to keep painting while the worker runs.
  expect(controller.toasts().length).toBe(0);

  const result = await pending;
  expect(result.ok).toBe(true);
  expect(result.path).toBe(SHOT_PATH);
  expect(recorded.captures).toBe(1);
  expect(controller.toasts()[0].message).toBe(SNAPSHOT_TEXT.saved);

  const copied = await controller.takeToClipboard("cell-a");
  expect(copied.ok).toBe(true);
  expect(recorded.copied).toBe(1);
  expect(controller.toasts()[1].message).toBe(SNAPSHOT_TEXT.copied);

  controller.dispose();
});

test("an async capture that rejects is a toast, never a throw", async () => {
  const controller = createSnapshotController({
    capture: {
      captureToFile: () => Promise.reject(new Error("mpv refused the command")),
    },
    clipboard: { writePngFile: (path) => ({ ok: true, path }) },
    finder: { revealInFinder: () => {}, openFolder: () => {} },
    settings: () => ({ ...SNAPSHOT_DEFAULTS }),
  });

  const result = await controller.takeToFile("cell-a");
  expect(result.ok).toBe(false);
  expect(result.error).toContain("mpv refused");
  expect(controller.toasts().length).toBe(1);
  expect(controller.toasts()[0].kind).toBe("error");

  controller.dispose();
});

test("the toast lifetime is a reading pause, not a motion token", () => {
  expect(TOAST_LIFETIME_MS).toBe(6000);
});
