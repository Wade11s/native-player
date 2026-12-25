// The snapshot controller (P2.6, issue #21): the one object the shell keeps
// for the life of the window, holding the non-blocking toast stack.
//
// It owns no native call of its own — capture, the clipboard and Finder are
// injected ports ([`SnapshotCapturePort`], [`SnapshotClipboardPort`],
// [`SnapshotFinderPort`]) — so every test runs with fakes and never touches
// the user's clipboard, Finder, a process, or libmpv.
//
// Threading: the capture port is the Rust worker (mpv command + encode + atomic
// write, off the UI thread); this file only formats the answer into a toast.
// It never sees a pixel.
//
// Toasts are **non-blocking and never modal** (upstream's `Screenshot saved`
// appears on the cell, never in a dialog), carry a "Show in Finder" action
// when there is a file, and dismiss themselves on a timer the caller can
// cancel with [`SnapshotController.dispose`]. Quiet mode (`Take Screenshot
// [ALL]`, upstream's `Shift+Alt+S`) reports a brief failure note instead of a
// warning per cell.

import { type Accessor, signal } from "nsh";

import { SNAPSHOT_TEXT, formatSnapshotToastMessage } from "./labels";
import {
  SNAPSHOT_DEFAULTS,
  type SnapshotControllerDeps,
  type SnapshotResult,
  type SnapshotScheduler,
  type SnapshotSettings,
  type SnapshotToast,
  snapshotFailure,
} from "./types";

/** How long a toast stays up: long enough to press its action, short enough
 * not to sit over the video (the app's `slow` motion token is 360 ms, this is
 * a reading pause, not motion). */
export const TOAST_LIFETIME_MS = 6000;

/** The options a caller passes per action. */
export interface SnapshotActionOptions {
  /** The `[ALL]` batch's quiet mode: a brief note, never a warning per cell. */
  silent?: boolean;
}

/** The controller the shell creates once and disposes with its window. */
export interface SnapshotController {
  /** The live toast stack (an accessor: read it in JSX). */
  toasts: Accessor<SnapshotToast[]>;
  /** Capture `cellId`'s frame and save it as the settings say. */
  takeToFile(cellId: string, options?: SnapshotActionOptions): SnapshotResult;
  /** Capture the frame as a PNG and put that file on the clipboard. */
  takeToClipboard(cellId: string, options?: SnapshotActionOptions): SnapshotResult;
  /** The `[ALL]` batch: every cell, quietly (upstream's `Take Screenshot [ALL]`). */
  takeAllToFile(cellIds: string[]): SnapshotResult[];
  /** Reveal `path` in Finder. */
  showInFinder(path: string): void;
  /** Open the resolved screenshots folder in Finder. */
  openScreenshotsFolder(): void;
  /** Remove one toast now (its timer is cancelled). */
  dismissToast(id: string): void;
  /** Cancel every timer and clear the stack; later calls answer a failure. */
  dispose(): void;
  /** Whether `dispose` ran. */
  isDisposed(): boolean;
  /** How many dismissal timers are live (a test asserts `dispose` cancels). */
  liveTimerCount(): number;
}

/** A timer that cancels, and does nothing once it fired. */
function realScheduler(): SnapshotScheduler {
  return {
    schedule(run, ms) {
      let cancelled = false;
      const handle = setTimeout(() => {
        if (!cancelled) run();
      }, ms);
      return () => {
        cancelled = true;
        clearTimeout(handle);
      };
    },
  };
}

/**
 * Create the controller.
 *
 * The settings accessor is called per action, so a settings change applies to
 * the next screenshot without recreating the controller (NSH's one-owner rule:
 * the shell's settings signal is read, never copied).
 */
