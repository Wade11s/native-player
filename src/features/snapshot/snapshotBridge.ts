// The bridge to `player-core`'s `Snapshot` module (P2.6, issue #21).
//
// Like `settingsBridge.ts`, every port is an **interface** and the `Snapshot`
// module is injected, so the JSON translation (`{"ok": true, "value": …}` /
// `{"ok": false, "error": …}`) is tested with a fake and no native module
// loads in a plain unit test.
//
// What crosses:
//
// - the **capture** — `Snapshot.captureToFile(sessionId, request)` looks the
//   live `PlayerEngine` session up, takes its handle under the session's
//   command lock, and runs `screenshot-raw video` + encode + atomic write on
//   NSH's blocking pool. It is **async**, so the UI thread never waits the
//   capture budget out; only the path, the size and the failure ever come
//   back, never a pixel;
// - the **pure naming rules** (the Rust port of upstream's
//   `utils/screenshots.py`), so a previewed filename is the one Rust would
//   write;
// - the **platform intents** — the PNG on the clipboard and the Finder reveal
//   — which production backs with the `Snapshot` module and tests back with a
//   recording port.
//
// `snapshotSettingsFromStore` reads the four `screenshots/*` keys the settings
// store (issue #15) already persists, applying upstream's defaults to anything
// missing or malformed: a wrong format or an out-of-range quality never
// reaches Rust.

import { Snapshot as NativeSnapshot } from "player-core";

import type {
  SnapshotCapturePort,
  SnapshotClipboardPort,
  SnapshotFinderPort,
  SnapshotFormat,
  SnapshotResult,
  SnapshotSettings,
} from "./types";
import { SNAPSHOT_DEFAULTS, snapshotFailure } from "./types";

/** The `player-core` `Snapshot` members this bridge uses, as plain
 * signatures. The generated module satisfies them; a test passes its own. */
export interface SnapshotModule {
  renderFilename(request: string): string;
  screenshotsDir(settingValue: string, defaultBase: string): string;
  unknownSpecifiers(template: string): string[];
  hasCounter(template: string): boolean;
  positionTxt(positionMs: number, withMs: boolean): string;
  defaults(): string;
  constants(): string;
  /** Capture a live session's frame and save it (NSH blocking pool: async). */
  captureToFile(sessionId: string, requestJson: string): Promise<string>;
  /** Put a PNG file on the clipboard (NSH blocking pool: async). */
  writeClipboardFile(path: string): Promise<string>;
  revealInFinder(path: string): string;
  openFolder(path: string): string;
}

/** The ten naming rules' numbers, as Rust answers them. */
export interface SnapshotConstants {
  screenshotsDirName: string;
  defaultStem: string;
  maxExtensionLength: number;
  maxStemLength: number;
  maxTitleLength: number;
  maxNameTries: number;
  formats: SnapshotFormat[];
  formatExtensions: Record<SnapshotFormat, string>;
  pixelFormats: string[];
  captureMode: string;
  captureBudgetMs: number;
}

/** The `now` fields a filename request carries (local wall-clock time). */
export interface SnapshotNow {
  year: number;
  month: number;
  day: number;
  hour: number;
  minute: number;
  second: number;
}

/** One `renderFilename` request, as Rust deserializes it. */
export interface SnapshotFilenameRequest {
  template: string;
  title: string;
  positionMs: number;
  number?: number;
  now: SnapshotNow;
}

/** A Rust answer's envelope. */
export interface SnapshotEnvelope<T> {
  ok: boolean;
  value?: T;
  error?: string;
}

/** Parse a Rust envelope without ever throwing. */
export function parseSnapshotEnvelope<T>(json: string): SnapshotEnvelope<T> {
  let parsed: unknown;
  try {
    parsed = JSON.parse(json);
  } catch (error) {
    return { ok: false, error: `the answer is not JSON: ${String(error)}` };
  }

  if (typeof parsed !== "object" || parsed === null) {
    return { ok: false, error: "the answer is not a JSON object" };
  }

  const record = parsed as Record<string, unknown>;
  if (record.ok !== true) {
    return {
      ok: false,
      error:
        typeof record.error === "string" && record.error.length > 0
          ? record.error
          : "the answer is a failure",
    };
  }

  return { ok: true, value: record.value as T };
}

/** The local wall-clock fields of a `Date`, as the filename rules want them. */
export function nowFields(date: Date): SnapshotNow {
  return {
    year: date.getFullYear(),
    month: date.getMonth() + 1,
    day: date.getDate(),
    hour: date.getHours(),
    minute: date.getMinutes(),
    second: date.getSeconds(),
  };
}

/** The naming port: the pure rules, one method each. */
export interface SnapshotNamingPort {
  /** The filename stem Rust would use. */
  renderFilename(request: SnapshotFilenameRequest): {
    ok: boolean;
    stem?: string;
    error?: string;
  };
  /** The folder a screenshot goes in. */
  screenshotsDir(settingValue: string, defaultBase: string): string;
  /** The template's unfilled specifiers, as written. */
  unknownSpecifiers(template: string): string[];
  /** Whether the template counts with `%n`. */
  hasCounter(template: string): boolean;
  /** A position as a filename spells it. */
  positionTxt(positionMs: number, withMs: boolean): string;
  /** The settings defaults. */
  defaults(): SnapshotSettings;
  /** The rules' numbers. */
  constants(): SnapshotConstants;
}

