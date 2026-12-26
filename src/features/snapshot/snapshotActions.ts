// The snapshot actions and their shortcuts (P2.6, issue #21).
//
// The action registry (`src/runtime/actions.ts`) and its manifest are owned by
// P1.7 (issue #13), so this file does **not** edit them: it exports the
// descriptors the shell registers in its own menu/keymap wiring, and the
// binder that installs the default shortcut through an injected `keymap` port.
//
// Upstream (`params/actions.py:1470-1475` and `2758`) has:
//
// - `Take Screenshot`, key `Alt+S`, `func: ("active", "screenshot.take")`,
//   `show_if: "is_active_has_video"` — saves to a **file**;
// - `Take Screenshot [ALL]`, key `Shift+Alt+S`, quiet on failure.
//
// NSH spells those `"alt+s"` and `"shift+alt+s"` (`mod` is Command on macOS,
// `alt` is Option). Issue #21 adds the clipboard and folder actions, which
// upstream does not have (upstream's `SnapshotsManager` is a different
// feature: grid-state layout snapshots, not frames).

import { keymap } from "nsh";

import { SNAPSHOT_TEXT } from "./labels";
import type { SnapshotActionOptions } from "./snapshotController";

/** How an action is presented and what it runs. */
export interface SnapshotActionDescriptor {
  /** The action id the shell dispatches (`"snapshot.take"`). */
  id: string;
  /** The registry action name the shell adds (`"snapshot_to_file"`). */
  action: string;
  /** The menu title (upstream's words). */
  title: string;
  /** The NSH keystroke (`"alt+s"`), or `null` for a menu-only action. */
  defaultKey: string | null;
  /** Upstream's spelling of the same key, for parity tests. */
  upstreamKey: string | null;
  /** The `[ALL]` batch's quiet mode. */
  quiet: boolean;
  /** Whether it acts on the Active Cell. */
  activeCell: boolean;
}

/** Every snapshot action, keyed by its id suffix. */
export const SNAPSHOT_ACTIONS = {
  takeScreenshot: {
    id: "snapshot.take",
    action: "snapshot_to_file",
    title: "Take Screenshot",
    defaultKey: "alt+s",
    upstreamKey: "Alt+S",
    quiet: false,
    activeCell: true,
  },
  takeScreenshotAll: {
    id: "snapshot.takeAll",
    action: "snapshot_to_file_all",
    title: "Take Screenshot [ALL]",
    defaultKey: "shift+alt+s",
    upstreamKey: "Shift+Alt+S",
    quiet: true,
    activeCell: false,
  },
  copyFrameToClipboard: {
    id: "snapshot.copy",
    action: "snapshot_to_clipboard",
    title: "Copy Frame to Clipboard",
    defaultKey: "alt+shift+c",
    upstreamKey: null,
    quiet: false,
    activeCell: true,
  },
  openScreenshotsFolder: {
    id: "snapshot.openFolder",
    action: "open_screenshots_folder",
    title: "Open Screenshots Folder",
    defaultKey: null,
    upstreamKey: null,
    quiet: false,
    activeCell: false,
  },
} as const satisfies Record<string, SnapshotActionDescriptor>;

/** One of the snapshot action keys. */
export type SnapshotActionKey = keyof typeof SNAPSHOT_ACTIONS;

/** Every descriptor, in declaration order (the menu's order). */
export function snapshotActionList(): SnapshotActionDescriptor[] {
  return Object.values(SNAPSHOT_ACTIONS);
}

/** What the binder asks of `keymap.bind`: one keystroke, one handler. */
export interface SnapshotKeymapPort {
  /** Bind `keystroke` and answer the unbind function. */
  bind(keystroke: string, run: () => void): () => void;
}

/**
 * The production keymap port: `keymap.bind` with `when: "notEditing"`, so
 * typing "s" in a field never takes a screenshot. The returned unbind is the
 * platform's own.
 */
export function snapshotKeymapPort(): SnapshotKeymapPort {
  return {
    bind(keystroke, run) {
      return keymap.bind(keystroke, run, { when: "notEditing" });
    },
  };
}

/** What an action does when it runs (the shell's intents). */
export interface SnapshotIntentHandlers {
  /** The Active Cell's id (or `null` when none is active). */
  activeCell: () => string | null;
  /** Every cell with a video, for the `[ALL]` batch. */
  allCells: () => string[];
  takeToFile: (cellId: string, options?: SnapshotActionOptions) => void;
  takeToClipboard: (cellId: string, options?: SnapshotActionOptions) => void;
  takeAllToFile: (cellIds: string[]) => void;
  openScreenshotsFolder: () => void;
  /** A cell with a video must be active for the Active-Cell actions. */
  hasActiveVideo: () => boolean;
}

/**
 * Run one snapshot action against the shell's intents.
 *
 * The Active-Cell actions do nothing without an active cell that has a video
 * (upstream's `show_if: "is_active_has_video"`), which is exactly what the
 * menu's disabled state also says.
 */
export function runSnapshotAction(
  key: SnapshotActionKey,
  handlers: SnapshotIntentHandlers,
): void {
  const descriptor = SNAPSHOT_ACTIONS[key];

  switch (key) {
    case "openScreenshotsFolder":
      handlers.openScreenshotsFolder();
      return;
    case "takeScreenshotAll": {
      const cells = handlers.allCells();
      if (cells.length > 0) handlers.takeAllToFile(cells);
      return;
    }
    default: {
      if (!descriptor.activeCell || !handlers.hasActiveVideo()) return;
      const cellId = handlers.activeCell();
      if (cellId === null) return;
      if (key === "copyFrameToClipboard") {
        handlers.takeToClipboard(cellId);
      } else {
        handlers.takeToFile(cellId);
      }
    }
  }
}

/**
 * Bind every default shortcut, and answer the disposer that removes them.
 *
 * A keystroke the platform rejects is skipped with a console error rather than
 * silently rebound to something else (the same rule as the action keymap), and
 * the disposer is idempotent so a `cleanup()` and a `finally` can both call it.
 */
export function bindSnapshotShortcuts(
  port: SnapshotKeymapPort,
  run: (key: SnapshotActionKey) => void,
): () => void {
  const unbinds: (() => void)[] = [];

  for (const [key, descriptor] of Object.entries(SNAPSHOT_ACTIONS) as [
    SnapshotActionKey,
    SnapshotActionDescriptor,
  ][]) {
    if (descriptor.defaultKey === null) continue;
    try {
      unbinds.push(port.bind(descriptor.defaultKey, () => run(key)));
    } catch (error) {
      console.error(
        `keymap: ${descriptor.id} (${descriptor.defaultKey}) was not bound:`,
        error,
      );
    }
  }

  let bound = true;
  return () => {
    if (!bound) return;
    bound = false;
    for (const unbind of unbinds) unbind();
    unbinds.length = 0;
  };
}

/** The shortcut labels the menu shows (`"⌥S"` and friends). */
export function snapshotShortcutLabels(): Record<SnapshotActionKey, string | null> {
  const labels = {} as Record<SnapshotActionKey, string | null>;
  for (const [key, descriptor] of Object.entries(SNAPSHOT_ACTIONS) as [
    SnapshotActionKey,
    SnapshotActionDescriptor,
  ][]) {
    labels[key] =
      descriptor.defaultKey === null
        ? null
        : keymap.label(descriptor.defaultKey);
  }
  return labels;
}

/** The dismiss button's words, re-exported so the toast and a menu agree. */
export const SNAPSHOT_DISMISS_LABEL = SNAPSHOT_TEXT.dismiss;
