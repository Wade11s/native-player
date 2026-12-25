// The unsaved-changes guard (P1.9, issue #15): upstream's
// `PlaylistManager.check_playlist_save` branch by branch, with scripted
// prompts and saves and no dialog.
//
// Upstream reference (`gridplayer/player/managers/playlist.py:454-500`): a
// clean document goes on; `discard` never saves; `auto_save_*` saves a titled
// document first and falls back to the prompt when that save cannot complete,
// while an untitled `auto_save_discard` discards; `ask` always prompts.
import { expect, test } from "nsh/test";

import { guardUnsavedChanges, type GuardInput } from "./unsavedFlow";
import type { GuardSaveResult } from "./unsavedFlow";

/** A scripted prompt: records how often it was asked, answers once. */
function promptOf(answers: ("cancel" | "discard" | "save")[]) {
  const asked: number[] = [];
  return {
    asked,
    promptConfirm: async () => {
      asked.push(asked.length);
      return answers[Math.min(asked.length - 1, answers.length - 1)] ?? "cancel";
    },
  };
}

/** A scripted save: records how often it ran, answers each result in turn. */
function saveOf(results: GuardSaveResult[]) {
  const calls: number[] = [];
  return {
    calls,
    savePlaylist: async () => {
      calls.push(calls.length);
      return results[Math.min(calls.length - 1, results.length - 1)] ?? { ok: false };
    },
  };
}

function input(
  overrides: Partial<GuardInput> & Pick<GuardInput, "mode">,
  prompt: ReturnType<typeof promptOf>,
  save: ReturnType<typeof saveOf>,
  isDirty = true,
  hasPath = true,
): GuardInput {
  return {
    isDirty,
    hasPath,
    promptConfirm: prompt.promptConfirm,
    savePlaylist: save.savePlaylist,
    ...overrides,
  };
}

test("a clean document goes on without a prompt or a save", async () => {
  const prompt = promptOf(["cancel"]);
  const save = saveOf([{ ok: false }]);

  for (const mode of ["ask", "discard", "auto_save_discard", "auto_save_ask"] as const) {
    const result = await guardUnsavedChanges(input({ mode }, prompt, save, false));
    expect(result).toEqual({ proceed: true });
  }

  expect(prompt.asked.length).toBe(0);
  expect(save.calls.length).toBe(0);
});

test("ask: Cancel aborts and keeps the document, Discard proceeds, Save runs the save", async () => {
  const cancel = await guardUnsavedChanges(
    input({ mode: "ask" }, promptOf(["cancel"]), saveOf([{ ok: true }])),
  );
  expect(cancel.proceed).toBe(false);
  expect(cancel.saved).toBeUndefined();

  const discardSave = saveOf([{ ok: true }]);
  const discard = await guardUnsavedChanges(
    input({ mode: "ask" }, promptOf(["discard"]), discardSave),
  );
  expect(discard.proceed).toBe(true);
  expect(discard.discarded).toBe(true);
  expect(discardSave.calls.length).toBe(0);

  const save = saveOf([{ ok: true }]);
  const saved = await guardUnsavedChanges(input({ mode: "ask" }, promptOf(["save"]), save));
  expect(saved.proceed).toBe(true);
  expect(saved.saved).toBe(true);
  expect(save.calls.length).toBe(1);
});

test("ask: Save with a cancelled save panel aborts the whole action", async () => {
  const save = saveOf([{ ok: false, cancelled: true }]);
  const result = await guardUnsavedChanges(input({ mode: "ask" }, promptOf(["save"]), save));

  expect(result.proceed).toBe(false);
  expect(result.abortedBySave).toBe(true);
  expect(save.calls.length).toBe(1);
});

test("discard never prompts and never saves", async () => {
  const prompt = promptOf(["save"]);
  const save = saveOf([{ ok: true }]);

  const result = await guardUnsavedChanges(input({ mode: "discard" }, prompt, save));

  expect(result.proceed).toBe(true);
  expect(result.discarded).toBe(true);
  expect(prompt.asked.length).toBe(0);
  expect(save.calls.length).toBe(0);
});

test("auto_save_discard saves a titled document and goes on", async () => {
  const prompt = promptOf(["cancel"]);
  const save = saveOf([{ ok: true }]);

  const result = await guardUnsavedChanges(
    input({ mode: "auto_save_discard" }, prompt, save, true, true),
  );

  expect(result.proceed).toBe(true);
  expect(result.saved).toBe(true);
  expect(prompt.asked.length).toBe(0);
  expect(save.calls.length).toBe(1);
});

test("auto_save_discard discards an untitled document without asking", async () => {
  const prompt = promptOf(["cancel"]);
  const save = saveOf([{ ok: true }]);

  const result = await guardUnsavedChanges(
    input({ mode: "auto_save_discard" }, prompt, save, true, false),
  );

  expect(result.proceed).toBe(true);
  expect(result.discarded).toBe(true);
  expect(prompt.asked.length).toBe(0);
  expect(save.calls.length).toBe(0);
});

test("auto_save_ask prompts for an untitled document", async () => {
  const prompt = promptOf(["discard"]);
  const save = saveOf([{ ok: true }]);

  const result = await guardUnsavedChanges(
    input({ mode: "auto_save_ask" }, prompt, save, true, false),
  );

  expect(result.proceed).toBe(true);
  expect(result.discarded).toBe(true);
  expect(prompt.asked.length).toBe(1);
  expect(save.calls.length).toBe(0);
});

test("a failed automatic save falls back to the prompt, and Cancel still aborts", async () => {
  const cancelled = await guardUnsavedChanges(
    input({ mode: "auto_save_discard" }, promptOf(["cancel"]), saveOf([{ ok: false }])),
  );
  expect(cancelled.proceed).toBe(false);
  expect(cancelled.abortedBySave).toBeUndefined();

  const retried = saveOf([{ ok: false }, { ok: true }]);
  const saved = await guardUnsavedChanges(
    input({ mode: "auto_save_ask" }, promptOf(["save"]), retried),
  );
  expect(saved.proceed).toBe(true);
  expect(saved.saved).toBe(true);
  expect(retried.calls.length).toBe(2);
});

test("the mode is read by the caller from the effective setting, and the guard trusts it", async () => {
  // `auto_save_ask` with a titled document and a save that fails, then Discard.
  const save = saveOf([{ ok: false, error: "read-only" }]);
  const result = await guardUnsavedChanges(
    input({ mode: "auto_save_ask" }, promptOf(["discard"]), save),
  );

  expect(result.proceed).toBe(true);
  expect(result.discarded).toBe(true);
  expect(save.calls.length).toBe(1);
});
