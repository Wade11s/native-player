// The Checkup screen's types (P3.6, issue #30).
//
// The wire shapes mirror `player-core`'s `diagnostics` module exactly: the row
// labels, the status names, the tags and the report text all come from Rust, so
// the list, the copied report and the support bundle cannot disagree. Nothing
// here re-implements a rule Rust already owns (the oracle proves those); these
// types only describe what crosses the bridge and what the controller keeps.
//
// Every port is an interface, so a headless test runs the real controller over
// fakes: no native module, no clipboard, no save panel, no Finder.

/** How one check came out (`CheckStatus` in Rust, upstream's four values). */
export type CheckStatus = "passed" | "warning" | "failed" | "skipped";

/** One check's answer (`CheckResult`). */
export interface CheckResult {
  status: CheckStatus;
  summary: string;
  hint: string;
}

/** A row's answer, `null` for a check that never ran (upstream's `None`). */
export type RowResult = CheckResult | null;

/** The status tags both sides show: `[ ok ]`, `[warn]`, `[fail]`, `[skip]`,
 * `[ -- ]` for a row that has not run. */
export interface StatusTags {
  passed: string;
  warning: string;
  failed: string;
  skipped: string;
  pending: string;
}

/** The strings and numbers Rust and TSX must agree on (`Diagnostics.constants()`). */
export interface DiagnosticsConstants {
  reportTitle: string;
  nshVersion: string;
  privacyNotice: string;
  includePlaylistLabel: string;
  bundlePrefix: string;
  playlistEntry: string;
  maxLogFiles: number;
  logMaxBytes: number;
  logKeepRotated: number;
  logFileName: string;
  panicFileName: string;
  selfCheckTimeoutMs: number;
  statusTags: StatusTags;
  pendingSummary: string;
}

/** One row of the plan (`Check`). */
export interface PlanCheck {
  title: string;
  result: RowResult;
}

/** A group of rows under a heading (`CheckGroup`). */
export interface PlanGroup {
  title: string;
  checks: PlanCheck[];
}

/** The whole plan (`CheckupPlan`). */
export interface CheckupPlan {
  title: string;
  intro: string;
  groups: PlanGroup[];
}

/** A row as the dialog draws it. */
export interface CheckupRow {
  /** The report's row label: the plan's own title, unchanged. */
  title: string;
  /** What the check said, `null` until it runs. */
  result: RowResult;
  /** Whether the check is running right now (the row shows "Checking…"). */
  running: boolean;
}

/** A display as `nsh/desktop`'s `displays()` reports it. */
export interface DisplayInfo {
  name: string;
  scaleFactor: number;
}

/** What the support bundle export is doing. */
export type BundleState =
  | { kind: "idle" }
  | { kind: "saving" }
  | { kind: "exporting"; path: string }
  | { kind: "done"; path: string; filesAdded: number; zipBytes: number }
  | { kind: "cancelled" }
  | { kind: "failed"; path: string | null; reason: string };

/** What a clipboard copy did. */
export type CopyOutcome =
  | { ok: true; text: string }
  | { ok: false; error: string };

/** The native module's members the bridge calls (all JSON envelopes). */
export interface DiagnosticsProbePort {
  plan(): string;
  constants(): string;
  checkAppInfo(displaysJson: string): string;
  checkDataDirectory(dataDir: string): string;
  checkLibrary(): string;
  checkRuntime(): Promise<string>;
  checkFilters(): Promise<string>;
  checkSelfCheck(): Promise<string>;
  checkVideoToolbox(): string;
  checkStorage(dataDir: string, screenshotsDir: string): string;
  report(rowsJson: string): string;
  defaultBundleFilename(): string;
  /** Apply the debug level to the process logger (`10`/`20` live in settings). */
  setDebugLogging(enabled: boolean): string;
  exportSupportBundle(requestJson: string): Promise<string>;
}

/** Where the debug toggle's choice is persisted (`player/debug_logging`, boolean): the shell
 * backs this with the `SettingsStore` bridge handle, a test with a memory map.
 * `set` writes the file, so it may answer a promise; `get` is synchronous so the
 * controller's first paint already knows the stored level. */
export interface LogSettingsPort {
  get(key: string): unknown;
  set(key: string, value: boolean): Promise<void> | void;
}

/** Where a copied report goes: the shell backs this with the system clipboard,
 * a test with a spy. */
export interface ClipboardPort {
  writeText(text: string): Promise<void> | void;
}

/** Where the save panel comes from: the shell backs this with a native panel, a
 * test with a fake that answers a temp path (or `null` for Cancel). */
export interface SaveDialogPort {
  saveZipPath(defaultName: string): Promise<string | null>;
}

/** How a finished bundle is revealed: the shell backs this with Finder, a test
 * with a spy that records the path. */
export interface FinderPort {
  revealInFinder(path: string): Promise<void> | void;
}

/** Opening a folder in the file manager: same rule as `FinderPort`. */
export interface FolderPort {
  openFolder(path: string): Promise<void> | void;
}

/** A timer source the controller can be given in a test. */
export interface Scheduler {
  schedule(run: () => void, ms: number): () => void;
}

/** One export's request, as `exportSupportBundle` takes it. */
export interface BundleRequest {
  destPath: string;
  dataDir: string;
  reportText: string;
  includePlaylist: boolean;
  playlistPath?: string | null;
  playlistName?: string | null;
}

/** A bundle's summary (the answer that becomes the success line). */
export interface BundleSummary {
  zipPath: string;
  entries: string[];
  filesAdded: number;
  totalUncompressedBytes: number;
  zipBytes: number;
  playlistIncluded: boolean;
}
