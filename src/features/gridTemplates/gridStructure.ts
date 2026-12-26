// The pure rules the grid-template UI owns (P3.2, issue #26).
//
// Not the grid's rules — those are `player-core`'s, and the bridge calls them.
// What is here is what a *window* adds on top and upstream does elsewhere:
//
// - **a merge is a span over two cells.** Upstream has no "merge" command: a
//   big cell is made bigger with `set_span` (`GridLayout.set_span`), which is
//   what its Cell Size menu does. This file works out which span a Merge Right
//   or a Merge Down should ask for — the union of the two cells, and only when
//   they really are a rectangle together — and the grid itself decides whether
//   there is room. Nothing here moves a cell.
// - **a template's name in a dialog.** Upstream's manager takes the name it is
//   given, empty string included (its own tests record that); the field that
//   asks is where a blank or silly name is refused. That is
//   `validateTemplateName`, with the length bound ADR `0025` records.
// - **a rename.** Upstream's menu has no rename — one saves the grid again
//   under a new name, which appends a second template. Renaming in place keeps
//   the index, and this is the rule it follows: a real name, not one another
//   template has, keeping everything else about the template.

import type {
  CellStep,
  GridCellJson,
  GridSession,
  GridStateJson,
  GridTemplateShape,
  MergeDirection,
  OwnTemplate,
} from "./types";

/** The longest a template's name may be, in characters (ADR `0025`). */
export const MAX_TEMPLATE_NAME_LEN = 80;

/** One cell's place and span, from the grid state. */
export function cellsOf(gridState: GridStateJson): GridCellJson[] {
  return (gridState.cells ?? []).map((cell) => ({
    video_id: cell.video_id,
    row: cell.row,
    col: cell.col,
    rowspan: cell.rowspan ?? 1,
    colspan: cell.colspan ?? 1,
  }));
}

/** The videos the grid places, in reading order (row by row). */
export function placedVideos(gridState: GridStateJson): string[] {
  const cells = [...cellsOf(gridState)].sort(
    (left, right) => left.row - right.row || left.col - right.col,
  );
  const ids: string[] = [];
  for (const cell of cells) {
    if (cell.video_id !== "" && !ids.includes(cell.video_id)) ids.push(cell.video_id);
  }
  return ids;
}

/** The video whose cell covers a place, `null` for a hole. */
export function videoAt(
  gridState: GridStateJson,
  row: number,
  col: number,
): GridCellJson | null {
  return (
    cellsOf(gridState).find(
      (cell) =>
        row >= cell.row &&
        row < cell.row + cell.rowspan &&
        col >= cell.col &&
        col < cell.col + cell.colspan,
    ) ?? null
  );
}

/**
 * The span a merge with the neighbour to the right (or below) asks for, or
 * `null` when there is no such merge.
 *
 * A merge is a rectangle: the neighbour must start exactly where this cell ends
 * and span the same number of the other way (a 2x2 cell merges right with a
 * 2x1, not with a 1x1), and the union has to be inside the grid. Whether there
 * is room for it is the grid's answer (`set_span`), not this function's.
 */
export function mergeSpan(
  gridState: GridStateJson,
  videoId: string,
  direction: MergeDirection,
): [number, number] | null {
  const cell = cellsOf(gridState).find((entry) => entry.video_id === videoId);
  if (!cell) return null;

  const rows = gridState.rows ?? 0;
  const cols = gridState.cols ?? 0;

  const neighbour =
    direction === "right"
      ? cellsOf(gridState).find(
          (entry) =>
            entry.col === cell.col + cell.colspan &&
            entry.row === cell.row &&
            entry.rowspan === cell.rowspan &&
            entry.video_id !== "" &&
            entry.video_id !== videoId,
        )
      : cellsOf(gridState).find(
          (entry) =>
            entry.row === cell.row + cell.rowspan &&
            entry.col === cell.col &&
            entry.colspan === cell.colspan &&
            entry.video_id !== "" &&
            entry.video_id !== videoId,
        );

  if (!neighbour) return null;

  const rowspan = direction === "right" ? cell.rowspan : cell.rowspan + neighbour.rowspan;
  const colspan = direction === "right" ? cell.colspan + neighbour.colspan : cell.colspan;

  if (cell.row + rowspan > rows || cell.col + colspan > cols) return null;

  return [rowspan, colspan];
}

/** Whether a video's cell can be split: it covers more than one place. */
export function isSplittable(gridState: GridStateJson, videoId: string): boolean {
  const cell = cellsOf(gridState).find((entry) => entry.video_id === videoId);
  return cell !== undefined && (cell.rowspan > 1 || cell.colspan > 1);
}

/** The spans a step could ask for, in the order the grid tries them.
 *
 * Only for the toolbar's enablement: whether one of them *fits* is the grid's
 * answer, which the bridge asks. A step of both ways tries one way first, the
 * way with fewer cells first, as upstream keeps a cell near square.
 */
