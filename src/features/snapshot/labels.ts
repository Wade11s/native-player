// The snapshot feature's English strings (P2.6, issue #21).
//
// They live here, not in `locales/` (that directory is owned by the settings
// work): the shell can hand them to its own translator later, and the tests
// assert the exact words the toast shows. Upstream's words are
// "Screenshot saved" and "Screenshot failed"
// (`widgets/video_block_screenshot.py`), and its quiet mode says the failure
// on the video's overlay instead of a warning box — which is what `quiet`
// toasts do here.

import type { SnapshotResult } from "./types";

/** What a snapshot action says. */
export const SNAPSHOT_TEXT = {
  /** A successful save (upstream's `translate("Screenshot", "Screenshot saved")`). */
  saved: "Screenshot saved",
  /** A save that failed (upstream's "Could not save the screenshot"). */
  saveFailed: "Could not save the screenshot",
  /** A successful clipboard copy. */
  copied: "Frame copied to the clipboard",
  /** A clipboard copy that failed. */
  copyFailed: "Could not copy the frame",
  /** Upstream's no-frame message. */
  noFrame: "There is no video frame to take a screenshot of",
  /** The toast's action button. */
  showInFinder: "Show in Finder",
  /** The toast's dismiss button (accessible label and text). */
  dismiss: "Dismiss",
  /** The quiet mode's failure note (upstream shows it on the cell). */
  quietFailed: "Screenshot failed",
  /** "Open Screenshots Folder" when it worked. */
  folderOpened: "Opened the screenshots folder",
  /** "Open Screenshots Folder" when it could not. */
  folderFailed: "Could not open the screenshots folder",
  /** A controller method called after `dispose` (a shell bug, not a user one). */
  disposed: "The snapshot controller was disposed",
} as const;

/** Which snapshot action a toast is about. */
export type SnapshotMessageAction = "file" | "clipboard" | "folder";

/**
 * The toast's message for a result: the action's success line, or its failure
 * line. Quiet failures say "Screenshot failed", as upstream's quiet mode does.
 */
export function formatSnapshotToastMessage(
  result: SnapshotResult,
  action: SnapshotMessageAction,
  quiet = false,
): string {
  if (!result.ok) {
    if (quiet && action === "file") return SNAPSHOT_TEXT.quietFailed;
    switch (action) {
      case "file":
        return SNAPSHOT_TEXT.saveFailed;
      case "clipboard":
        return SNAPSHOT_TEXT.copyFailed;
      case "folder":
        return SNAPSHOT_TEXT.folderFailed;
    }
  }

  switch (action) {
    case "file":
      return SNAPSHOT_TEXT.saved;
    case "clipboard":
      return SNAPSHOT_TEXT.copied;
    case "folder":
      return SNAPSHOT_TEXT.folderOpened;
  }
}
