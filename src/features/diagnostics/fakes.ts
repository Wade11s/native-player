// The Checkup tests' fakes (P3.6, issue #30).
//
// One fake `Diagnostics` module and three port spies. They exist so the tests
// (and the preview app the mounted tests open) run the **real** controller over
// fakes: no native module loads, no libmpv is probed, no clipboard is touched,
// no save panel opens and nothing is launched.
//
// The fake answers the module's own JSON envelopes, built from the same wire
// shape Rust produces (`{"ok": true, "result": …, "data": …}`), so the bridge's
// parsing is exercised rather than bypassed.

import { CHECKUP_ROW_TITLES, DEBUG_LOGGING_SETTING_KEY } from "./checkupController";
import type {
  BundleRequest,
  CheckResult,
  CheckupRow,
  ClipboardPort,
  DiagnosticsConstants,
  DiagnosticsProbePort,
  FinderPort,
  FolderPort,
  LogSettingsPort,
  SaveDialogPort,
} from "./types";

/** A result, with the shape the bridge expects. */
export function result(
  status: CheckResult["status"],
  summary: string,
  hint = "",
): CheckResult {
  return { status, summary, hint };
}

/** The row answers the fake gives, by title. */
export const DEFAULT_RESULTS: Record<string, CheckResult> = {
  "App and hardware": result("passed", "0.1.0 on macOS 26.3 Apple M2 (aarch64), NSH 0.12.0, 1 display at 2x"),
  "Data directory": result("passed", "/tmp/np-data (shell and store agree)"),
  "libmpv library": result(
    "passed",
    "/opt/homebrew/lib/libmpv.2.dylib (client API 2.6, resolved via Homebrew (Apple Silicon))",
  ),
  "libmpv runtime": result("passed", "mpv v0.42.0, FFmpeg 9.1, API 2.6, /opt/homebrew/lib/libmpv.2.dylib"),
  "Filters and effects": result("warning", "388 filters, 371 demuxers, with zimg, software frames are bgra", "sofalizer is missing."),
  "Decode self-check": result("passed", "picture and sound decoded (position 0.03s of 1.00s, 1 frames, 107 ms)"),
  "VideoToolbox support": result("passed", "H.264 true, HEVC true"),
  "Settings file": result("passed", "/tmp/np-data/settings.json (created)"),
  "Logs folder": result("passed", "/tmp/np-data/logs"),
  "Screenshots folder": result("passed", "/tmp/np-data/screenshots"),
  "Free disk space": result("passed", "40.0 GB free"),
};

/** The constants the fake answers (the real ones, as Rust sends them). */
export const FAKE_CONSTANTS: DiagnosticsConstants = {
  reportTitle: "NativePlayer Checkup",
  nshVersion: "0.12.0",
  privacyNotice:
    "Logs and settings may contain local file paths. The current playlist is only included when you tick the box.",
  includePlaylistLabel: "Include current playlist (contains local file paths)",
  bundlePrefix: "nativeplayer-diagnostics-",
  playlistEntry: "playlist.gpls",
  maxLogFiles: 3,
  logMaxBytes: 10 * 1024 * 1024,
  logKeepRotated: 3,
  logFileName: "nativeplayer.log",
  panicFileName: "panic.log",
  selfCheckTimeoutMs: 10_000,
  statusTags: {
    passed: "[ ok ]",
    warning: "[warn]",
    failed: "[fail]",
    skipped: "[skip]",
    pending: "[ -- ]",
  },
  pendingSummary: "Not run",
};

/** The plan the fake answers: the same titles and groups the real plan has. */
export const FAKE_PLAN = {
  title: "NativePlayer Checkup",
  intro:
    "Checks this machine, this playback engine and this data directory. Nothing leaves your Mac.",
  groups: [
    { title: "Environment", checks: ["App and hardware", "Data directory"].map(pending) },
    {
      title: "Playback",
      checks: [
        "libmpv library",
        "libmpv runtime",
        "Filters and effects",
        "Decode self-check",
        "VideoToolbox support",
      ].map(pending),
    },
    {
      title: "Storage",
      checks: ["Settings file", "Logs folder", "Screenshots folder", "Free disk space"].map(pending),
    },
  ],
};

function pending(title: string): { title: string; result: null } {
  return { title, result: null };
}

/** A promise a test resolves by hand, to hold one step mid-run. */
export interface Gate {
  promise: Promise<void>;
  open(): void;
}

/** A gate, closed until `open()`. */
export function gate(): Gate {
  let open = (): void => {};
  const promise = new Promise<void>((resolve) => {
    open = resolve;
  });
  return { promise, open };
}

