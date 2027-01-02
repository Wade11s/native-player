// Native file drag-and-drop onto the root window's canvas (issue #85, ADR 0033).
//
// One OS drag has three moments and NSH hands them to **one** drop destination:
// `onFileDragEnter`, `onFileDragLeave` and `onFileDrop`. `nsh-platform-macos`'s
// `file_drop_target` walks up from the innermost view under the pointer to the
// nearest view listening to `onFileDrop` (stopping at a modal root), and
// `set_target` emits `FileDragEnter` on target enter and `FileDragLeave` on
// target change or clear — so all three handlers are mounted together on
// `AppShell`'s `playback-canvas` wrapper, never split across nested views.
//
// This module is the pure half: no `player-core` import, no native module, no
// DOM. Payload decoding (`uris` are local `file:` URLs, `links` are the
// dropped web links), the drop target's cell, the overlay's visual state
// machine and the human outcome sentence are all plain functions plus one
// `signal`, so the whole thing runs in any VM.
//
// Placement rules are upstream GridPlayer's (`.cache/gridplayer-upstream`,
// `gridplayer/utils/files.py::get_playlist_path` and
// `player/managers/drag_n_drop.py::_drop_files`):
//
// - a dropped `.gpls` opens as a playlist and nothing else in the drop is
//   added (`_drop_files` returns after emitting `playlist_dropped`);
// - everything else goes to the Rust intake planner (`Library.intakePaths`),
//   which scans folders on blocking threads and refuses streaming links
//   without ever touching mpv.
//
// The one placement decision this file owns is which cell a drop names:
//
// - `insert` (upstream `playlist/drop_action_external` default) never names a
//   cell. The planner keeps a target cell for a **single** placement even for
//   `insert` (`ext/player-core/src/library/intake.rs::plan_groups`,
//   `keeps_target = target_cell_id.is_some() && (single || (position == 0 &&
//   replace))`), and `PlaybackController.applyIntakePlan` replaces any named
//   cell in place — so passing the hit cell with `insert` would overwrite the
//   video under the pointer instead of adding videos, which is not what an
//   insert drop means. `insert` therefore plans new cells.
// - `replace` names the cell under the pointer (or the active cell when the
//   drop landed on empty canvas), so the first placement really replaces it.

import { signal } from "nsh";

import { toLocalPath } from "./PlaybackBridge";

/** What a drop does: add cells (`insert`) or replace the target (`replace`). */
export type DropAction = "insert" | "replace";

/** What the overlay announces: videos/folders, or a `.gpls` document. */
export type CanvasDropKind = "add" | "playlist";

/** `onFileDragEnter`'s payload (the fields this feature reads). */
export interface FileDragEnterPayload {
  /** Local `file:` URLs (never web links). */
  uris: readonly string[];
  /** The `http:`/`https:` links dropped (a link dragged out of a browser). */
  links: readonly string[];
}

/** Modifier keys reported by NSH 0.12.0's `onFileDragOver` and `onFileDrop`. */
export interface FileDropModifiers {
  shift?: boolean;
  control?: boolean;
  alt?: boolean;
  platform?: boolean;
}

/** `onFileDragOver`'s payload (the fields this feature reads). */
export interface FileDragOverPayload {
  /** Modifier keys held as the drag moves or keys toggle over the canvas. */
  modifiers?: FileDropModifiers;
  /** Where the drag is, in the window's coordinates (macOS). */
  pagePosition?: { x: number; y: number };
}

/** `onFileDrop`'s payload (the fields this feature reads). */
export interface FileDropPayload extends FileDragEnterPayload {
  /** Where the drop landed, in the window's coordinates (macOS). */
  pagePosition?: { x: number; y: number };
  /** Modifier keys held when the drop was released (NSH 0.12.0+). */
  modifiers?: FileDropModifiers;
}

/** What the drop overlay shows. */
export interface CanvasDropVisual {
  /** Whether a drag is over the canvas (the overlay is mounted then). */
  active: boolean;
  /** How many things the drag offers (local paths + web links). */
  count: number;
  /** What letting go would do, from `playlist/drop_action_external`. */
  dropAction: DropAction;
  /** Whether the drag offers a playlist and would open it. */
  kind: CanvasDropKind;
}

/** The idle state: nothing dragged over the canvas. */
export const IDLE_DROP_VISUAL: CanvasDropVisual = {
  active: false,
  count: 0,
  dropAction: "insert",
  kind: "add",
};

/**
 * How long a leave waits before it clears the overlay, in milliseconds.
 *
 * A real drag leaving a child and entering the canvas again (or a platform
 * that emits `DragLeave` before the next `DragEnter`) must not flicker the
 * scrim; a genuine leave still clears it. `handleDrop` and `dispose` clear
 * the state synchronously, so a drop never waits for this timer.
 */
