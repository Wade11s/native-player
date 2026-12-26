// Move to Trash from the UI, and where it appears (P3.5, issue #29).
//
// The safety rules the issue names, driven through the production
// `executeMoveToTrash` with recording ports: Cancel and a dismissal touch
// nothing, a stored `permanent` mode is refused with the explanation, the cell
// lets go **before** the move, a failure reloads and never falls back, the
// bookmarks stay, and the menu/context-menu/shortcut guards all agree.
import { expect, test } from "nsh/test";

import type { AlertDialogOutcome } from "../../ui";
import {
  buildContextMenuDeleteSection,
  buildFileMenuDeleteSection,
  deleteActionEnabled,
  deleteSectionIndices,
  executeDeleteShortcut,
  DELETE_FILE_ACTION,
  DELETE_FILE_ACTION_ID,
  DELETE_FILE_TITLE,
  CONTEXT_MENU_EVERYDAY_ACTIONS,
} from "./libraryMenus";
import {
  executeMoveToTrash,
  PERMANENT_BLOCKED_NOTICE,
  trashConfirmRequest,
  type MoveToTrashDeps,
} from "./trash";

const PATH = "/tmp/np-i29/My Video.mp4";
const FILE_NAME = "My Video.mp4";

interface Harness {
  steps: string[];
  notices: string[];
  bookmarkCalls: number;
  releases: number;
  deps: MoveToTrashDeps;
}

function harness(overrides: Partial<MoveToTrashDeps> & { answer?: AlertDialogOutcome | boolean }): Harness {
  const steps: string[] = [];
  const notices: string[] = [];
  const state = {
    steps,
    notices,
    bookmarkCalls: 0,
    releases: 0,
    deps: {} as MoveToTrashDeps,
  };

  const deps: MoveToTrashDeps = {
    path: PATH,
    fileName: FILE_NAME,
    isDeletable: true,
    deleteMode: "trash",
    askBeforeDelete: true,
    confirm: async () => overrides.answer ?? { action: "confirm", value: null, confirmed: true, cancelled: false },
    trash: async () => ({ ok: true, trashPath: "/Users/test/.Trash/My Video.mp4" }),
    session: {
      release: () => {
        state.releases += 1;
      },
      reload: () => {},
      goOnFromDeleted: () => {},
    },
    lists: { removeFile: () => 1 },
    bookmarks: {
      removeFile: () => {
        state.bookmarkCalls += 1;
      },
    },
    fileExists: () => true,
    notify: (message) => notices.push(message),
    logStep: (step) => steps.push(step),
    ...overrides,
  };

  state.deps = deps;

  return state;
}

test("the confirmation names the exact file and is destructive", () => {
  const request = trashConfirmRequest(FILE_NAME);

  expect(request.title).toBe("Move to Trash");
  expect(request.description).toBe(
    "Move \"My Video.mp4\" to the Trash? It can be put back from the Trash.",
  );
  expect(request.description).toContain(FILE_NAME);
  expect(request.confirm).toBe("Move to Trash");
  expect(request.destructive).toBe(true);
  expect(request.cancel).toBe("Cancel");
});

test("Cancel leaves the file, the cells and the lists untouched", async () => {
  const state = harness({
    answer: { action: "cancel", value: null, confirmed: false, cancelled: true },
  });
  let trashCalls = 0;
  state.deps.trash = async () => {
    trashCalls += 1;
    return { ok: true };
  };
  let listCalls = 0;
  state.deps.lists = { removeFile: () => (listCalls += 1) };

  const outcome = await executeMoveToTrash(state.deps);

  expect(outcome.attempted).toBe(false);
  expect(outcome.trashed).toBe(false);
  expect(trashCalls).toBe(0);
  expect(listCalls).toBe(0);
  expect(state.releases).toBe(0);
  expect(state.steps).toEqual([]);
});

test("an Escape dismissal (`action: null`) leaves the file untouched too", async () => {
  const state = harness({
    answer: { action: null, value: null, confirmed: false, cancelled: false },
  });
  let trashCalls = 0;
  state.deps.trash = async () => {
    trashCalls += 1;
    return { ok: true };
  };

  const outcome = await executeMoveToTrash(state.deps);

  expect(outcome.attempted).toBe(false);
  expect(trashCalls).toBe(0);
  expect(state.releases).toBe(0);
});

test("a permanent setting is refused with the explanation and nothing released", async () => {
  const state = harness({ deleteMode: "permanent" });
  let trashCalls = 0;
  state.deps.trash = async () => {
    trashCalls += 1;
    return { ok: true };
  };

  const outcome = await executeMoveToTrash(state.deps);

  expect(outcome.attempted).toBe(false);
  expect(outcome.notice).toBe(PERMANENT_BLOCKED_NOTICE);
  expect(state.notices).toEqual([PERMANENT_BLOCKED_NOTICE]);
  expect(trashCalls).toBe(0);
  expect(state.releases).toBe(0);
});

test("a non-deletable file does nothing at all", async () => {
  const state = harness({ isDeletable: false });

  const outcome = await executeMoveToTrash(state.deps);

  expect(outcome.attempted).toBe(false);
  expect(outcome.notice).toBeNull();
  expect(state.steps).toEqual([]);
  expect(state.notices).toEqual([]);
});