/** What the fake module records, beside answering. */
export interface FakeRecords {
  calls: { method: string; args: unknown[] }[];
  requests: BundleRequest[];
  reportsAsked: string[];
  /** Every `setDebugLogging` call's argument, in order. */
  debugLogging: boolean[];
}

/** A fake module with optional gates per step and per-title overrides. */
export function fakeDiagnostics(options?: {
  results?: Partial<Record<string, CheckResult>>;
  /** A gate a step waits on before answering (the method's name). */
  gates?: Partial<Record<string, Gate>>;
  /** A step that throws instead of answering (the method's name). */
  failures?: Partial<Record<string, string>>;
  /** Fail the export with this reason. */
  exportFailure?: string;
  /** The export's summary, when it succeeds. */
  exportPath?: string;
  records?: FakeRecords;
}): { module: DiagnosticsProbePort; records: FakeRecords } {
  const records = options?.records ?? { calls: [], requests: [], reportsAsked: [], debugLogging: [] };
  const results = { ...DEFAULT_RESULTS, ...(options?.results ?? {}) };
  const gates = options?.gates ?? {};
  const failures = options?.failures ?? {};

  const note = (method: string, args: unknown[]): void => {
    records.calls.push({ method, args });
  };

  const ran = async (method: string): Promise<void> => {
    note(method, []);
    const held = gates[method];
    if (held !== undefined) await held.promise;
    const failure = failures[method];
    if (failure !== undefined) throw new Error(failure);
  };

  const row = (title: string): string =>
    JSON.stringify({ ok: true, result: results[title], data: null });

  const report = (rowsJson: string): string => {
    note("report", [rowsJson]);
    records.reportsAsked.push(rowsJson);
    const rows = JSON.parse(rowsJson) as [string, CheckResult | null][];
    const lines = ["NativePlayer Checkup - 2026-12-26 14:05", ""];
    for (const [title, value] of rows) {
      const tag =
        value === null ? FAKE_CONSTANTS.statusTags.pending : FAKE_CONSTANTS.statusTags[value.status];
      lines.push(`${tag} ${title}: ${value === null ? "Not run" : value.summary}`);
      if (value !== null && value.hint !== "") {
        for (const line of value.hint.split("\n")) lines.push(`    ${line}`.trimEnd());
      }
    }
    const counted = rows.filter((row) => row[1] !== null);
    const failed = counted.filter((row) => row[1]?.status === "failed").length;
    const warned = counted.filter((row) => row[1]?.status === "warning").length;
    const summary =
      failed > 0 && warned > 0
        ? `${failed} failed, ${warned} to look at`
        : failed > 0
          ? `${failed} failed`
          : warned > 0
            ? `Nothing failed, ${warned} to look at`
            : "All good";
    return JSON.stringify({
      ok: true,
      text: lines.join("\n"),
      summary: { rows: rows.length, ran: counted.length, summary },
      now: "2026-12-26 14:05",
    });
  };

  const module: DiagnosticsProbePort = {
    plan: () => {
      note("plan", []);
      return JSON.stringify({ ok: true, plan: FAKE_PLAN });
    },
    constants: () => {
      note("constants", []);
      return JSON.stringify({ ok: true, constants: FAKE_CONSTANTS });
    },
    checkAppInfo: (displaysJson) => {
      note("checkAppInfo", [displaysJson]);
      return row("App and hardware");
    },
    checkDataDirectory: (dataDir) => {
      note("checkDataDirectory", [dataDir]);
      return row("Data directory");
    },
    checkLibrary: () => {
      note("checkLibrary", []);
      return row("libmpv library");
    },
    checkRuntime: async () => {
      await ran("checkRuntime");
      return row("libmpv runtime");
    },
    checkFilters: async () => {
      await ran("checkFilters");
      return row("Filters and effects");
    },
    checkSelfCheck: async () => {
      await ran("checkSelfCheck");
      return row("Decode self-check");
    },
    checkVideoToolbox: () => {
      note("checkVideoToolbox", []);
      return row("VideoToolbox support");
    },
    checkStorage: (dataDir, screenshotsDir) => {
      note("checkStorage", [dataDir, screenshotsDir]);
      return JSON.stringify({
        ok: true,
        rows: ["Settings file", "Logs folder", "Screenshots folder", "Free disk space"].map(
          (title) => ({ title, result: results[title] }),
        ),
        data: {
          settingsFile: `${dataDir}/settings.json`,
          settingsExists: true,
          logsDir: `${dataDir}/logs`,
          logsDirExists: true,
          screenshotsDir,
          screenshotsDirExists: true,
          freeBytes: 42_949_672_960,
          freeBytesError: null,
        },
      });
    },
    report,
    defaultBundleFilename: () => {
      note("defaultBundleFilename", []);
      return JSON.stringify({ ok: true, filename: "nativeplayer-diagnostics-20261226-013000.zip" });
    },
    setDebugLogging: (enabled) => {
      note("setDebugLogging", [enabled]);
      records.debugLogging.push(enabled);
      return JSON.stringify({ ok: true, level: enabled ? "debug" : "info" });
    },
    exportSupportBundle: async (requestJson) => {
      note("exportSupportBundle", [requestJson]);
      const request = JSON.parse(requestJson) as BundleRequest;
      records.requests.push(request);
      if (options?.exportFailure !== undefined) {
        return JSON.stringify({ ok: false, error: options.exportFailure });
      }
      const path = options?.exportPath ?? request.destPath;
      return JSON.stringify({
        ok: true,
        summary: {
          zipPath: path,
          entries: ["report.txt"],
          filesAdded: 1,
          totalUncompressedBytes: 128,
          zipBytes: 96,
          playlistIncluded: request.includePlaylist,
        },
      });
    },
  };

  return { module, records };
}