/** What the real ports need from the shell to reach a cell's session. */
export interface RustSnapshotOptions {
  /**
   * The `PlayerEngine` session playing in a cell — the shell's session store
   * (the same map `engineStore` holds: cell id → session id). Defaults to the
   * cell id itself, which is what a preview or a one-cell shell passes.
   */
  sessionId?: (cellId: string) => string | null;
  /**
   * The app data folder an empty `screenshots/dir` falls back to
   * (`<data>/screenshots`). Defaults to `""`, which makes an empty setting a
   * readable failure instead of a write into an unknown folder.
   */
  dataDir?: () => string;
  /** The wall clock the filename rules read (default: `new Date()`). */
  now?: () => Date;
}

/** The ports the shell wires: capture, naming, clipboard, Finder. */
export interface RustSnapshotPorts {
  capture: SnapshotCapturePort;
  naming: SnapshotNamingPort;
  clipboard: SnapshotClipboardPort;
  finder: SnapshotFinderPort;
}

/** What `captureToFile` answers inside `{ok: true, value: …}`. */
interface CaptureAnswer {
  path?: string;
  width?: number;
  height?: number;
  format?: string;
}

/**
 * The production ports over a `Snapshot` module (the real one by default).
 *
 * The finder port throws on a refused launch so the controller can turn it
 * into a failure toast; a port that silently swallowed it would leave the
 * user pressing a button that did nothing.
 */
export function rustSnapshotPorts(
  module: SnapshotModule = NativeSnapshot,
  options: RustSnapshotOptions = {},
): RustSnapshotPorts {
  const sessionOf = options.sessionId ?? ((cellId: string) => cellId);
  const dataDir = options.dataDir ?? (() => "");
  const now = options.now ?? (() => new Date());

  const naming: SnapshotNamingPort = {
    renderFilename(request) {
      const answer = parseSnapshotEnvelope<string>(
        module.renderFilename(
          JSON.stringify({
            template: request.template,
            title: request.title,
            position_ms: Math.trunc(request.positionMs),
            number: request.number ?? 1,
            now: request.now,
          }),
        ),
      );
      if (!answer.ok) return { ok: false, error: answer.error };
      return { ok: true, stem: answer.value ?? "" };
    },

    screenshotsDir(settingValue, defaultBase) {
      const answer = parseSnapshotEnvelope<string>(
        module.screenshotsDir(settingValue, defaultBase),
      );
      return answer.ok ? (answer.value ?? "") : "";
    },

    unknownSpecifiers(template) {
      return module.unknownSpecifiers(template);
    },

    hasCounter(template) {
      return module.hasCounter(template);
    },

    positionTxt(positionMs, withMs) {
      return module.positionTxt(Math.trunc(positionMs), withMs);
    },

    defaults() {
      const parsed = safeParse(module.defaults());
      if (parsed === null) return SNAPSHOT_DEFAULTS;
      return {
        dir: asString(parsed.dir, SNAPSHOT_DEFAULTS.dir),
        filenameTemplate: asString(
          parsed.filenameTemplate,
          SNAPSHOT_DEFAULTS.filenameTemplate,
        ),
        format: asFormat(parsed.format) ?? SNAPSHOT_DEFAULTS.format,
        jpgQuality: asQuality(parsed.jpgQuality),
      };
    },

    constants() {
      const parsed = safeParse(module.constants());
      const empty: SnapshotConstants = {
        screenshotsDirName: "screenshots",
        defaultStem: "screenshot",
        maxExtensionLength: 5,
        maxStemLength: 150,
        maxTitleLength: 100,
        maxNameTries: 100_000,
        formats: ["png", "jpg"],
        formatExtensions: { png: "png", jpg: "jpg" },
        pixelFormats: ["bgr0", "bgra", "rgb0", "rgba"],
        captureMode: "video",
        captureBudgetMs: 10_000,
      };
      if (parsed === null) return empty;
      return {
        screenshotsDirName: asString(
          parsed.screenshotsDirName,
          empty.screenshotsDirName,
        ),
        defaultStem: asString(parsed.defaultStem, empty.defaultStem),
        maxExtensionLength:
          asNumber(parsed.maxExtensionLength) ?? empty.maxExtensionLength,
        maxStemLength: asNumber(parsed.maxStemLength) ?? empty.maxStemLength,
        maxTitleLength: asNumber(parsed.maxTitleLength) ?? empty.maxTitleLength,
        maxNameTries: asNumber(parsed.maxNameTries) ?? empty.maxNameTries,
        formats: Array.isArray(parsed.formats)
          ? parsed.formats.filter(isFormat)
          : empty.formats,
        formatExtensions: empty.formatExtensions,
        pixelFormats: Array.isArray(parsed.pixelFormats)
          ? parsed.pixelFormats.filter(
              (entry): entry is string => typeof entry === "string",
            )
          : empty.pixelFormats,
        captureMode: asString(parsed.captureMode, empty.captureMode),
        captureBudgetMs:
          asNumber(parsed.captureBudgetMs) ?? empty.captureBudgetMs,
      };
    },
  };

  /**
   * The capture port: the one that reaches libmpv.
   *
   * The folder is resolved here (the settings store's `screenshots/dir` plus
   * the app data folder), the filename and the encode happen in Rust, and the
   * export runs on NSH's blocking pool — so this port answers a promise and
   * the UI thread never waits for the capture. An `{ok: false}` envelope
   * becomes a failure result, never a throw.
   */
  const capture: SnapshotCapturePort = {
    async captureToFile(cellId, settings) {
      const sessionId = sessionOf(cellId);
      if (sessionId === null || sessionId.length === 0) {
        return snapshotFailure(
          "the cell has no playing session to take a screenshot of",
        );
      }

      // An empty `screenshots/dir` means "the data folder's screenshots", so
      // it needs a data folder to mean anything; the resolution itself is
      // Rust's own rule, asked for here so the request carries the final path.
      const base = dataDir();
      if (settings.dir.trim().length === 0 && base.trim().length === 0) {
        return snapshotFailure(
          "the screenshots folder could not be resolved: the setting is empty and no data folder was given",
        );
      }

      const directory = naming.screenshotsDir(settings.dir, base);
      if (directory.length === 0) {
        return snapshotFailure("the screenshots folder could not be resolved");
      }

      let answer: string;
      try {
        answer = await module.captureToFile(
          sessionId,
          JSON.stringify({
            template: settings.filenameTemplate,
            directory,
            format: settings.format,
            jpg_quality: settings.jpgQuality,
            now: nowFields(now()),
          }),
        );
      } catch (error) {
        return snapshotFailure(`the capture failed: ${String(error)}`);
      }

      const envelope = parseSnapshotEnvelope<CaptureAnswer>(answer);
      if (!envelope.ok) {
        return snapshotFailure(envelope.error ?? "the capture failed");
      }

      const value = envelope.value ?? {};
      return {
        ok: true,
        path: value.path,
        width: value.width,
        height: value.height,
        format: asFormat(value.format) ?? settings.format,
      };
    },
  };

  const clipboard: SnapshotClipboardPort = {
    async writePngFile(path) {
      let answer: string;
      try {
        answer = await module.writeClipboardFile(path);
      } catch (error) {
        return snapshotFailure(`the clipboard refused the image: ${String(error)}`);
      }

      const envelope = parseSnapshotEnvelope<unknown>(answer);
      return envelope.ok
        ? { ok: true, path }
        : snapshotFailure(envelope.error ?? "the clipboard refused the image");
    },
  };

  const finder: SnapshotFinderPort = {
    revealInFinder(path) {
      const answer = parseSnapshotEnvelope<unknown>(module.revealInFinder(path));
      if (!answer.ok) throw new Error(answer.error ?? "Finder could not reveal it");
    },
    openFolder(path) {
      const answer = parseSnapshotEnvelope<unknown>(module.openFolder(path));
      if (!answer.ok) throw new Error(answer.error ?? "Finder could not open it");
    },
  };

  return { capture, naming, clipboard, finder };
}

