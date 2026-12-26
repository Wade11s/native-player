// The bridge to `player-core`'s `Diagnostics` module (P3.6, issue #30).
//
// Same shape as `settingsBridge.ts` / `snapshotBridge.ts`: the module is
// injected, every answer is a JSON envelope (`{"ok": true, …}` /
// `{"ok": false, "error": …}`), and this file turns an envelope into a typed
// value or an error. Nothing here reaches for the native module itself, so a
// plain test imports it with no native module loaded.
//
// Two rules the shell's own wiring must keep, and why they live here rather
// than in the dialog:
//
// - the **clipboard** and the **save panel** are ports. The dialog never calls
//   the system pasteboard or opens a panel directly, so a headless test can run
//   the whole screen with spies and the user's clipboard is never touched;
// - the **data directory** the probes see is the one the shell resolved
//   (`process.dataDir`), passed explicitly to every call — a probe never guesses
//   a path, and a test points it at a temporary directory.

import type {
  BundleSummary,
  CheckResult,
  CheckupPlan,
  DiagnosticsConstants,
  DiagnosticsProbePort,
  RowResult,
} from "./types";

/** One envelope's fields, as they arrive. */
interface Envelope {
  ok?: boolean;
  error?: string;
  [key: string]: unknown;
}

/** Parse an envelope, or throw the bridge's error. */
export function parseEnvelope(json: string): Envelope {
  let value: unknown;
  try {
    value = JSON.parse(json);
  } catch (error) {
    throw new Error(`the bridge answered something that is not JSON: ${String(error)}`);
  }
  if (value === null || typeof value !== "object") {
    throw new Error("the bridge answered no envelope");
  }
  return value as Envelope;
}

/** Parse an envelope that must be `ok` (a probe that loads nothing is still
 * `ok`; a failed envelope is a bridge failure, not a check result). */
export function expectEnvelope(json: string): Envelope {
  const envelope = parseEnvelope(json);
  if (envelope.ok !== true) {
    throw new Error(envelope.error ?? "the bridge answered no result");
  }
  return envelope;
}

/** A `CheckResult` from its wire form, or a thrown error naming the row. */
export function checkResultFrom(value: unknown, what: string): CheckResult {
  if (value === null || typeof value !== "object") {
    throw new Error(`${what}: the bridge answered no check result`);
  }
  const result = value as Partial<CheckResult>;
  if (
    result.status !== "passed" &&
    result.status !== "warning" &&
    result.status !== "failed" &&
    result.status !== "skipped"
  ) {
    throw new Error(`${what}: unknown status ${String(result.status)}`);
  }
  if (typeof result.summary !== "string") {
    throw new Error(`${what}: no summary`);
  }
  return {
    status: result.status,
    summary: result.summary,
    hint: typeof result.hint === "string" ? result.hint : "",
  };
}

/** A row's answer from its wire form (`null` stays `null`). */
export function rowResultFrom(value: unknown, what: string): RowResult {
  return value === null || value === undefined ? null : checkResultFrom(value, what);
}

/** The plan, from `Diagnostics.plan()`. */
export function planFrom(json: string): CheckupPlan {
  const envelope = expectEnvelope(json);
  const plan = envelope.plan as Partial<CheckupPlan> | undefined;
  if (plan === undefined || typeof plan.title !== "string" || !Array.isArray(plan.groups)) {
    throw new Error("the bridge answered no plan");
  }
  return {
    title: plan.title,
    intro: typeof plan.intro === "string" ? plan.intro : "",
    groups: plan.groups.map((group) => ({
      title: String(group.title),
      checks: (group.checks ?? []).map((check) => ({
        title: String(check.title),
        result: check.result ?? null,
      })),
    })),
  };
}

/** The constants, from `Diagnostics.constants()`. */
export function constantsFrom(json: string): DiagnosticsConstants {
  const envelope = expectEnvelope(json);
  const constants = envelope.constants as Partial<DiagnosticsConstants> | undefined;
  if (constants === undefined || typeof constants.reportTitle !== "string") {
    throw new Error("the bridge answered no constants");
  }
  const tags = constants.statusTags;
  if (tags === undefined) {
    throw new Error("the constants carry no status tags");
  }
  return constants as DiagnosticsConstants;
}

/** One probe's answer: the row's result and the raw facts beside it. */
export interface ProbeAnswer {
  result: CheckResult;
  data: unknown;
}

/** A probe that answers one row. */
export function probeAnswerFrom(json: string, what: string): ProbeAnswer {
  const envelope = expectEnvelope(json);
  return { result: checkResultFrom(envelope.result, what), data: envelope.data ?? null };
}

/** A storage probe's answer: four rows at once. */
export interface StorageAnswer {
  rows: { title: string; result: CheckResult }[];
  data: unknown;
}

/** `checkStorage`'s answer. */
export function storageAnswerFrom(json: string): StorageAnswer {
  const envelope = expectEnvelope(json);
  if (!Array.isArray(envelope.rows)) {
    throw new Error("the storage answer carries no rows");
  }
  return {
    rows: envelope.rows.map((row) => {
      const entry = row as { title?: unknown; result?: unknown };
      const title = typeof entry.title === "string" ? entry.title : "";
      return { title, result: checkResultFrom(entry.result, title) };
    }),
    data: envelope.data ?? null,
  };
}

/** The report, from `Diagnostics.report(rows)`. */
export interface ReportAnswer {
  text: string;
  summary: string;
  ran: number;
  rows: number;
}

/** `report`'s answer. */
export function reportAnswerFrom(json: string): ReportAnswer {
  const envelope = expectEnvelope(json);
  if (typeof envelope.text !== "string") {
    throw new Error("the bridge answered no report text");
  }
  const summary = (envelope.summary ?? {}) as {
    summary?: unknown;
    ran?: unknown;
    rows?: unknown;
  };
  return {
    text: envelope.text,
    summary: typeof summary.summary === "string" ? summary.summary : "",
    ran: typeof summary.ran === "number" ? summary.ran : 0,
    rows: typeof summary.rows === "number" ? summary.rows : 0,
  };
}

/** `defaultBundleFilename`'s answer. */
export function fileNameFrom(json: string): string {
  const envelope = expectEnvelope(json);
  if (typeof envelope.filename !== "string" || envelope.filename === "") {
    throw new Error("the bridge answered no file name");
  }
  return envelope.filename;
}

/** `exportSupportBundle`'s answer. */
export function bundleSummaryFrom(json: string): BundleSummary {
  const envelope = expectEnvelope(json);
  const summary = envelope.summary as Partial<BundleSummary> | undefined;
  if (summary === undefined || typeof summary.zipPath !== "string") {
    throw new Error("the bridge answered no bundle summary");
  }
  return {
    zipPath: summary.zipPath,
    entries: summary.entries ?? [],
    filesAdded: summary.filesAdded ?? 0,
    totalUncompressedBytes: summary.totalUncompressedBytes ?? 0,
    zipBytes: summary.zipBytes ?? 0,
    playlistIncluded: summary.playlistIncluded === true,
  };
}

/** The module's members, as the shells and tests hand them over (a real module
 * satisfies this; a fake is written against it). */
export type DiagnosticsModule = DiagnosticsProbePort;
