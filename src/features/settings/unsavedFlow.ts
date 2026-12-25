// The unsaved-changes guard (P1.9, issue #15): upstream GridPlayer's
// `PlaylistManager.check_playlist_save`, ported exactly.
//
// Upstream (`gridplayer/player/managers/playlist.py:454-500`):
//
// ```python
// def check_playlist_save(self) -> bool:
//     if not self._is_playlist_changed():
//         return True
//     mode = PlaylistSettings().get("playlist/unsaved_changes")
//     if mode == UnsavedChangesMode.DISCARD:
//         return True
//     if mode in (AUTO_SAVE_DISCARD, AUTO_SAVE_ASK):
//         if self._saved_playlist_path is not None:
//             if self.cmd_save_playlist():
//                 return True
//             return self._ask_playlist_save()      # save failed/cancelled → ask
//         if mode == AUTO_SAVE_DISCARD:
//             return True                            # untitled → discard
//     return self._ask_playlist_save()
//
// def _ask_playlist_save(self) -> bool:
//     ... Save | Discard | Cancel ...
//     if ret == Save:
//         return self.cmd_save_playlist()            # a cancelled save panel aborts
//     return ret != Cancel                           # Discard proceeds
// ```
//
// The three modes therefore mean, for a **titled** playlist:
//
// | mode                | clean | dirty, save ok | dirty, save fails/cancelled |
// |---------------------|-------|----------------|----------------------------|
// | `ask`               | go    | — (prompts)    | — (prompts)                |
// | `discard`           | go    | —              | — (discards, never saves)  |
// | `auto_save_discard` | go    | go             | prompt                     |
// | `auto_save_ask`     | go    | go             | prompt                     |
//
// and for an **untitled** playlist `auto_save_discard` discards (there is no
// file to save into without asking for a name), while `auto_save_ask` prompts
// like `ask`.
//
// The guard is pure: the prompt and the save are injected functions, so every
// branch is exercised with scripted answers and no modal ever opens.

import type { UnsavedChangesMode, UnsavedGuardResult, UnsavedPrompt } from "./types";

/** What a save answers, as the guard needs it. */
export interface GuardSaveResult {
  ok: boolean;
  cancelled?: boolean;
  error?: string;
}

/** The guard's input. */
export interface GuardInput {
  /** Whether the document differs from what was saved/opened. */
  isDirty: boolean;
  /** The effective `playlist/unsaved_changes` mode. */
  mode: UnsavedChangesMode;
  /** Whether there is a file to save into without a panel. */
  hasPath: boolean;
  /** Ask the user; only called when the mode and the state need it. */
  promptConfirm: () => Promise<"cancel" | "discard" | "save">;
  /** Save through the session (a cancelled Save Panel answers `cancelled`). */
  savePlaylist: () => Promise<GuardSaveResult>;
}

/**
 * Run the dirty guard: `proceed` is the only thing the caller acts on, and a
 * cancelled/failed save **always** aborts the pending open/close with the dirty
 * state untouched.
 */
export async function guardUnsavedChanges(input: GuardInput): Promise<UnsavedGuardResult> {
  if (!input.isDirty) return { proceed: true };

  if (input.mode === "discard") {
    return { proceed: true, discarded: true };
  }

  if (input.mode === "auto_save_discard" || input.mode === "auto_save_ask") {
    if (input.hasPath) {
      const saved = await input.savePlaylist();
      if (saved.ok) return { proceed: true, saved: true };
      // Upstream falls through to the prompt when an automatic save cannot
      // complete (a read-only file, a full disk) — and the prompt's Cancel is
      // the one way out.
      return ask(input);
    }

    if (input.mode === "auto_save_discard") {
      return { proceed: true, discarded: true };
    }
  }

  return ask(input);
}

/** The Save / Discard / Cancel prompt, upstream `_ask_playlist_save`. */
async function ask(input: GuardInput): Promise<UnsavedGuardResult> {
  const answer = await input.promptConfirm();

  if (answer === "save") {
    const saved = await input.savePlaylist();
    return saved.ok
      ? { proceed: true, saved: true }
      : { proceed: false, abortedBySave: true };
  }

  if (answer === "discard") {
    return { proceed: true, discarded: true };
  }

  return { proceed: false };
}

/** The prompt's strings, as translations supplied by the caller. */
export interface UnsavedPromptText {
  /** `Save changes to the playlist?` / `Save changes to “{NAME}”?` */
  title: string;
  /** `Your changes will be lost if you don't save them.` */
  description: string;
}

/** The prompt a session uses when the shell supplies none (tests, headless). */
export const cancelUnsavedPrompt: UnsavedPrompt = async () => "cancel";

/** Type guard for the three answers a presenter may give. */
export function isUnsavedPromptOutcome(value: unknown): value is "cancel" | "discard" | "save" {
  return value === "cancel" || value === "discard" || value === "save";
}