/**
 * The four `screenshots/*` settings in effect, from a store getter.
 *
 * Anything missing or malformed takes upstream's default, so a corrupt
 * `screenshots/format` can never be handed to the encoder and a quality of
 * `0` never produces an empty JPEG.
 */
export function snapshotSettingsFromStore(
  get: (key: string) => unknown,
): SnapshotSettings {
  return {
    dir: asString(get("screenshots/dir"), SNAPSHOT_DEFAULTS.dir),
    filenameTemplate: asString(
      get("screenshots/filename_template"),
      SNAPSHOT_DEFAULTS.filenameTemplate,
    ),
    format: asFormat(get("screenshots/format")) ?? SNAPSHOT_DEFAULTS.format,
    jpgQuality: asQuality(get("screenshots/jpg_quality")),
  };
}

function safeParse(json: string): Record<string, unknown> | null {
  try {
    const parsed: unknown = JSON.parse(json);
    if (typeof parsed !== "object" || parsed === null) return null;
    return parsed as Record<string, unknown>;
  } catch {
    return null;
  }
}

function asString(value: unknown, fallback: string): string {
  return typeof value === "string" ? value : fallback;
}

function asNumber(value: unknown): number | undefined {
  if (typeof value !== "number" || !Number.isFinite(value)) return undefined;
  return Math.trunc(value);
}

function isFormat(value: unknown): value is SnapshotFormat {
  return value === "png" || value === "jpg";
}

function asFormat(value: unknown): SnapshotFormat | undefined {
  return isFormat(value) ? value : undefined;
}

function asQuality(value: unknown): number {
  const quality = asNumber(value);
  if (quality === undefined) return SNAPSHOT_DEFAULTS.jpgQuality;
  return Math.min(100, Math.max(1, quality));
}