export const DROP_LEAVE_GRACE_MS = 60;

/** The stored setting's value as a drop action (`insert` unless `replace`). */
export function resolveDropAction(value: unknown): DropAction {
  return value === "replace" ? "replace" : "insert";
}

/** Invert a drop action (`insert` ↔ `replace`) while the drop-switch key is held. */
export function flipDropAction(action: DropAction): DropAction {
  return action === "replace" ? "insert" : "replace";
}

/**
 * Whether any configured `gesture:drop_switch` hold key matches the modifiers
 * currently held during a file drag (`"Hold Shift"`, `"Hold Alt"`, `"Hold Ctrl"`).
 *
 * Follows this app's Qt/GridPlayer macOS modifier mapping (`shortcutRecorder.ts`):
 * `"Hold Ctrl"` maps to Command (`modifiers.platform`), while physical Control
 * (`modifiers.control`, Qt `Meta`) is excluded from `HOLD_KEYS`.
 */
export function isDropSwitchModifierHeld(
  holdKeys: readonly string[],
  modifiers: FileDropModifiers | undefined,
): boolean {
  if (modifiers === undefined || holdKeys.length === 0) return false;
  for (const key of holdKeys) {
    if (key === "Hold Shift" && modifiers.shift === true) return true;
    if (key === "Hold Alt" && modifiers.alt === true) return true;
    if (key === "Hold Ctrl" && modifiers.platform === true) return true;
  }
  return false;
}

/**
 * The local filesystem paths a drag offers: `file:` URLs decoded (spaces,
 * `#`, non-ASCII), plain paths kept as they came, web links dropped.
 *
 * `toLocalPath` is the canvas's own URI rule (`PlaybackBridge.ts`), so a drop
 * decodes exactly as a `.gpls` entry or an intake placement does.
 */
export function extractLocalPaths(uris: readonly string[]): string[] {
  const paths: string[] = [];
  for (const uri of uris) {
    const path = toLocalPath(uri);
    if (path !== null && path !== "") paths.push(path);
  }
  return paths;
}

/**
 * The dropped playlist, if the drag offers one: the first `.gpls` path
 * (upstream `get_playlist_path`, case-insensitive). Loading it is the
 * playlist port's job, including a missing file's error notice.
 */
export function findDroppedPlaylistPath(localPaths: readonly string[]): string | null {
  for (const path of localPaths) {
    if (path.toLowerCase().endsWith(".gpls")) return path;
  }
  return null;
}

/** One cell of `PlaybackController.view().grid` (the fields hit-testing reads). */
interface GridCellLike {
  videoId?: unknown;
  rect?: unknown;
  zIndex?: unknown;
}