test("confirming releases the cell before the move, then goes on and updates the lists", async () => {
  // The default `logStep` records the order; the ports below only do the work.
  const state = harness({ answer: true });
  state.deps.lists = { removeFile: () => 2 };

  const outcome = await executeMoveToTrash(state.deps);

  expect(outcome.attempted).toBe(true);
  expect(outcome.trashed).toBe(true);
  expect(outcome.releasedFirst).toBe(true);
  expect(state.steps).toEqual(["release", "trash", "go_on", "lists"]);
  expect(state.bookmarkCalls).toBe(0);
});

test("a failed move reloads the cell and never deletes permanently", async () => {
  const state = harness({ answer: true });
  state.deps.trash = async () => ({
    ok: false,
    error: "The operation couldn't be completed. (NSFileWriteUnknownErrorDomain error 4.)",
  });

  const outcome = await executeMoveToTrash(state.deps);

  expect(outcome.attempted).toBe(true);
  expect(outcome.trashed).toBe(false);
  expect(state.steps).toEqual(["release", "trash", "reload"]);
  expect(outcome.notice).toContain(FILE_NAME);
  expect(outcome.notice).toContain("error 4");
  expect(state.notices.length).toBe(1);
  expect(state.bookmarkCalls).toBe(0);
});

test("a session with no confirmation asked still moves, in the set order", async () => {
  const state = harness({ askBeforeDelete: false });
  let confirmCalls = 0;
  state.deps.confirm = async () => {
    confirmCalls += 1;
    return true;
  };

  const outcome = await executeMoveToTrash(state.deps);

  expect(confirmCalls).toBe(0);
  expect(outcome.attempted).toBe(true);
  expect(outcome.trashed).toBe(true);
});

test("a file already gone is not released, and the move's answer is what counts", async () => {
  const state = harness({ answer: true, fileExists: () => false });

  const outcome = await executeMoveToTrash(state.deps);

  expect(outcome.attempted).toBe(true);
  expect(state.releases).toBe(0);
  expect(state.steps).toEqual(["trash"]);
});

test("the File menu section is a separator then the item, disabled by the same rule", () => {
  const entries = buildFileMenuDeleteSection({ isDeletable: true, deleteMode: "trash", isDeleting: false });

  expect(entries.length).toBe(2);
  expect(entries[0]).toEqual({ kind: "separator" });
  expect(entries[1]).toEqual({ kind: "item", id: DELETE_FILE_ACTION_ID, title: DELETE_FILE_TITLE, enabled: true });

  const blocked = buildFileMenuDeleteSection({ isDeletable: true, deleteMode: "permanent", isDeleting: false });
  expect(blocked[1].kind === "item" && blocked[1].enabled).toBe(false);

  const deleting = buildFileMenuDeleteSection({ isDeletable: true, deleteMode: "trash", isDeleting: true });
  expect(deleting[1].kind === "item" && deleting[1].enabled).toBe(false);

  const nothing = buildFileMenuDeleteSection({ isDeletable: false, deleteMode: "trash", isDeleting: false });
  expect(nothing[1].kind === "item" && nothing[1].enabled).toBe(false);
});

test("the context menu keeps the delete item behind a separator, away from play", () => {
  const entries = buildContextMenuDeleteSection(
    CONTEXT_MENU_EVERYDAY_ACTIONS.map((title) => ({ id: title.toLowerCase(), title })),
    { isDeletable: true, deleteMode: "trash", isDeleting: false },
  );

  const { separator, item } = deleteSectionIndices(entries);

  expect(item).toBe(entries.length - 1);
  expect(separator).toBe(item - 1);
  expect(entries[separator]).toEqual({ kind: "separator" });
  expect(item - 0).toBeGreaterThanOrEqual(CONTEXT_MENU_EVERYDAY_ACTIONS.length);

  // The everyday actions come first and are not the delete item.
  for (const entry of entries.slice(0, CONTEXT_MENU_EVERYDAY_ACTIONS.length)) {
    expect(entry.kind === "item" && entry.id !== DELETE_FILE_ACTION_ID).toBe(true);
  }
});

test("the shortcut dispatcher enforces the guard itself, not just the menu", () => {
  let ran = 0;

  expect(
    executeDeleteShortcut({ isDeletable: true, deleteMode: "trash", isDeleting: false }, () => (ran += 1)),
  ).toBe(true);
  expect(ran).toBe(1);

  expect(
    executeDeleteShortcut({ isDeletable: false, deleteMode: "trash", isDeleting: false }, () => (ran += 1)),
  ).toBe(false);
  expect(
    executeDeleteShortcut({ isDeletable: true, deleteMode: "permanent", isDeleting: false }, () => (ran += 1)),
  ).toBe(false);
  expect(
    executeDeleteShortcut({ isDeletable: true, deleteMode: "trash", isDeleting: true }, () => (ran += 1)),
  ).toBe(false);
  expect(ran).toBe(1);
});

test("the action descriptor has no default shortcut, bound like any other action", () => {
  expect(DELETE_FILE_ACTION.defaultKey).toBeNull();
  expect(DELETE_FILE_ACTION.showIf).toBe("is_active_deletable");
  expect(DELETE_FILE_ACTION.upstreamTitle).toBe("Delete File");
  expect(DELETE_FILE_ACTION.title).toBe("Move to Trash");
  expect(DELETE_FILE_ACTION.keymappable).toBe(true);
  expect(deleteActionEnabled({ isDeletable: true, deleteMode: "trash", isDeleting: false })).toBe(true);
});