export function stepSpans(
  gridState: GridStateJson,
  videoId: string | null,
  step: CellStep,
): [number, number][] {
  const id = videoId ?? "";
  const cell = cellsOf(gridState).find((entry) => entry.video_id === id);
  if (!cell) return [];

  const rows = gridState.rows ?? 0;
  const cols = gridState.cols ?? 0;
  const [byRows, byCols] = STEP_DELTAS[step];

  const stepped = (addRows: number, addCols: number): [number, number] | null => {
    const rowspan = Math.min(Math.max(cell.rowspan + addRows, 1), Math.max(rows, 1));
    const colspan = Math.min(Math.max(cell.colspan + addCols, 1), Math.max(cols, 1));
    return rowspan === cell.rowspan && colspan === cell.colspan ? null : [rowspan, colspan];
  };

  const first = stepped(byRows, byCols);
  if (first === null) return [];

  const spans: [number, number][] = [first];
  if (byRows !== 0 && byCols !== 0) {
    const taller = stepped(byRows, 0);
    const wider = stepped(0, byCols);
    const ways = cell.colspan <= cell.rowspan ? [wider, taller] : [taller, wider];
    for (const way of ways) {
      if (way !== null && !spans.some((span) => span[0] === way[0] && span[1] === way[1])) {
        spans.push(way);
      }
    }
  }
  return spans;
}

/** Each step's rows and columns (upstream's `CELL_STEPS`). */
export const STEP_DELTAS: Record<CellStep, [number, number]> = {
  bigger: [1, 1],
  smaller: [-1, -1],
  wider: [0, 1],
  narrower: [0, -1],
  taller: [1, 0],
  shorter: [-1, 0],
};

/** A name is accepted, or refused with the reason the field shows. */
export type NameCheck = { ok: true; name: string } | { ok: false; error: string };

/**
 * A template's name, as the save/rename field accepts it.
 *
 * Upstream's manager takes the name it is handed (its own case list records an
 * empty one being saved), which is why this rule lives in the field and not in
 * the command: a blank name is not a name, and a name another template already
 * has is a replacement (save) or a refusal (rename).
 */
export function validateTemplateName(
  name: string,
  taken: readonly string[],
  options: { allowTaken?: boolean } = {},
): NameCheck {
  const trimmed = name.trim();

  if (trimmed === "") {
    return { ok: false, error: "Give the template a name." };
  }
  if (trimmed.length > MAX_TEMPLATE_NAME_LEN) {
    return {
      ok: false,
      error: `A name is at most ${MAX_TEMPLATE_NAME_LEN} characters.`,
    };
  }
  if (options.allowTaken !== true && taken.includes(trimmed)) {
    return { ok: false, error: `There is a template “${trimmed}” already.` };
  }
  return { ok: true, name: trimmed };
}

/** A renamed template list, or the reason it was refused. */
export function renameTemplate(
  templates: readonly OwnTemplate[],
  index: number,
  name: string,
): { ok: true; templates: OwnTemplate[] } | { ok: false; error: string } {
  if (index < 0 || index >= templates.length) {
    return { ok: false, error: "There is no such template." };
  }

  const current = templates[index];
  if (current.name === name.trim()) {
    return { ok: true, templates: [...templates] };
  }

  const check = validateTemplateName(
    name,
    templates.filter((_, at) => at !== index).map((template) => template.name),
  );
  if (!check.ok) return check;

  const renamed = [...templates];
  renamed[index] = { ...current, name: check.name };
  return { ok: true, templates: renamed };
}

/** A template's size, as a row in the manager (`3x2 grid, 1 big cell`). */
export function templateSummary(template: GridTemplateShape): string {
  const big = template.big.length;
  const places = template.cols * template.rows;
  if (big === 0) return `${template.cols}×${template.rows}`;
  return `${template.cols}×${template.rows}, ${big} big (${places} videos)`;
}

/** The videos a template holds: its places. */
export function templatePlaces(template: GridTemplateShape): number {
  let covered = 0;
  for (const [, , rowspan, colspan] of template.big) covered += rowspan * colspan;
  return template.cols * template.rows - covered + template.big.length;
}

/** Whether the grid is that template: its size, and its big cells where the
 * template has them (upstream `is_template`). */
export function isPresetShape(
  current: GridTemplateShape | null,
  preset: GridTemplateShape,
): boolean {
  if (current === null) return false;
  if (current.cols !== preset.cols || current.rows !== preset.rows) return false;
  return JSON.stringify(current.big) === JSON.stringify(preset.big);
}

/** What the grid state says about the size, clamped to something drawable. */
export function gridSize(session: GridSession): { rows: number; cols: number } {
  return {
    rows: Math.max(1, session.grid_state.rows ?? 1),
    cols: Math.max(1, session.grid_state.cols ?? 1),
  };
}
