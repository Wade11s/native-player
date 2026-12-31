// The intake store (P1.3, issue #9): the one place TSX calls `player-core`'s
// `Library` and `Panel` for local media.
//
// Division of work, deliberately: **Rust decides, TSX presents**. The folder
// scan, the natural sort, the placement plan (`AddMode`, drop action, folder
// lists, streaming-URL refusal) and the end-of-file list rules all live in
// the Rust `Library` module, tested exhaustively there against upstream's
// oracle. This store only:
//
// 1. asks for a scan or a plan and keeps the answer in a signal,
// 2. maps the plan's notices to what the panel shows,
// 3. calls the native panels for paths — never for file bytes (SPEC §10.4).
//
// The store is self-contained on purpose: it is not mounted by the bootstrap
// shell in this issue, so adding it cannot disturb `App.tsx` or
// `src/runtime/engineStore.ts`. The shell mounts `IntakePanel` (or uses the
// actions from its own menus) in the phase that wires the grid.
//
// Signals: one `intakeState` signal holds everything the panel reads, so a
// binding that reads `intakeState()` re-runs on its own after an await.
import { signal } from "nsh";
import { Library, Panel } from "player-core";

/** One file a scan found (the `ScannedFile` JSON). */
export interface ScannedFile {
  path: string;
  name: string;
  title: string;
  /** `video`, `audio` or `picture`. */
  kind: string;
}

/** What `Library.scanFolder` answers (`ScanSummary` JSON). */
export interface ScanSummary {
  root: string;
  isRecursive: boolean;
  files: ScannedFile[];
  count: number;
  isTruncated: boolean;
  notice: string | null;
}

/** One cell's worth of placement (`PlannedItem` JSON). */
export interface PlannedItem {
  cellId: string | null;
  replacesTarget: boolean;
  uri: string;
  title: string;
  kind: string;
  isList: boolean;
  listIndex: number;
  groupIndex: number;
}

/** A notice the shell shows (`IntakeNotice` JSON). */
export interface IntakeNotice {
  severity: string;
  code: string;
  message: string;
  rejected?: string[];
}

/** What the intake could not use (`SkippedPath` JSON). */
export interface SkippedPath {
  path: string;
  reason: string;
}

/** What `Library.intakePaths` answers (`IntakePlan` JSON). */
export interface IntakePlan {
  placements: PlannedItem[];
  intent: "apply" | "ask";
  options: string[];
  skipped: SkippedPath[];
  notices: IntakeNotice[];
  isEmpty: boolean;
}

/** How the intake was asked for, matching `Library.intakePaths`'s options. */
export interface IntakeOptions {
  targetCellId?: string | null;
  mode?: "cell_each" | "one_cell" | "cell_per_file" | "ask";
  dropAction?: "insert" | "replace";
  openAsSeparateCells?: boolean;
  startIndex?: number;
}

/** What the panel shows. */
export interface IntakeState {
  /** Where the store is: `idle`, `scanning`, `planning`, `ready` or `failed`. */
  status: "idle" | "scanning" | "planning" | "ready" | "failed";
  /** The last plan, when one was made. */
  plan: IntakePlan | null;
  /** The last scan, when one was made. */
  scan: ScanSummary | null;
  /** A one-line explanation for a failure (never a modal). */
  error: string | null;
}

const idle: IntakeState = { status: "idle", plan: null, scan: null, error: null };

/** Everything the intake panel reads. Read it in a binding, not in a body. */
export const intakeState = signal<IntakeState>(idle);

// One request counter for both channels. `scanFolder` and `intake` write the
// same `status`/`plan`/`scan`/`error` state, so a scan that is still running
// when a newer intake finishes must not land after it (and the other way
// round): whichever call started last is the only one whose answer is kept.
let latestRequest = 0;

/** Start a request and take the number that owns the state from now on. */
function beginRequest(): number {
  latestRequest += 1;
  return latestRequest;
}

/** Whether this request is still the newest one (a later call started since). */
function isLatest(request: number): boolean {
  return request === latestRequest;
}

/** Replace the whole state (a signal write makes the bindings re-run). */
function setState(next: IntakeState): void {
  // A new plan (or scan) brings its notices back, dismissed or not.
  intakeNoticesDismissed.set(false);
  intakeState.set(next);
}

/** How many cells a plan fills, for the panel's summary line. */
export function cellCount(plan: IntakePlan): number {
  return plan.placements.length;
}

/** The notices a plan carries, once the user has not dismissed them. */
export const intakeNoticesDismissed = signal(false);

/** Hide the last plan's notices (the panel's "Dismiss"). */
export function dismissNotices(): void {
  intakeNoticesDismissed.set(true);
}

/** The streaming-URL notice of a plan, when it has one. */
export function streamingNotice(plan: IntakePlan): IntakeNotice | undefined {
  return plan.notices.find((notice) => notice.code === "streaming-unsupported");
}

