// The snapshot controller (P2.6, issue #21): the one object the shell keeps
// for the life of the window, holding the non-blocking toast stack.
//
// It owns no native call of its own — capture, the clipboard and Finder are
// injected ports ([`SnapshotCapturePort`], [`SnapshotClipboardPort`],
// [`SnapshotFinderPort`]) — so every test runs with fakes and never touches
// the user's clipboard, Finder, a process, or libmpv.
//
// Threading: the capture port is the Rust worker (mpv command + encode + atomic
// write) reached through NSH's blocking pool — `Snapshot.captureToFile` is an
// async export, so the JS thread is never parked on the 10 s capture budget —
// and this file only formats the answer into a toast. It never sees a pixel. A
// port may answer a value (the tests' recording fakes, which raise their toast
// in the same turn) or a promise (production); both are handled.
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
  /**
   * Capture `cellId`'s frame and save it as the settings say.
   *
   * The capture runs on Rust's blocking pool, so the answer arrives a turn
   * later in production; a synchronous port (the tests) still raises its toast
   * in the same turn.
   */
  takeToFile(cellId: string, options?: SnapshotActionOptions): Promise<SnapshotResult>;
  /** Capture the frame as a PNG and put that file on the clipboard. */
  takeToClipboard(
    cellId: string,
    options?: SnapshotActionOptions,
  ): Promise<SnapshotResult>;
  /** The `[ALL]` batch: every cell, quietly (upstream's `Take Screenshot [ALL]`). */
  takeAllToFile(cellIds: string[]): Promise<SnapshotResult[]>;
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

/** Whether a port answered a promise rather than a value. */
function isPromise<T>(value: T | Promise<T>): value is Promise<T> {
  return (
    typeof value === "object" &&
    value !== null &&
    typeof (value as { then?: unknown }).then === "function"
  );
}

/** A port's rejection as a readable failure, never a throw at the caller. */
function portFailure(error: unknown): SnapshotResult {
  return snapshotFailure(String(error));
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

  /** Report one capture answer, on the file or the clipboard path. */
  function report(
    result: SnapshotResult,
    action: "file" | "clipboard",
    quiet: boolean,
  ): SnapshotResult {
    if (result.ok) {
      successToast(result, action, quiet);
    } else {
      failureToast(result, action, quiet);
    }
    return result;
  }

  /** The file capture, answering a value when the port answered one. */
  function fileOutcome(
    cellId: string,
    options: SnapshotActionOptions = {},
  ): SnapshotResult | Promise<SnapshotResult> {
    if (disposed) return disposedFailure();
    const quiet = options.silent === true;

    const capture = deps.capture.captureToFile(cellId, settings());
    if (!isPromise(capture)) {
      // A synchronous port: the toast is raised in this turn, exactly as the
      // mounted tests expect, and the caller still gets a promise.
      return report(capture, "file", quiet);
    }

    return Promise.resolve(capture).then(
      (result) => report(result, "file", quiet),
      (error) => report(portFailure(error), "file", quiet),
    );
  }

  function takeToFile(
    cellId: string,
    options: SnapshotActionOptions = {},
  ): Promise<SnapshotResult> {
    const outcome = fileOutcome(cellId, options);
    return isPromise(outcome) ? outcome : Promise.resolve(outcome);
  }

  /** Put the captured file on the clipboard, which may answer a promise. */
  function copyToClipboard(
    capture: SnapshotResult,
    quiet: boolean,
  ): SnapshotResult | Promise<SnapshotResult> {
    if (!capture.ok || capture.path === undefined) {
      failureToast(capture, "clipboard", quiet);
      return capture;
    }

    const path = capture.path;
    const written = deps.clipboard.writePngFile(path);
    const finish = (answer: SnapshotResult): SnapshotResult =>
      report({ ...answer, path }, "clipboard", quiet);

    if (!isPromise(written)) return finish(written);
    return Promise.resolve(written).then(finish, (error) =>
      finish(portFailure(error)),
    );
  }

  function takeToClipboard(
    cellId: string,
    options: SnapshotActionOptions = {},
  ): Promise<SnapshotResult> {
    if (disposed) return Promise.resolve(disposedFailure());
    const quiet = options.silent === true;

    // The clipboard item is a PNG, so a JPEG setting is overridden for this
    // capture; the file it lands in is a normal screenshot either way.
    const capture = deps.capture.captureToFile(cellId, {
      ...settings(),
      format: "png",
    });

    if (!isPromise(capture)) {
      const outcome = copyToClipboard(capture, quiet);
      return isPromise(outcome) ? outcome : Promise.resolve(outcome);
    }

    return Promise.resolve(capture).then(
      (result) => copyToClipboard(result, quiet),
      (error) => copyToClipboard(portFailure(error), quiet),
    );
  }

  return {
    toasts: () => stack(),

    takeToFile,

    takeToClipboard,

    takeAllToFile(cellIds) {
      if (disposed) return Promise.resolve(cellIds.map(() => disposedFailure()));

      // Every cell at once would be a warning per cell, all for the same
      // reason more often than not (upstream's `is_quiet` rule).
      //
      // One capture at a time for an asynchronous port, so a batch never puts
      // four decodes in flight; a synchronous port runs the whole batch here,
      // in this turn, which is what the mounted tests read.
      const results: SnapshotResult[] = [];
      let index = 0;

      const step = (): SnapshotResult[] | Promise<SnapshotResult[]> => {
        while (index < cellIds.length) {
          const outcome = fileOutcome(cellIds[index], { silent: true });
          index += 1;
          if (isPromise(outcome)) {
            return outcome.then((result) => {
              results.push(result);
              return step();
            });
          }
          results.push(outcome);
        }
        return results;
      };

      const answer = step();
      return isPromise(answer) ? answer : Promise.resolve(answer);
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
