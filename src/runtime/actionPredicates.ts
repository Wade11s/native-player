// The reusable selectors the action manifest is built from (P1.7, issue
// #13).
//
// Each action's `isEnabled`/`isChecked` is a small pure function of the
// snapshot and the resolved target. The predicates here are the shared
// vocabulary (upstream's `is_active_*` / `is_any_videos_*` flags, ported to
// typed snapshots); the per-action decisions stay next to their manifest
// entries in `actions.ts`, where a reviewer reads them beside the title and
// handler.
//
// Nothing here imports a signal or the Rust bridge: the menu builder, the
// dispatcher and the tests all pass a plain snapshot in, so every disablement
// is provable with a literal state object.

import type {
  ActionContextState,
  CellActionState,
  CellTransform,
  CellViewMode,
  TrackInfo,
} from "./actionTypes";

/** The Active Cell's state, or `undefined` on an empty grid. */
export function activeCell(state: ActionContextState): CellActionState | undefined {
  const id = state.activeCellId;
  return id === null ? undefined : state.cells[id];
}

/** A specific slot's state (empty slots have `hasVideo: false`). */
export function cell(state: ActionContextState, id: string | undefined): CellActionState | undefined {
  return id === undefined ? undefined : state.cells[id];
}

/** A slot that holds a video (upstream `is_active_initialized`). */
export function hasVideo(cell: CellActionState | undefined): boolean {
  return cell !== undefined && cell.hasVideo;
}

/** A cell that can be paused or played (upstream `is_active_pausable`). */
export function isPausable(cell: CellActionState | undefined): boolean {
  return cell !== undefined && cell.hasVideo && cell.pausable;
}

/** A cell that can seek (upstream `is_active_seekable`). */
export function isSeekable(cell: CellActionState | undefined): boolean {
  return cell !== undefined && cell.hasVideo && cell.seekable;
}

/** A cell with an audio track (upstream `is_active_has_audio`). */
export function hasAudio(cell: CellActionState | undefined): boolean {
  return cell !== undefined && cell.hasVideo && cell.audioTracks.length > 0;
}

/** A cell with any subtitle track (upstream `is_active_has_subtitles`). */
export function hasSubtitles(cell: CellActionState | undefined): boolean {
  return cell !== undefined && cell.hasVideo && cell.subtitleTracks.length > 0;
}

/** Whether any open cell holds a video (upstream `is_videos`). */
export function hasAnyVideo(state: ActionContextState): boolean {
  return state.order.some((id) => hasVideo(state.cells[id]));
}

/** The video-bearing cells in layout order. */
export function playableCells(state: ActionContextState): CellActionState[] {
  return state.order
    .map((id) => state.cells[id])
    .filter((candidate): candidate is CellActionState => hasVideo(candidate));
}

/** Whether the active cell would be disabled for a "needs a video" action. */
export function activeHasVideo(state: ActionContextState): boolean {
  return hasVideo(activeCell(state));
}

/** The track list of a cell, by kind, with `null` for "none". */
export function tracksOf(cell: CellActionState | undefined, kind: "audio" | "subtitle"): TrackInfo[] {
  if (cell === undefined) return [];
  return kind === "audio" ? cell.audioTracks : cell.subtitleTracks;
}

/** The chosen track id of a cell, by kind. */
export function selectedTrackOf(
  cell: CellActionState | undefined,
  kind: "audio" | "subtitle",
): number | null {
  if (cell === undefined) return null;
  return kind === "audio" ? cell.audioTrack : cell.subtitleTrack;
}

/** Whether a choice value is the cell's current view mode. */
export function isViewMode(cell: CellActionState | undefined, mode: CellViewMode): boolean {
  return cell !== undefined && cell.viewMode === mode;
}

/** Whether a choice value is the cell's current transform. */
export function isTransform(cell: CellActionState | undefined, transform: CellTransform): boolean {
  return cell !== undefined && cell.transform === transform;
}

/** Whether the cell's aspect ratio is the given one (`null` = the file's own). */
export function isAspectRatio(cell: CellActionState | undefined, ratio: string | null): boolean {
  return cell !== undefined && cell.aspectRatio === ratio;
}

/** Whether the cell's audio track is the given one. */
export function isAudioTrack(cell: CellActionState | undefined, trackId: number | null): boolean {
  return cell !== undefined && cell.audioTrack === trackId;
}

/** Whether the cell's subtitle track is the given one. */
export function isSubtitleTrack(cell: CellActionState | undefined, trackId: number | null): boolean {
  return cell !== undefined && cell.subtitleTrack === trackId;
}

/** Whether the cell loops its file (upstream `end_action == loop_file`). */
export function loopsFile(cell: CellActionState | undefined): boolean {
  return cell !== undefined && cell.endAction === "loop_file";
}

/** Whether the grid is in a mode. */
export function isGridMode(state: ActionContextState, mode: string): boolean {
  return state.grid.resolvedMode === mode || state.grid.mode === mode;
}
