// The Checkup run (P3.6, issue #30): the rows, the progressive updates, the
// stale-run guard, the report, the clipboard and the support bundle.
//
// The controller is the one piece of state the screen has, and it keeps four
// things the issue asks for:
//
// 1. **progressive rows** — one probe per step, each answer written the moment
//    it arrives, so a slow self-check never hides an earlier result;
// 2. **a stale-run guard** — `run()` takes a generation number, and a result
//    from an older run is dropped instead of overwriting the newer one. Press
//    "Run Again" while a run is in flight and the second run owns the screen;
// 3. **the report** — Rust formats it (`report_text`, oracle-proven), so the
//    copy button, the support bundle and the list cannot disagree;
// 4. **ports, not the system** — the clipboard, the save panel and Finder are
//    injected. No test can touch the user's clipboard, open a panel or launch
//    `open`.
//
// Nothing here blocks: every probe that can take time is `await`ed, and the
// elapsed clock is a scheduler the shell (or a test) supplies.

import { signal, type Accessor } from "nsh";

import {
  bundleSummaryFrom,
  constantsFrom,
  fileNameFrom,
  planFrom,
  probeAnswerFrom,
  reportAnswerFrom,
  storageAnswerFrom,
} from "./diagnosticsBridge";
import type {
  BundleRequest,
  BundleState,
  CheckResult,
  CheckupPlan,
  CheckupRow,
  ClipboardPort,
  CopyOutcome,
  DiagnosticsConstants,
  DiagnosticsProbePort,
  DisplayInfo,
  FinderPort,
  FolderPort,
  LogSettingsPort,
  RowResult,
  SaveDialogPort,
  Scheduler,
} from "./types";

/** The rows the Checkup has, in run order. Kept beside the Rust plan (`plan()`
 * answers the same list); `checkupController.test.ts` proves the two agree. */
export const CHECKUP_ROW_TITLES = [
  "App and hardware",
  "Data directory",
  "libmpv library",
  "libmpv runtime",
  "Filters and effects",
  "Decode self-check",
  "VideoToolbox support",
  "Settings file",
  "Logs folder",
  "Screenshots folder",
  "Free disk space",
] as const;

/** How often the elapsed clock ticks while a run is in flight (upstream's
 * `TICK_MS`). */
export const TICK_MS = 500;

/** The settings key the debug toggle persists (`Kind::Bool`: `true` = debug).
 *
 * A dedicated boolean key (`Kind::Bool`), not a numeric log level: the Issue
 * wants an Info default where the upstream numeric default is Warning, and a
 * boolean is the toggle's own type. A new app key also keeps the settings
 * parity oracle (which compares every upstream default) untouched. */
export const DEBUG_LOGGING_SETTING_KEY = "player/debug_logging";

/** Whether a stored setting value means Debug: only boolean `true`.
 *
 * The key is a `Kind::Bool`, so a hostile or hand-edited `1`, `10`, `"true"`
 * or `"10"` must never turn debug on. */
export function isDebugFlag(value: unknown): boolean {
  return value === true;
}

/** A settings port backed by a map, used when the shell injects none: the
 * switch still works, and its `false` default is the Issue's Info default. */
function memoryLogSettings(initial: boolean = false): LogSettingsPort {
  const values = new Map<string, unknown>([[DEBUG_LOGGING_SETTING_KEY, initial]]);
  return {
    get: (key) => values.get(key),
    set: (key, value) => {
      values.set(key, value);
    },
  };
}

/** What the controller needs from the shell (and from a test's fakes). */
export interface CheckupControllerDeps {
  /** `player-core`'s `Diagnostics` module (or a fake of it). */
  diagnostics: DiagnosticsProbePort;
  /** The clipboard the report is copied to. */
  clipboard: ClipboardPort;
  /** The save panel the bundle's path comes from. */
  saveDialog: SaveDialogPort;
  /** Finder, for the reveal button. */
  finder: FinderPort;
  /** The file manager, for Open Logs Folder / Open Data Folder. */
  folder: FolderPort;
  /** `process.dataDir`: the directory every probe sees. */
  dataDir: string;
  /** The resolved screenshots directory (`screenshots/dir`, or the default). */
  screenshotsDir: string;
  /** Where the debug toggle is persisted (`player/debug_logging`, a boolean).
   * Optional: a caller that injects nothing gets a memory map starting at
   * `false` (Info), so a preview and an older test keep working unchanged. */
  logSettings?: LogSettingsPort;
  /** `nsh/desktop`'s `displays()` (or a fake's list). */
  displays: () => readonly DisplayInfo[];
  /** The open playlist, when one is: only read when the box is ticked. */
  playlistPath?: () => string | null;
  /** The open playlist's name inside the archive. */
  playlistName?: () => string | null;
  /** A timer source (the real one by default). */
  schedule?: Scheduler;
  /** The clock, in milliseconds (the real one by default). */
  now?: () => number;
}