/** A settings spy for the debug toggle (`player/debug_logging`, a boolean): a
 * memory map, so a test asserts the exact boolean the controller persisted
 * without touching a real `settings.json`. */
export function fakeLogSettings(initial?: Record<string, unknown>): {
  port: LogSettingsPort;
  values: Map<string, unknown>;
  writes: boolean[];
} {
  const values = new Map<string, unknown>(
    Object.entries(initial ?? { [DEBUG_LOGGING_SETTING_KEY]: false }),
  );
  const writes: boolean[] = [];
  return {
    values,
    writes,
    port: {
      get: (key: string) => values.get(key),
      set: (key: string, value: boolean) => {
        values.set(key, value);
        writes.push(value);
      },
    },
  };
}

/** A clipboard spy. */
export function fakeClipboard(): ClipboardPort & { written: string[] } {
  const written: string[] = [];
  return {
    written,
    writeText: (text: string) => {
      written.push(text);
    },
  };
}

/** A save panel fake: answers the next queued path (or `null` for Cancel). */
export function fakeSaveDialog(
  answer: string | null,
): SaveDialogPort & { asked: string[] } {
  const asked: string[] = [];
  return {
    asked,
    saveZipPath: async (defaultName: string) => {
      asked.push(defaultName);
      return answer;
    },
  };
}

/** A Finder spy. */
export function fakeFinder(): FinderPort & { revealed: string[] } {
  const revealed: string[] = [];
  return {
    revealed,
    revealInFinder: (path: string) => {
      revealed.push(path);
    },
  };
}

/** A file-manager spy. */
export function fakeFolder(): FolderPort & { opened: string[] } {
  const opened: string[] = [];
  return {
    opened,
    openFolder: (path: string) => {
      opened.push(path);
    },
  };
}

/** A scheduler a test fires by hand. */
export function fakeScheduler(): {
  scheduler: { schedule: (run: () => void, ms: number) => () => void };
  fireAll(): void;
  size(): number;
} {
  const pending = new Map<number, () => void>();
  let next = 1;
  return {
    scheduler: {
      schedule(run) {
        const id = next;
        next += 1;
        pending.set(id, run);
        return () => {
          pending.delete(id);
        };
      },
    },
    fireAll() {
      const runs = [...pending.values()];
      pending.clear();
      for (const run of runs) run();
    },
    size() {
      return pending.size;
    },
  };
}

/** A display list, as `nsh/desktop` would report one. */
export const FAKE_DISPLAYS = [{ name: "Built-in Retina Display", scaleFactor: 2 }];

/** The rows a controller has after a run, for assertions. */
export function rowsByTitle(rows: readonly CheckupRow[]): Record<string, CheckupRow> {
  const map: Record<string, CheckupRow> = {};
  for (const row of rows) map[row.title] = row;
  return map;
}

/** The titles the fake plan answers, in order (the same list the Rust plan has). */
export function fakePlanTitles(): string[] {
  return FAKE_PLAN.groups.flatMap((group) => group.checks.map((check) => check.title));
}

/** The row titles the controller promises to fill. */
export function expectedTitles(): readonly string[] {
  return CHECKUP_ROW_TITLES;
}