export function createSnapshotController(
  deps: SnapshotControllerDeps,
): SnapshotController {
  const stack = signal<SnapshotToast[]>([]);
  const timers = new Map<string, () => void>();
  const scheduler = deps.scheduler ?? realScheduler();
  const lifetime = deps.toastLifetimeMs ?? TOAST_LIFETIME_MS;
  const settingsOf = deps.settings ?? (() => SNAPSHOT_DEFAULTS);

  let disposed = false;
  let nextId = 1;

  function remove(id: string): void {
    const cancel = timers.get(id);
    if (cancel !== undefined) {
      cancel();
      timers.delete(id);
    }
    stack.set(stack().filter((toast) => toast.id !== id));
  }

  function push(toast: Omit<SnapshotToast, "id">): SnapshotToast {
    const id = `snapshot-${nextId}`;
    nextId += 1;

    const item: SnapshotToast = { ...toast, id };
    stack.set([...stack(), item]);

    if (!disposed) {
      const cancel = scheduler.schedule(() => {
        timers.delete(id);
        stack.set(stack().filter((entry) => entry.id !== id));
      }, lifetime);
      timers.set(id, cancel);
    }

    return item;
  }

  function successToast(
    result: SnapshotResult,
    action: "file" | "clipboard",
    quiet: boolean,
  ): void {
    push({
      kind: "info",
      message: formatSnapshotToastMessage(result, action, quiet),
      detail: result.path,
      path: result.path,
      actionLabel: result.path === undefined ? undefined : SNAPSHOT_TEXT.showInFinder,
      quiet,
    });
  }

  function failureToast(
    result: SnapshotResult,
    action: "file" | "clipboard" | "folder",
    quiet: boolean,
  ): void {
    push({
      kind: quiet ? "warning" : "error",
      message: formatSnapshotToastMessage(result, action, quiet),
      detail: result.error ?? result.path,
      path: result.path,
      actionLabel:
        action === "clipboard" && result.path !== undefined
          ? SNAPSHOT_TEXT.showInFinder
          : undefined,
      quiet,
    });
  }

  function settings(): SnapshotSettings {
    return settingsOf();
  }

  function disposedFailure(): SnapshotResult {
    return snapshotFailure(SNAPSHOT_TEXT.disposed);
  }

  function takeToFile(
    cellId: string,
    options: SnapshotActionOptions = {},
  ): SnapshotResult {
    if (disposed) return disposedFailure();
    const quiet = options.silent === true;

    const result = deps.capture.captureToFile(cellId, settings());
    if (result.ok) {
      successToast(result, "file", quiet);
    } else {
      failureToast(result, "file", quiet);
    }
    return result;
  }

  function takeToClipboard(
    cellId: string,
    options: SnapshotActionOptions = {},
  ): SnapshotResult {
    if (disposed) return disposedFailure();
    const quiet = options.silent === true;

    // The clipboard item is a PNG, so a JPEG setting is overridden for this
    // capture; the file it lands in is a normal screenshot either way.
    const capture = deps.capture.captureToFile(cellId, {
      ...settings(),
      format: "png",
    });
    if (!capture.ok || capture.path === undefined) {
      failureToast(capture, "clipboard", quiet);
      return capture;
    }

    const written = deps.clipboard.writePngFile(capture.path);
    if (!written.ok) {
      failureToast({ ...written, path: capture.path }, "clipboard", quiet);
      return written;
    }

    successToast({ ...written, path: capture.path }, "clipboard", quiet);
    return { ...written, path: capture.path };
  }

  return {
    toasts: () => stack(),

    takeToFile,

    takeToClipboard,

    takeAllToFile(cellIds) {
      if (disposed) return cellIds.map(() => disposedFailure());
      // Every cell at once would be a warning per cell, all for the same
      // reason more often than not (upstream's `is_quiet` rule).
      return cellIds.map((cellId) => takeToFile(cellId, { silent: true }));
    },

    showInFinder(path) {
      if (disposed) return;
      try {
        deps.finder.revealInFinder(path);
      } catch (error) {
        push({
          kind: "error",
          message: SNAPSHOT_TEXT.folderFailed,
          detail: String(error),
          path,
          quiet: false,
        });
      }
    },

    openScreenshotsFolder() {
      if (disposed) return;

      const folder = deps.screenshotsFolder?.();
      if (folder === undefined || folder.length === 0) {
        failureToast(
          snapshotFailure("no screenshots folder is configured"),
          "folder",
          false,
        );
        return;
      }

      try {
        deps.finder.openFolder(folder);
        push({
          kind: "info",
          message: formatSnapshotToastMessage({ ok: true }, "folder"),
          detail: folder,
          quiet: false,
        });
      } catch (error) {
        failureToast(snapshotFailure(String(error)), "folder", false);
      }
    },

    dismissToast(id) {
      remove(id);
    },

    dispose() {
      disposed = true;
      for (const cancel of timers.values()) cancel();
      timers.clear();
      stack.set([]);
    },

    isDisposed() {
      return disposed;
    },

    liveTimerCount() {
      return timers.size;
    },
  };
}