/** The Checkup's state and actions. */
export interface CheckupController {
  /** The plan's title (`NativePlayer Checkup`). */
  title: Accessor<string>;
  /** The line above the list. */
  intro: Accessor<string>;
  /** The groups' headings, in order. */
  groupTitles: Accessor<string[]>;
  /** Every row, in run order. */
  rows: Accessor<CheckupRow[]>;
  /** A row's group heading, for the list's headers. */
  groupOf(title: string): string;
  /** Whether a run is in flight. */
  running: Accessor<boolean>;
  /** Seconds since the run started (ticks while running). */
  elapsedSeconds: Accessor<number>;
  /** The progress bar's text (`"%v/%m - m:ss"`, upstream's own format). */
  elapsedText: Accessor<string>;
  /** The run's one-line verdict (`All good`, `1 failed`, …), empty before a run. */
  summary: Accessor<string>;
  /** The playlist checkbox: off until the user ticks it. */
  includePlaylist: Accessor<boolean>;
  /** Tick or untick the playlist checkbox. */
  setIncludePlaylist(value: boolean): void;
  /** The debug-logging switch: restored from `player/debug_logging` on creation. */
  debugLogging: Accessor<boolean>;
  /** Turn debug logging on or off, persisting the boolean through the
   * settings port first and applying the level to the logger after. */
  setDebugLogging(enabled: boolean): Promise<void>;
  /** Why the last toggle could not be saved ("" when it could). */
  logToggleError: Accessor<string>;
  /** What the export is doing. */
  bundle: Accessor<BundleState>;
  /** The constants both sides share (privacy notice, label, tags). */
  constants: Accessor<DiagnosticsConstants | null>;
  /** Run every check (again, when one is already done or running). */
  run(): Promise<void>;
  /** The plain-text report of the rows as they are now. */
  reportText(): Promise<string>;
  /** Copy the report to the clipboard port. */
  copyReport(): Promise<CopyOutcome>;
  /** Open `${dataDir}/logs` through the folder port. */
  openLogsFolder(): Promise<void>;
  /** Open the data directory through the folder port. */
  openDataFolder(): Promise<void>;
  /** Save the bundle to the path the save panel answers. */
  exportBundle(): Promise<void>;
  /** Reveal the bundle that was just written. */
  revealBundle(): Promise<void>;
  /** Stop the elapsed timer (a component's cleanup). */
  dispose(): void;
}

/** The tags, as a fallback for a caller with no constants yet (they are
 * upstream's own strings and the report prints the same ones). */
const FALLBACK_TAGS = {
  passed: "[ ok ]",
  warning: "[warn]",
  failed: "[fail]",
  skipped: "[skip]",
  pending: "[ -- ]",
} as const;

/** A row's status tag, from the constants (the same strings the report prints). */
export function statusTag(row: CheckupRow, constants: DiagnosticsConstants | null): string {
  const tags = constants?.statusTags ?? FALLBACK_TAGS;
  if (row.result === null) return tags.pending;
  return tags[row.result.status];
}

/** The text under a row: its summary, `Checking…` while it runs, `Not run`
 * before it. */
export function rowSummaryText(row: CheckupRow, constants: DiagnosticsConstants | null): string {
  if (row.running) return "Checking…";
  if (row.result === null) return constants?.pendingSummary ?? "Not run";
  return row.result.summary;
}

/** How a row's text is toned: a failed row must be readable as a failure in
 * both themes (DESIGN.md's status rule). */
