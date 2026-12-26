// Where Move to Trash appears, and how it is disabled (P3.5, issue #29).
//
// Upstream has **one** `Delete File` action (`params/actions.py`): `title`,
// `icon: "trash"`, `func: "delete_active_file"`, `show_if:
// "is_active_deletable"` — and, verified against the pinned upstream source,
// **no `key`**: there is no default shortcut. This module keeps that fact
// (`defaultKey: null`) and lets a viewer bind one through `player/keymap`
// (P1.7's keymap), rather than inventing a shortcut that would collide with
// play/pause.
//
// The same predicate disables the File menu item, the context menu item and
// the shortcut, and — because a shortcut can be invoked with no menu shown —
// the dispatcher checks it again itself. On top of upstream's predicate this
// app adds one policy gate: a stored `permanent` mode disables the action (this
// app never deletes permanently), with the explanation the UI shows.
//
// The context menu puts the item **after a separator at the end**, well away
// from Play/Next, which is what "under safe separator distance from everyday
// actions" asks for.

/** The action's id (stable, never translated). */
export const DELETE_FILE_ACTION_ID = "file.moveToTrash";

/** The title this app shows, and the upstream title it stands for. */
export const DELETE_FILE_TITLE = "Move to Trash";
export const DELETE_FILE_UPSTREAM_TITLE = "Delete File";

/** The action, as the registry/descriptor list holds it. */
export interface DeleteFileAction {
  id: string;
  title: string;
  upstreamTitle: string;
  /** Upstream's `Delete File` has no default shortcut (verified in
   * `params/actions.py`); a viewer can bind one through the keymap. */
  defaultKey: null;
  /** The predicate `show_if` names. */
  showIf: "is_active_deletable";
  /** Keymappable like any other action. */
  keymappable: true;
}

/** The one delete action. */
export const DELETE_FILE_ACTION: DeleteFileAction = {
  id: DELETE_FILE_ACTION_ID,
  title: DELETE_FILE_TITLE,
  upstreamTitle: DELETE_FILE_UPSTREAM_TITLE,
  defaultKey: null,
  showIf: "is_active_deletable",
  keymappable: true,
};

/** What the action's two gates are told. */
export interface DeleteActionState {
  /** The production predicate's answer. */
  isDeletable: boolean;
  /** `player/delete_mode`. */
  deleteMode: "trash" | "permanent";
  /** A move is already in flight. */
  isDeleting: boolean;
}

/** Whether the action may run: the predicate **and** the policy, asked by
 * every surface. */
export function deleteActionEnabled(state: DeleteActionState): boolean {
  return state.isDeletable && state.deleteMode === "trash" && !state.isDeleting;
}

/** One entry of a built menu. */
export type MenuEntry =
  | { kind: "separator" }
  | { kind: "item"; id: string; title: string; enabled: boolean };

/** The File menu's delete section: a separator, then the one item. */
export function buildFileMenuDeleteSection(state: DeleteActionState): MenuEntry[] {
  return [
    { kind: "separator" },
    {
      kind: "item",
      id: DELETE_FILE_ACTION_ID,
      title: DELETE_FILE_TITLE,
      enabled: deleteActionEnabled(state),
    },
  ];
}

/** The everyday context-menu actions the delete item must stay away from. */
export const CONTEXT_MENU_EVERYDAY_ACTIONS = ["Play", "Pause", "Next", "Previous"] as const;

/** The context menu with the delete section appended: never adjacent to an
 * everyday action, separated by its own divider. */
export function buildContextMenuDeleteSection(
  everyday: readonly { id: string; title: string }[],
  state: DeleteActionState,
): MenuEntry[] {
  const entries: MenuEntry[] = everyday.map((action) => ({
    kind: "item",
    id: action.id,
    title: action.title,
    enabled: true,
  }));

  entries.push({ kind: "separator" });
  entries.push({
    kind: "item",
    id: DELETE_FILE_ACTION_ID,
    title: DELETE_FILE_TITLE,
    enabled: deleteActionEnabled(state),
  });

  return entries;
}

/** Where the separator before the delete item is (its index), and the item's. */
export function deleteSectionIndices(entries: readonly MenuEntry[]): {
  separator: number;
  item: number;
} {
  const item = entries.findIndex(
    (entry) => entry.kind === "item" && entry.id === DELETE_FILE_ACTION_ID,
  );

  return { separator: item - 1, item };
}

/**
 * Run the delete action from a shortcut or an action dispatch.
 *
 * The guard is **here**, not only in the menu: a keystroke reaches the handler
 * with no menu drawn, and a stale menu could have been built a moment ago.
 * Answers whether it ran.
 */
export function executeDeleteShortcut(state: DeleteActionState, run: () => void): boolean {
  if (!deleteActionEnabled(state)) {
    return false;
  }

  run();

  return true;
}
