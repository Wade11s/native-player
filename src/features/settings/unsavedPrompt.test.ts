// The native prompt's action mapping (P1.9, issue #15).
//
// `createNativeUnsavedPrompt` shows a real system `AlertDialog` and no test opens
// one; this pure unit test pins the contract the mounted dialog and the guard
// rely on: the ids the alert reports map back to Save/Discard/Cancel, `null`
// (Escape, or the window's close) counts as Cancel, and an unknown id can never
// invent a decision.
import { expect, test } from "nsh/test";

import { actionOf, UNSAVED_ACTION_IDS } from "./unsavedPrompt";

test("the prompt's action ids map back to the guard's answers", () => {
  // These are the exact ids the alert's actions are built with, so Enter (the
  // `default` role) is Save and Escape (no action) is Cancel.
  expect(UNSAVED_ACTION_IDS).toEqual({ cancel: "cancel", discard: "discard", save: "save" });

  expect(actionOf(UNSAVED_ACTION_IDS.save)).toBe("save");
  expect(actionOf(UNSAVED_ACTION_IDS.discard)).toBe("discard");
  expect(actionOf(UNSAVED_ACTION_IDS.cancel)).toBe("cancel");
});

test("a closed prompt or an unknown id is a cancel, never a silent decision", () => {
  expect(actionOf(null)).toBe("cancel");
  expect(actionOf("")).toBe("cancel");
  expect(actionOf("unexpected-id")).toBe("cancel");
  // An action id that only resembles a known one must not match.
  expect(actionOf("Save")).toBe("cancel");
  expect(actionOf("save ")).toBe("cancel");
});