export function rowToneClass(row: CheckupRow): string {
  if (row.running) return "text-muted-foreground";
  switch (row.result?.status) {
    case "failed":
      return "text-destructive";
    case "warning":
      return "text-foreground";
    case "passed":
      return "text-muted-foreground";
    default:
      return "text-muted-foreground";
  }
}

/** The progress text, exactly as upstream's `_elapsed_text` spells it
 * (`%v/%m - m:ss`, Python's floor `divmod`). */
export function elapsedText(finished: number, total: number, seconds: number): string {
  const minutes = Math.floor(seconds / 60);
  const remainder = seconds - minutes * 60;
  return `${finished}/${total} - ${minutes}:${remainder.toString().padStart(2, "0")}`;
}

/** A step of the run: the rows it fills and the probe that fills them. */
interface Step {
  titles: readonly string[];
  run: () => Promise<{ title: string; result: CheckResult }[]>;
}

/** A thrown value as text. */
function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** The steps, in run order, from the ports. `onStorageData` receives the
 * storage probe's raw facts (the one answer the controller reuses: it carries
 * the resolved logs directory the "Open Logs Folder" button needs). */
function buildSteps(
  deps: CheckupControllerDeps,
  onStorageData: (data: unknown) => void,
): Step[] {
  const one = async (
    title: string,
    run: () => string | Promise<string>,
  ): Promise<{ title: string; result: CheckResult }[]> => {
    const answer = probeAnswerFrom(await run(), title);
    return [{ title, result: answer.result }];
  };

  return [
    {
      titles: ["App and hardware"],
      run: () =>
        one("App and hardware", () =>
          deps.diagnostics.checkAppInfo(JSON.stringify(deps.displays())),
        ),
    },
    {
      titles: ["Data directory"],
      run: () => one("Data directory", () => deps.diagnostics.checkDataDirectory(deps.dataDir)),
    },
    {
      titles: ["libmpv library"],
      run: () => one("libmpv library", () => deps.diagnostics.checkLibrary()),
    },
    {
      titles: ["libmpv runtime"],
      run: () => one("libmpv runtime", () => deps.diagnostics.checkRuntime()),
    },
    {
      titles: ["Filters and effects"],
      run: () => one("Filters and effects", () => deps.diagnostics.checkFilters()),
    },
    {
      titles: ["Decode self-check"],
      run: () => one("Decode self-check", () => deps.diagnostics.checkSelfCheck()),
    },
    {
      titles: ["VideoToolbox support"],
      run: () => one("VideoToolbox support", () => deps.diagnostics.checkVideoToolbox()),
    },
    {
      titles: ["Settings file", "Logs folder", "Screenshots folder", "Free disk space"],
      run: async () => {
        const answer = storageAnswerFrom(
          deps.diagnostics.checkStorage(deps.dataDir, deps.screenshotsDir),
        );
        onStorageData(answer.data);
        return answer.rows;
      },
    },
  ];
}

