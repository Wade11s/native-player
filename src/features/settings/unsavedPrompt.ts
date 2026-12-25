// The native unsaved-changes prompt (P1.9, issue #15).
//
// Upstream asks with a three-button message box: **Save**, **Discard**,
// **Cancel** (`player/managers/playlist.py:454-500`). macOS's own alert is the
// right surface for a decision that must be answered before the window closes,
// so this adapter shows `nsh/base`'s `AlertDialog` with exactly those three
// actions and maps the chosen action id back to the guard's vocabulary.
//
// Why `nsh/base` here and not `src/ui`'s `AlertDialog` wrapper: that wrapper is
// deliberately a two-action confirmation (`showAlert`: one confirm, one cancel)
// and `src/ui` is outside this issue's file ownership. Rather than stretch a
// two-action control over three answers, this file names the one exception in
// ADR `0012`: features use `src/ui`, and this three-button system alert is the
// single documented case that has no wrapper yet. A follow-up can add a
// `showAlert` variant and delete this adapter; nothing else imports
// `nsh/base` here.
//
// Tests never reach this adapter: they inject a scripted `UnsavedPrompt`
// (`src/features/settings/unsavedFlow.ts`) or drive the mounted dialog through
// `app.onDialog(...)`, which never opens a native modal loop.

import { AlertDialog } from "nsh/base";

import { unsavedActionLabels } from "./i18n";
import type { UnsavedPrompt, UnsavedPromptOutcome } from "./types";

/** The stable ids the prompt's `show()` reports (`id`, never a label). */
export const UNSAVED_ACTION_IDS = {
  cancel: "cancel",
  discard: "discard",
  save: "save",
} as const;

/** Build the native Save/Discard/Cancel prompt. */
export function createNativeUnsavedPrompt(): UnsavedPrompt {
  return async (request) => {
    const labels = unsavedActionLabels();

    const result = await AlertDialog.show({
      title: request.title,
      description: request.description,
      closeOnEscape: true,
      actions: [
        { id: UNSAVED_ACTION_IDS.cancel, label: labels.cancel, role: "cancel" },
        { id: UNSAVED_ACTION_IDS.discard, label: labels.discard, role: "destructive" },
        { id: UNSAVED_ACTION_IDS.save, label: labels.save, role: "default" },
      ],
    });

    return actionOf(result.action ?? null);
  };
}

/** The guard's answer for an alert action id (`null` counts as cancel). */
export function actionOf(actionId: string | null): UnsavedPromptOutcome {
  if (actionId === UNSAVED_ACTION_IDS.save) return "save";
  if (actionId === UNSAVED_ACTION_IDS.discard) return "discard";
  return "cancel";
}