/** One rectangle of `PlaybackController.view().grid`. */
interface RectLike {
  x: number;
  y: number;
  w: number;
  h: number;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function rectOf(value: unknown): RectLike | null {
  if (!isRecord(value)) return null;
  const { x, y, w, h } = value;
  if (
    typeof x !== "number" || !Number.isFinite(x)
    || typeof y !== "number" || !Number.isFinite(y)
    || typeof w !== "number" || !Number.isFinite(w)
    || typeof h !== "number" || !Number.isFinite(h)
  ) {
    return null;
  }
  return { x, y, w, h };
}

/**
 * The canvas cell under a point (points from the canvas's top-left corner),
 * `null` for empty canvas or nothing laid out.
 *
 * Bounds are half-open (`x >= left && x < right`), so a point on a shared
 * edge belongs to exactly one cell; the highest `zIndex` wins where a Single
 * Mode cell covers the strip. `grid.cells[].videoId` is the canvas cell id
 * (`c1`…) — the same id `PlaybackCanvas` matches against `cellId`.
 */
export function cellIdAtCanvasPoint(grid: unknown, x: number, y: number): string | null {
  if (!isRecord(grid)) return null;
  const cells = grid["cells"];
  if (!Array.isArray(cells)) return null;

  let best: { id: string; z: number } | null = null;
  for (const raw of cells as GridCellLike[]) {
    if (!isRecord(raw)) continue;
    const id = typeof raw.videoId === "string" && raw.videoId !== "" ? raw.videoId : null;
    const rect = rectOf(raw.rect);
    if (id === null || rect === null) continue;
    if (x < rect.x || x >= rect.x + rect.w) continue;
    if (y < rect.y || y >= rect.y + rect.h) continue;
    const z = typeof raw.zIndex === "number" && Number.isFinite(raw.zIndex) ? raw.zIndex : 0;
    if (best === null || z >= best.z) best = { id, z };
  }
  return best === null ? null : best.id;
}

/** The first human message a plan's notices carry, `null` for none. */
function firstNoticeMessage(notices: unknown): string | null {
  if (!Array.isArray(notices)) return null;
  for (const notice of notices) {
    if (isRecord(notice)) {
      const message = notice["message"];
      if (typeof message === "string" && message.trim() !== "") return message.trim();
    }
  }
  return null;
}

function countOf(value: unknown): number {
  return Array.isArray(value) ? value.length : 0;
}

/**
 * The one human sentence a drop's outcome becomes (the transport strip's
 * status line). Deterministic, so tests and screenshots can read it:
 *
 * - nothing came back (`null`): `Drop: cancelled`;
 * - placements: `Drop: added N item(s)`, plus the first notice in parentheses
 *   (a streaming link dropped beside real files still places the files);
 * - none: `Drop: nothing added — <first notice>` (the Rust
 *   `streaming-unsupported` sentence), else `Drop: nothing to add`.
 */
export function summarizeDropPlan(plan: unknown): string {
  if (plan === null || plan === undefined) return "Drop: cancelled";
  const placements = isRecord(plan) ? countOf(plan["placements"]) : 0;
  const notice = isRecord(plan) ? firstNoticeMessage(plan["notices"]) : null;

  if (placements === 0) {
    return notice === null ? "Drop: nothing to add" : `Drop: nothing added — ${notice}`;
  }
  const added = `Drop: added ${placements} item${placements === 1 ? "" : "s"}`;
  return notice === null ? added : `${added} (${notice})`;
}

/** Whether a string names a non-local URI (a web link the intake refuses). */
const URI_SCHEME = /^[a-zA-Z][a-zA-Z0-9+.-]*:\/\//;

/**
 * The plan an embedding `ShellDeps` without `intake.openDroppedPaths` gets:
 * the same placement shape the Rust planner writes, built from the local
 * paths alone. The canvas applies it through `applyIntakePlan`, so the files
 * still open — no native module, no panel, no stream.
 */
export function fallbackDropPlan(
  paths: readonly string[],
  options: { targetCellId: string | null; dropAction: DropAction },
): unknown {
  const placements = paths
    .filter((path) => !URI_SCHEME.test(path))
    .map((path, index) => {
      const parts = path.split("/");
      const replaces = options.dropAction === "replace" && index === 0
        && options.targetCellId !== null;
      return {
        cell_id: replaces ? options.targetCellId : null,
        replaces_target: replaces,
        uri: path,
        title: parts[parts.length - 1] ?? path,
        kind: "video",
        is_list: false,
        list_index: 0,
        group_index: index,
      };
    });
  return { placements, notices: [], skipped: [], is_empty: placements.length === 0 };
}

/** What the drop controller asks the shell for (every native call injected). */
export interface CanvasDropDeps {
  /** `playlist/drop_action_external` as it stands now (read at drop time). */
  getDropAction: () => DropAction;
  /** Whether the configured `gesture:drop_switch` modifier is held (NSH 0.12.0). */
  isDropSwitchHeld?: (modifiers: FileDropModifiers | undefined) => boolean;
  /** The canvas's active cell (`null` with nothing focused). */
  getActiveCellId: () => string | null;
  /** `PlaybackController.view().grid` (the laid-out rectangles). */
  getGrid: () => unknown;
  /** The `playback-canvas` wrapper's origin in the window's coordinates. */
  getCanvasOrigin: () => { x: number; y: number };
  /** Whether a cell id is one the canvas currently owns. */
  hasCell: (cellId: string) => boolean;
  /** Plan and place the dropped inputs (the shell's intake port). */
  dropPaths: (
    paths: string[],
    options: { targetCellId: string | null; dropAction: DropAction },
  ) => Promise<unknown>;
  /** Apply the plan the intake port answered (the canvas's own method). */
  applyPlan: (plan: unknown) => void;
  /** Open a dropped `.gpls` (the playlist session's own dirty guard). */
  openPlaylist: (path: string) => void;
  /** Show one human sentence in the transport strip. */
  notify: (text: string) => void;
  /** Record the intent for the shell's own probe line. */
  onIntent?: (intent: string) => void;
}

/** The canvas's native file-drop controller. */
export interface CanvasDropController {
  /** The overlay's state. Read it in a JSX binding (`drop.view()`). */
  view: () => CanvasDropVisual;
  /** `onFileDragEnter`: a drag is over the canvas. */
  handleDragEnter: (event: FileDragEnterPayload) => void;
  /** `onFileDragOver`: update the drop preview when modifier keys toggle mid-drag. */
  handleDragOver: (event: FileDragOverPayload) => void;
  /** `onFileDragLeave`: the drag left (clears after the grace period). */
  handleDragLeave: () => void;
  /** `onFileDrop`: open the playlist, or plan and place the dropped media. */
  handleDrop: (event: FileDropPayload) => Promise<string>;
  /** Release the pending leave timer and reset the overlay. Idempotent. */
  dispose: () => void;
}

/**
 * Create the canvas's drop controller: one overlay signal, one grace timer,
 * and the three handlers `AppShell` mounts on its `playback-canvas` wrapper.
 */
export function createCanvasDropController(deps: CanvasDropDeps): CanvasDropController {
  const state = signal<CanvasDropVisual>(IDLE_DROP_VISUAL);
  let leaveTimer: ReturnType<typeof setTimeout> | null = null;
  let disposed = false;

  function clearLeaveTimer(): void {
    if (leaveTimer === null) return;
    clearTimeout(leaveTimer);
    leaveTimer = null;
  }

  /** The cell a drop names, by the rules at the top of this file. */
  function targetCellIdFor(
    dropAction: DropAction,
    pagePosition: { x: number; y: number } | undefined,
  ): string | null {
    // `insert` adds cells (see the module comment): never names one.
    if (dropAction === "insert") return null;

    if (pagePosition !== undefined) {
      const origin = deps.getCanvasOrigin();
      const hit = cellIdAtCanvasPoint(
        deps.getGrid(),
        pagePosition.x - origin.x,
        pagePosition.y - origin.y,
      );
      if (hit !== null && deps.hasCell(hit)) return hit;
    }
    const active = deps.getActiveCellId();
    return active !== null && deps.hasCell(active) ? active : null;
  }

  async function handleDrop(event: FileDropPayload): Promise<string> {
    clearLeaveTimer();
    // Synchronous: the overlay is gone before the (async) plan resolves, and
    // the trailing `FileDragLeave` that follows a drop finds it already idle.
    state.set(IDLE_DROP_VISUAL);
    deps.onIntent?.("canvas:drop");

    const localPaths = extractLocalPaths(event.uris ?? []);
    if (localPaths.length > 0) {
      const playlist = findDroppedPlaylistPath(localPaths);
      if (playlist !== null) {
        // Upstream `_drop_files`: a playlist drop opens the playlist and
        // returns; the rest of the drop is not also added to cells. The
        // session's own notice speaks for the outcome (opened, or why not).
        deps.openPlaylist(playlist);
        return `playlist:${playlist}`;
      }
    }

    const inputs = [...localPaths, ...(event.links ?? [])];
    if (inputs.length === 0) {
      deps.notify("Drop: no local files or folders to add");
      return "empty";
    }

    // Read at drop time: a setting changed while the drag was up still counts,
    // and holding the configured `gesture:drop_switch` key flips the action.
    const baseAction = deps.getDropAction();
    const dropAction = deps.isDropSwitchHeld?.(event.modifiers)
      ? flipDropAction(baseAction)
      : baseAction;
    const targetCellId = targetCellIdFor(dropAction, event.pagePosition);
    try {
      const plan = await deps.dropPaths(inputs, { targetCellId, dropAction });
      if (disposed) return "disposed";
      deps.applyPlan(plan);
      const summary = summarizeDropPlan(plan);
      deps.notify(summary);
      return summary;
    } catch (error) {
      const text = `Drop failed: ${String(error)}`;
      deps.notify(text);
      return text;
    }
  }

  return {
    view: state,

    handleDragEnter(event) {
      if (disposed) return;
      clearLeaveTimer();
      const localPaths = extractLocalPaths(event.uris ?? []);
      const links = event.links ?? [];
      if (localPaths.length === 0 && links.length === 0) {
        state.set(IDLE_DROP_VISUAL);
        return;
      }
      const count = localPaths.length + links.length;
      state.set({
        active: true,
        count,
        dropAction: deps.getDropAction(),
        kind: findDroppedPlaylistPath(localPaths) !== null ? "playlist" : "add",
      });
    },

    handleDragOver(event) {
      if (disposed) return;
      clearLeaveTimer();
      const current = state();
      if (!current.active || current.kind === "playlist") return;
      const baseAction = deps.getDropAction();
      const nextAction = deps.isDropSwitchHeld?.(event.modifiers)
        ? flipDropAction(baseAction)
        : baseAction;
      if (nextAction !== current.dropAction) {
        state.set({ ...current, dropAction: nextAction });
      }
    },

    handleDragLeave() {
      if (disposed) return;
      clearLeaveTimer();
      leaveTimer = setTimeout(() => {
        leaveTimer = null;
        if (!disposed) state.set(IDLE_DROP_VISUAL);
      }, DROP_LEAVE_GRACE_MS);
    },

    handleDrop(event) {
      if (disposed) return Promise.resolve("disposed");
      return handleDrop(event);
    },

    dispose() {
      disposed = true;
      clearLeaveTimer();
      state.set(IDLE_DROP_VISUAL);
    },
  };
}