/** Build the controller (the shell mounts one per Checkup dialog). */
export function createCheckupController(deps: CheckupControllerDeps): CheckupController {
  let plan: CheckupPlan = { title: "NativePlayer Checkup", intro: "", groups: [] };
  let constants: DiagnosticsConstants | null = null;
  try {
    plan = planFrom(deps.diagnostics.plan());
    constants = constantsFrom(deps.diagnostics.constants());
  } catch {
    // A bridge that cannot answer the plan still lets the screen open with an
    // empty list and a working Run button: the failure shows per row.
  }

  const flat = plan.groups.flatMap((group) =>
    group.checks.map((check) => ({ title: check.title, result: check.result, running: false })),
  );
  const rowGroup = new Map<string, string>();
  for (const group of plan.groups) {
    for (const check of group.checks) rowGroup.set(check.title, group.title);
  }

  const rows = signal<CheckupRow[]>(flat);
  const running = signal(false);
  const elapsedSeconds = signal(0);
  const progressText = signal(elapsedText(0, flat.length, 0));
  const summary = signal("");
  const includePlaylist = signal(false);
  const bundle = signal<BundleState>({ kind: "idle" });
  const title = signal(plan.title);
  const intro = signal(plan.intro);
  const groupTitles = signal(plan.groups.map((group) => group.title));
  const constantsSignal = signal<DiagnosticsConstants | null>(constants);

  const now = deps.now ?? (() => Date.now());
  const schedule: Scheduler =
    deps.schedule ?? {
      schedule(run, ms) {
        const handle = setTimeout(run, ms);
        return () => clearTimeout(handle);
      },
    };

  // The debug toggle's persisted choice. Read synchronously so the first paint
  // shows the stored level, and applied to the live logger right away: the
  // dialog opening is the app's startup restore.
  const settings = deps.logSettings ?? memoryLogSettings();
  let restoredDebug = false;
  try {
    restoredDebug = isDebugFlag(settings.get(DEBUG_LOGGING_SETTING_KEY));
  } catch {
    // A settings port that cannot be read leaves Info (the install default).
  }
  const debugLogging = signal(restoredDebug);
  const logToggleError = signal("");
  try {
    void Promise.resolve(deps.diagnostics.setDebugLogging(restoredDebug)).catch(() => {
      // The logger keeps its install default; the switch still shows the truth.
    });
  } catch {
    // A synchronous bridge failure must not stop the dialog from opening.
  }

  /** The toggle's generation: a rapid second press owns the last word. */
  let toggleGeneration = 0;

  /** The run that owns the screen; an older run's answers are dropped. */
  let generation = 0;
  let cancelTimer: (() => void) | null = null;
  /** The logs directory the storage probe last answered (authoritative). */
  let logsDir = `${deps.dataDir}/logs`;

  const steps = buildSteps(deps, (data) => {
    const facts = data as { logsDir?: unknown } | null;
    if (facts !== null && typeof facts.logsDir === "string" && facts.logsDir !== "") {
      logsDir = facts.logsDir;
    }
  });

  const update = (titles: readonly string[], patch: (row: CheckupRow) => CheckupRow): void => {
    rows.set(rows().map((row) => (titles.includes(row.title) ? patch(row) : row)));
  };

  const answer = (title: string, result: RowResult): void => {
    update([title], (row) => ({ ...row, result, running: false }));
  };

  const rowsJson = (): string =>
    JSON.stringify(rows().map((row) => [row.title, row.result] as [string, RowResult]));

  const stopTimer = (): void => {
    if (cancelTimer !== null) {
      cancelTimer();
      cancelTimer = null;
    }
  };

  const startTimer = (runId: number, startedAt: number): void => {
    stopTimer();
    const tick = (): void => {
      if (runId !== generation) return;
      const seconds = Math.max(0, Math.floor((now() - startedAt) / 1000));
      elapsedSeconds.set(seconds);
      const finished = rows().filter((row) => row.result !== null).length;
      progressText.set(elapsedText(finished, rows().length, seconds));
      cancelTimer = schedule.schedule(tick, TICK_MS);
    };
    cancelTimer = schedule.schedule(tick, TICK_MS);
  };

  const run = async (): Promise<void> => {
    const runId = ++generation;
    const startedAt = now();
    running.set(true);
    summary.set("");
    elapsedSeconds.set(0);
    progressText.set(elapsedText(0, rows().length, 0));
    rows.set(
      rows().map((row) => ({ ...row, result: null, running: false })),
    );
    // A fresh run clears the bundle line: it described the previous report.
    if (bundle().kind !== "idle") bundle.set({ kind: "idle" });
    startTimer(runId, startedAt);

    const results = new Map<string, CheckResult>();

    for (const step of steps) {
      if (runId !== generation) return; // superseded: the newer run owns it
      update(step.titles, (row) => ({ ...row, running: true }));
      try {
        const answers = await step.run();
        if (runId !== generation) return;
        for (const entry of answers) {
          results.set(entry.title, entry.result);
          answer(entry.title, entry.result);
        }
        // A step that forgot a row leaves it pending, which the report reads
        // as "Not run"; the row is not silently invented.
      } catch (error) {
        if (runId !== generation) return;
        const reason = errorText(error);
        for (const title of step.titles) {
          const failure: CheckResult = {
            status: "failed",
            summary: `the probe did not answer: ${reason}`,
            hint: "",
          };
          results.set(title, failure);
          answer(title, failure);
        }
      }
      const finished = rows().filter((row) => row.result !== null).length;
      progressText.set(
        elapsedText(finished, rows().length, Math.floor((now() - startedAt) / 1000)),
      );
    }

    if (runId !== generation) return;
    stopTimer();
    running.set(false);
    elapsedSeconds.set(Math.floor((now() - startedAt) / 1000));
    try {
      summary.set(reportAnswerFrom(deps.diagnostics.report(rowsJson())).summary);
    } catch (error) {
      summary.set(`the report could not be built: ${errorText(error)}`);
    }
  };

  const reportText = async (): Promise<string> => {
    return reportAnswerFrom(deps.diagnostics.report(rowsJson())).text;
  };

  const copyReport = async (): Promise<CopyOutcome> => {
    try {
      const text = await reportText();
      await deps.clipboard.writeText(text);
      return { ok: true, text };
    } catch (error) {
      return { ok: false, error: errorText(error) };
    }
  };

  const openFolder = async (path: string): Promise<void> => {
    try {
      await deps.folder.openFolder(path);
    } catch {
      // A folder that will not open is a notice, not a crash: the dialog's
      // buttons are not worth an error state of their own.
    }
  };

  const exportBundle = async (): Promise<void> => {
    let dest: string | null = null;
    try {
      const defaultName = fileNameFrom(deps.diagnostics.defaultBundleFilename());
      bundle.set({ kind: "saving" });
      dest = await deps.saveDialog.saveZipPath(defaultName);
      if (dest === null) {
        bundle.set({ kind: "cancelled" });
        return;
      }
      bundle.set({ kind: "exporting", path: dest });
      const request: BundleRequest = {
        destPath: dest,
        dataDir: deps.dataDir,
        reportText: await reportText(),
        includePlaylist: includePlaylist(),
        playlistPath: includePlaylist() ? (deps.playlistPath?.() ?? null) : null,
        playlistName: includePlaylist() ? (deps.playlistName?.() ?? null) : null,
      };
      const written = bundleSummaryFrom(
        await deps.diagnostics.exportSupportBundle(JSON.stringify(request)),
      );
      bundle.set({
        kind: "done",
        path: written.zipPath,
        filesAdded: written.filesAdded,
        zipBytes: written.zipBytes,
      });
    } catch (error) {
      bundle.set({ kind: "failed", path: dest, reason: errorText(error) });
    }
  };

  const revealBundle = async (): Promise<void> => {
    const state = bundle();
    if (state.kind !== "done") return;
    try {
      await deps.finder.revealInFinder(state.path);
    } catch {
      // The reveal is a courtesy; a Finder that will not answer changes nothing.
    }
  };

  /** Persist the debug choice (a boolean) through the settings port, then apply
   * it to the logger. */
  const setDebugLogging = async (enabled: boolean): Promise<void> => {
    const token = ++toggleGeneration;
    try {
      await Promise.resolve(settings.set(DEBUG_LOGGING_SETTING_KEY, enabled));
    } catch (error) {
      // Nothing was saved, so the switch keeps showing the saved value.
      if (token === toggleGeneration) {
        logToggleError.set(`The debug setting could not be saved: ${errorText(error)}`);
      }
      return;
    }
    if (token !== toggleGeneration) return;
    debugLogging.set(enabled);
    try {
      await Promise.resolve(deps.diagnostics.setDebugLogging(enabled));
      if (token === toggleGeneration) logToggleError.set("");
    } catch (error) {
      // Saved but not applied: say so; the next start applies it again.
      if (token === toggleGeneration) {
        logToggleError.set(`The debug level could not be applied: ${errorText(error)}`);
      }
    }
  };

  return {
    title: title,
    intro: intro,
    groupTitles: groupTitles,
    rows: rows,
    groupOf: (rowTitle) => rowGroup.get(rowTitle) ?? "",
    running: running,
    elapsedSeconds: elapsedSeconds,
    elapsedText: progressText,
    summary: summary,
    includePlaylist: includePlaylist,
    setIncludePlaylist: (value) => includePlaylist.set(value === true),
    debugLogging: debugLogging,
    setDebugLogging,
    logToggleError: logToggleError,
    bundle: bundle,
    constants: constantsSignal,
    run,
    reportText,
    copyReport,
    openLogsFolder: () => openFolder(logsDir),
    openDataFolder: () => openFolder(deps.dataDir),
    exportBundle,
    revealBundle,
    dispose: stopTimer,
  };
}