/** Normalize Rust `snake_case` `ScanSummary` JSON (accepting camelCase fakes too). */
export function normalizeScanSummary(raw: Record<string, unknown>): ScanSummary {
  return {
    root: typeof raw.root === "string" ? raw.root : "",
    isRecursive: Boolean(raw.is_recursive ?? raw.isRecursive ?? false),
    files: Array.isArray(raw.files) ? (raw.files as ScannedFile[]) : [],
    count: typeof raw.count === "number" ? raw.count : 0,
    isTruncated: Boolean(raw.is_truncated ?? raw.isTruncated ?? false),
    notice: typeof raw.notice === "string" ? raw.notice : null,
  };
}

/** Normalize Rust `snake_case` `IntakePlan` JSON (accepting camelCase fakes too). */
export function normalizeIntakePlan(raw: Record<string, unknown>): IntakePlan {
  const placements = Array.isArray(raw.placements)
    ? raw.placements.map((entry) => {
        const item = (entry ?? {}) as Record<string, unknown>;
        return {
          cellId:
            typeof item.cell_id === "string"
              ? item.cell_id
              : typeof item.cellId === "string"
                ? item.cellId
                : null,
          replacesTarget: Boolean(item.replaces_target ?? item.replacesTarget ?? false),
          uri: typeof item.uri === "string" ? item.uri : "",
          title: typeof item.title === "string" ? item.title : "",
          kind: typeof item.kind === "string" ? item.kind : "",
          isList: Boolean(item.is_list ?? item.isList ?? false),
          listIndex: Number(item.list_index ?? item.listIndex ?? 0),
          groupIndex: Number(item.group_index ?? item.groupIndex ?? 0),
        } satisfies PlannedItem;
      })
    : [];
  const intent = raw.intent === "ask" ? "ask" : "apply";
  return {
    placements,
    intent,
    options: Array.isArray(raw.options) ? (raw.options as string[]) : [],
    skipped: Array.isArray(raw.skipped) ? (raw.skipped as SkippedPath[]) : [],
    notices: Array.isArray(raw.notices) ? (raw.notices as IntakeNotice[]) : [],
    isEmpty: Boolean(raw.is_empty ?? raw.isEmpty ?? placements.length === 0),
  };
}

/** Scan a folder for the files a cell steps through. */
export async function scanFolder(root: string, isRecursive: boolean): Promise<ScanSummary> {
  const request = beginRequest();
  setState({ ...intakeState(), status: "scanning", error: null, scan: null });

  try {
    const summary = normalizeScanSummary(
      JSON.parse(await Library.scanFolder(root, isRecursive, null, null)) as Record<string, unknown>,
    );

    // A slower scan that a newer request overtook keeps its answer for its
    // own caller, but must not overwrite the newest state.
    if (isLatest(request)) {
      setState({
        status: "ready",
        plan: intakeState().plan,
        scan: summary,
        error: summary.notice,
      });
    }
    return summary;
  } catch (error) {
    if (isLatest(request)) {
      setState({ status: "failed", plan: null, scan: null, error: String(error) });
    }
    throw error;
  }
}

/** Plan what happens to these paths, and keep the plan for the panel. */
export async function intake(
  paths: string[],
  options: IntakeOptions = {},
): Promise<IntakePlan> {
  const request = beginRequest();
  setState({ ...intakeState(), status: "planning", error: null });

  try {
    const plan = normalizeIntakePlan(
      JSON.parse(await Library.intakePaths(paths, JSON.stringify(options))) as Record<
        string,
        unknown
      >,
    );

    if (isLatest(request)) {
      setState({ status: "ready", plan, scan: intakeState().scan, error: null });
    }
    return plan;
  } catch (error) {
    if (isLatest(request)) {
      setState({ status: "failed", plan: null, scan: null, error: String(error) });
    }
    throw error;
  }
}

/** Ask for files in the native panel, then plan them. */
export async function addFiles(): Promise<IntakePlan | null> {
  const paths = await Panel.pickVideos(true, null);
  return paths.length > 0 ? intake(paths) : null;
}

/** Ask for a folder in the native panel, then plan it (it plays as a list). */
export async function addFolder(): Promise<IntakePlan | null> {
  const paths = await Panel.pickFolder(null);
  return paths.length > 0 ? intake(paths) : null;
}

/**
 * Plan a drop from outside the app. `targetCellId` is the cell it landed on
 * (or the active one); `replace` is the user's modifier-selected drop action.
 */
export async function intakeDrop(
  paths: string[],
  targetCellId: string | null,
  dropAction: "insert" | "replace",
): Promise<IntakePlan> {
  return intake(paths, { targetCellId, dropAction });
}

/** Forget the last plan and scan (the panel's "Clear"). */
export function clearIntake(): void {
  // A request still running is older than the clear: its answer must not
  // bring the cleared state back either.
  beginRequest();
  setState(idle);
}

/** Run list effects through the player (the end-of-file path of a cell). */
export async function runEffects(effects: unknown[]): Promise<void> {
  try {
    await Library.applyEffects(JSON.stringify(effects));
  } catch (error) {
    setState({ ...intakeState(), status: "failed", error: String(error) });
  }
}

/** What a file is by its name alone, as the module classifies it. */
export function mediaKind(name: string): string {
  return Library.mediaKind(name);
}
