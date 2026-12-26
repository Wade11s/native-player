// Safe Move to Trash from the UI (P3.5, issue #29).
//
// The shell's half of `delete_policy::execute_trash_flow`: a confirmation in
// the app's own alert, the session released **before** the move, the file
// moved by the Rust bridge's `MediaLists.move_to_trash` (macOS's Trash, never
// a permanent delete), the cell going on per upstream's rule, and a
// non-blocking notice for the two cases that do nothing.
//
// The order is the point of two safety rules and is asserted in the tests:
//
// - the cell lets go of its player **before** the OS moves the file (a decoder
//   reading a file as it moves is what upstream's release-first exists for);
// - a failure **reloads** the released cell and never falls back to a
//   permanent delete, and a stored `permanent` mode is refused outright with
//   the explanation below.
//
// The file's bookmarks are never touched: putting the file back from the Trash
// restores its marks. `bookmarks.removeFile` exists on the ports only so a test
// can prove it is never called.

import {
  type AlertDialogOutcome,
  type AlertDialogRequest,
} from "../../ui";

/** The two values `player/delete_mode` has (there is no "disabled"). */
export type DeleteModeValue = "trash" | "permanent";

/** What the app says when the stored mode is `permanent`. */
export const PERMANENT_BLOCKED_NOTICE =
  "Permanent deletion is disabled in NativePlayer. Set delete mode to Trash to move files to the macOS Trash.";

/** The confirm button's label, and the dialog's title. */
export const MOVE_TO_TRASH_LABEL = "Move to Trash";

/** The cancel action's label. */
export const TRASH_CANCEL_LABEL = "Cancel";

/** The dialog's exact wording: the file's own name, and that it is reversible. */
export function trashConfirmRequest(fileName: string): AlertDialogRequest {
  return {
    title: MOVE_TO_TRASH_LABEL,
    description: `Move "${fileName}" to the Trash? It can be put back from the Trash.`,
    confirm: MOVE_TO_TRASH_LABEL,
    confirmId: "confirm",
    destructive: true,
    cancel: TRASH_CANCEL_LABEL,
    cancelId: "cancel",
  };
}

/** What a move to the Trash did. */
export interface TrashOutcome {
  /** The policy allowed a move and the viewer confirmed it. */
  attempted: boolean;
  /** The file is in the Trash. */
  trashed: boolean;
  /** What to say when it did not happen (`permanent` blocked, or a failure). */
  notice: string | null;
  /** The cells were released before the move was asked for. */
  releasedFirst: boolean;
  /** How many bookmark entries were touched — always `0`. */
  bookmarkCalls: number;
}

/** What the move needs, all injected (no engine, panel or store in a test). */
export interface MoveToTrashDeps {
  /** The active cell's file. */
  path: string;
  /** Its name, as the dialog says it. */
  fileName: string;
  /** The production predicate's answer (`is_active_deletable`). */
  isDeletable: boolean;
  /** `player/delete_mode`. */
  deleteMode: DeleteModeValue;
  /** `player/ask_before_delete`. */
  askBeforeDelete: boolean;
  /** Ask in the app's alert; answers whether the viewer confirmed. */
  confirm: (request: AlertDialogRequest) => Promise<AlertDialogOutcome | boolean>;
  /** Move the file (the Rust bridge's `move_to_trash`). */
  trash: (path: string) => Promise<{ ok: true; trashPath?: string } | { ok: false; error: string }>;
  /** The cell's own calls, in the order they happen. */
  session: {
    release: () => void;
    reload: () => void;
    goOnFromDeleted: () => void;
  };
  /** Take the file off every list (answering how many items went). */
  lists: { removeFile: (path: string) => number };
  /** The bookmark store: never called, the marks stay for Put Back. */
  bookmarks: { removeFile: (path: string) => void };
  /** The file is on disk right now. */
  fileExists: () => boolean;
  /** A non-blocking notice line. */
  notify: (message: string) => void;
  /** A step recorder for the ordering proof. */
  logStep?: (step: "release" | "trash" | "reload" | "go_on" | "lists") => void;
}

/** Move the active cell's file to the Trash, or explain why not. */
export async function executeMoveToTrash(deps: MoveToTrashDeps): Promise<TrashOutcome> {
  const outcome: TrashOutcome = {
    attempted: false,
    trashed: false,
    notice: null,
    releasedFirst: false,
    bookmarkCalls: 0,
  };

  if (!deps.isDeletable) {
    return outcome;
  }

  if (deps.deleteMode === "permanent") {
    outcome.notice = PERMANENT_BLOCKED_NOTICE;
    deps.notify(PERMANENT_BLOCKED_NOTICE);
    return outcome;
  }

  if (deps.askBeforeDelete) {
    const answer = await deps.confirm(trashConfirmRequest(deps.fileName));

    // `confirmed === true` only: a dismissal reports no action, and a label
    // that merely looks right must not count.
    const confirmed = typeof answer === "boolean" ? answer : answer.confirmed === true;

    if (!confirmed) {
      return outcome;
    }
  }

  outcome.attempted = true;

  const exists = deps.fileExists();

  if (exists) {
    deps.logStep?.("release");
    deps.session.release();
    outcome.releasedFirst = true;
  }

  let moved: { ok: true; trashPath?: string } | { ok: false; error: string };

  try {
    deps.logStep?.("trash");
    moved = await deps.trash(deps.path);
  } catch (error) {
    moved = { ok: false, error: String(error) };
  }

  if (moved.ok === true) {
    outcome.trashed = true;

    if (exists) {
      deps.logStep?.("go_on");
      deps.session.goOnFromDeleted();
      deps.logStep?.("lists");
      deps.lists.removeFile(deps.path);
    }

    return outcome;
  }

  const reason = moved.error.trim();
  const message =
    reason === ""
      ? `Couldn't move ${deps.fileName} to the Trash`
      : `Couldn't move ${deps.fileName} to the Trash: ${reason}`;

  if (exists) {
    deps.logStep?.("reload");
    deps.session.reload();
  }

  outcome.notice = message;
  deps.notify(message);

  return outcome;
}
