// The values `SnapshotPreview.tsx` and its test share (P2.6, issue #21).
//
// Kept in their own module so the test imports a constant, never the preview
// app itself: importing a file that calls `mount(...)` from a test would mount
// a second app in the test process.

/** The path the preview's fake capture answers: spaces and non-ASCII, as the
 * issue requires the clipboard and Finder paths to survive. */
export const PREVIEW_SHOT_PATH = "/tmp/我的 shots/clip_01-02-03.456.png";

/** The resolved screenshots folder the preview's fake folder port opens. */
export const PREVIEW_FOLDER_PATH = "/tmp/我的 shots";
