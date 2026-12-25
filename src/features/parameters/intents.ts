// The shell-facing intents of the Parameters feature (P2.2, issue #17).
//
// P1.7's `ActionIntents` already names `openParameters(cellId)` and
// `loadExternalSubtitle(cellId)`; this factory supplies both from the
// controller. The shell passes them into `ActionRoot`'s intent object, so the
// menu item, the overlay's Parameters button and the audio/subtitle context
// menus all route here without `src/runtime/` or `src/features/overlay/`
// changing (ADR `0013`).

import type { ActionIntents } from "../../runtime/actionTypes";
import type { ParametersContext, ParametersController } from "./parametersController";

/** What the intents need: the controller and the shell's file picker. */
export interface ParametersIntentDeps {
  controller: ParametersController;
  /** Pick one subtitle file; tests inject a fake that answers a temp path and
   * never opens a panel. */
  pickExternalSubtitle?(): Promise<string | null> | string | null;
  /** Which session a cell's parameters belong to, when the shell knows one. */
  sessionIdForCell?(cellId: string): string | null;
}

/**
 * The two intents, ready to spread into `ActionRoot`'s `intents`.
 *
 * `openParameters` opens on the Audio tab: that is the tab upstream's overlay
 * Parameters entry opens on and where a cell's sound is changed most often;
 * the tab strip is one press away from the others. `loadExternalSubtitle`
 * opens the Subtitles tab first, then calls the injected picker and adds the
 * file to that cell — it never opens a panel inside a test.
 */
export function createParametersActionIntents(
  deps: ParametersIntentDeps,
): Pick<ActionIntents, "openParameters" | "loadExternalSubtitle"> {
  return {
    openParameters(cellId: string | null): void {
      deps.controller.openParameters(cellId, "audio");
    },

    async loadExternalSubtitle(cellId: string): Promise<void> {
      deps.controller.openParameters(cellId, "subtitles");
      const picked = await deps.pickExternalSubtitle?.();
      if (typeof picked !== "string" || picked === "") return;
      const sessionId = deps.sessionIdForCell?.(cellId) ?? null;
      if (sessionId !== null) {
        await deps.controller.attachExternalSubtitle(sessionId, picked);
        deps.controller.refreshTracks(sessionId);
      }
      deps.controller.setTab("subtitles");
    },
  };
}

/** The tab a context menu's command opens (`dialogs/video_parameters*.py`). */
export function tabForContext(context: ParametersContext) {
  switch (context) {
    case "audio":
      return "audio" as const;
    case "subtitles":
      return "subtitles" as const;
    case "view":
      return "view" as const;
    default:
      return "playback" as const;
  }
}
