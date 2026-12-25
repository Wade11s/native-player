// The action-registry intents the settings feature supplies (P1.9, issue #15).
//
// `src/runtime/actionTypes.ts` (P1.7) declares the shell-level intents the
// action registry calls and takes them as a prop (`<ActionRoot intents={…}>`).
// This factory builds the five settings owns, typed as a `Pick` of
// `ActionIntents` so a change on the runtime side breaks this file's build
// instead of drifting silently. Nothing in `src/runtime/` is edited.
//
// `openPlaylist`/`savePlaylist`/`savePlaylistAs`/`requestQuit` are the whole
// document state machine (dirty guard included); `openSettings` is the shell's
// own signal, injected because the dialog lives where the shell mounts it.

import type { ActionIntents } from "../../runtime/actionTypes";
import type { PlaylistSession } from "./playlistSession";

/** The five intents this feature provides. */
export type SettingsActionIntents = Pick<
  ActionIntents,
  "openPlaylist" | "savePlaylist" | "savePlaylistAs" | "openSettings" | "requestQuit"
>;

/** What the intents call. */
export interface SettingsActionIntentDeps {
  /** The open document's session. */
  session: PlaylistSession;
  /** Open the Settings dialog (the shell's signal). */
  openSettings: () => void;
}

/**
 * Build the intents to spread into the action registry:
 *
 * ```tsx
 * const intents = { ...createSettingsActionIntents({ session, openSettings: () => settingsOpen.set(true) }) };
 * <ActionRoot intents={intents} … />
 * ```
 */
export function createSettingsActionIntents(
  deps: SettingsActionIntentDeps,
): SettingsActionIntents {
  return {
    openPlaylist: async () => {
      await deps.session.open();
    },
    savePlaylist: async () => {
      await deps.session.save();
    },
    savePlaylistAs: async () => {
      await deps.session.saveAs();
    },
    openSettings: () => deps.openSettings(),
    requestQuit: async () => {
      await deps.session.requestQuit();
    },
  };
}
