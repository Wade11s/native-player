// The snapshot feature's types (P2.6, issue #21).
//
// Everything a screenshot needs is a value here; the controller takes ports,
// never a native module, so every test runs without libmpv, a pasteboard or
// Finder. The defaults are upstream's `settings.py` values
// (`screenshots/dir = ""`, `screenshots/filename_template = "%F_%P"`,
// `screenshots/format = "png"`, `screenshots/jpg_quality = 90`).

/** The two formats upstream has (`ScreenshotFormat`, no webp). */
export type SnapshotFormat = "png" | "jpg";

/** The `screenshots/*` settings a save uses. */
export interface SnapshotSettings {
  /** `screenshots/dir`: empty means `<app data>/screenshots`. */
  dir: string;
  /** `screenshots/filename_template`. */
  filenameTemplate: string;
  /** `screenshots/format`. */
  format: SnapshotFormat;
  /** `screenshots/jpg_quality`, clamped to 1..=100 in Rust. */
  jpgQuality: number;
}

/** Upstream's defaults, taken when the store has no answer yet. */
export const SNAPSHOT_DEFAULTS: SnapshotSettings = {
  dir: "",
  filenameTemplate: "%F_%P",
  format: "png",
  jpgQuality: 90,
};

/**
 * What a capture answered: the saved file's path and size, or a readable
 * failure. Raw pixels never reach TSX — the save happens in Rust.
 */
export interface SnapshotResult {
  ok: boolean;
  /** The saved file's absolute path, on success. */
  path?: string;
  width?: number;
  height?: number;
  format?: SnapshotFormat;
  /** A readable failure, naming the path when one was involved. */
  error?: string;
}

/** A failed result, for tests and for a port that could not run. */
export function snapshotFailure(error: string): SnapshotResult {
  return { ok: false, error };
}

/** The kinds of notice a snapshot shows: never a modal dialog. */
export type SnapshotToastKind = "info" | "warning" | "error";

/** One non-blocking notice in the toast stack. */
export interface SnapshotToast {
  /** A stable id (`snapshot-1`), used for test ids and dismissal. */
  id: string;
  kind: SnapshotToastKind;
  /** The one-line message. */
  message: string;
  /** The path or error detail, when there is one. */
  detail?: string;
  /** The file the "Show in Finder" action reveals. */
  path?: string;
  /** The action button's label (`"Show in Finder"`), when there is one. */
  actionLabel?: string;
  /** The quiet mode of the `[ALL]` batch (`Take Screenshot [ALL]`): a brief
   * note instead of a warning per failure. */
  quiet: boolean;
}

/**
 * Captures a cell's current frame and saves it. Production is Rust's
 * `screenshot-raw` + encode + atomic write on a worker thread, reached through
 * an **async** `player-core` export (`Snapshot.captureToFile`), because the
 * capture happens on NSH's blocking pool and the UI thread must never wait for
 * it; tests pass a recording fake, which may answer directly.
 *
 * A port may therefore answer a value or a promise, and the controller handles
 * both: a synchronous answer raises its toast in the same turn (what the
 * mounted tests rely on), an asynchronous one when the worker is done.
 */
export interface SnapshotCapturePort {
  /** Capture `cellId`'s frame and write it under `settings`. */
  captureToFile(
    cellId: string,
    settings: SnapshotSettings,
  ): SnapshotResult | Promise<SnapshotResult>;
}

/** Puts an encoded PNG file on the system clipboard (Rust's pasteboard). */
export interface SnapshotClipboardPort {
  /** Put the PNG at `path` on the clipboard. */
  writePngFile(path: string): SnapshotResult | Promise<SnapshotResult>;
}

/** The Finder intents, as an argv-array runner behind a port. */
export interface SnapshotFinderPort {
  /** Show `path` in a Finder window with the file selected. */
  revealInFinder(path: string): void;
  /** Open the folder `path` in Finder. */
  openFolder(path: string): void;
}

/** A cancellable timer, so a test never sleeps and `dispose` cancels. */
export interface SnapshotScheduler {
  /** Run `run` after `ms`; the returned function cancels it. */
  schedule(run: () => void, ms: number): () => void;
}

/** The controller's injected dependencies. */
export interface SnapshotControllerDeps {
  capture: SnapshotCapturePort;
  clipboard: SnapshotClipboardPort;
  finder: SnapshotFinderPort;
  /** The settings in effect (defaults when absent). */
  settings?: () => SnapshotSettings;
  /** The resolved screenshots folder, for "Open Screenshots Folder". */
  screenshotsFolder?: () => string;
  /** The timer (real `setTimeout` when absent, so `app.clock` drives it). */
  scheduler?: SnapshotScheduler;
  /** How long a toast stays up (default `TOAST_LIFETIME_MS`). */
  toastLifetimeMs?: number;
}
