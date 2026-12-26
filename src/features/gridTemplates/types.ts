// The types grid templates and grid structure editing speak (P3.2, issue #26).
//
// Two vocabularies meet here, and they are kept apart on purpose:
//
// - **upstream's `.gpls` names** — `video_id`, `row`, `col`, `rowspan`,
//   `colspan`, `video_order`, `is_fixed` — because the grid state and the
//   session inside it are the file's own JSON, and renaming fields on the way
//   through would be one more place to get a `.gpls` wrong;
// - **the bridge's result names** — `ok`, `changed`, `applied`, `pending`,
//   `closed`, `settings`, `notice` — because those are this build's, and the
//   shell reads them.

/** One cell of a Fixed grid, as a `.gpls` keeps it. */
export interface GridCellJson {
  video_id: string;
  row: number;
  col: number;
  rowspan: number;
  colspan: number;
}

/**
 * A `.gpls` `grid_state` object. Only the keys this feature reads are typed;
 * everything else a file carries (`crop`, `col_weights`, `sizes`, `tiles`, an
 * unknown key from a newer GridPlayer) is kept and handed back untouched.
 */
export interface GridStateJson {
  mode?: string;
  rows?: number;
  cols?: number;
  preallocate?: boolean;
  cells?: GridCellJson[];
  video_order?: string[];
  [key: string]: unknown;
}

/** A template: a size and its big cells, as `[row, col, rowspan, colspan]`. */
export interface GridTemplateShape {
  cols: number;
  rows: number;
  big: [number, number, number, number][];
}

/** A built-in preset, with what it holds. */
export interface BuiltInTemplate extends GridTemplateShape {
  name: string;
  fits: boolean;
  places: [number, number, number, number][];
}

/** One of the user's own templates, as the manager lists it. */
export interface OwnTemplate extends GridTemplateShape {
  name: string;
  /** Whether it is a grid at all (a hand-edited store may hold one that is not). */
  fits?: boolean;
  /** Where it is in the store: what Apply and Delete act on. */
  index?: number;
  /** How many videos it holds. */
  places?: number;
}

/** One session: the grid state, the open videos, and the user's templates. */
export interface GridSession {
  grid_state: GridStateJson;
  is_fixed: boolean;
  mode: string;
  video_ids: string[];
  flow_order: string[];
  active_id: string | null;
  templates: OwnTemplate[];
}

/** A confirmation the command needs answered before it goes on. */
export interface ConfirmPrompt {
  title: string;
  message: string;
  confirm_label: string;
  info: string | null;
  is_destructive: boolean;
  icon_warning: boolean;
}

/** One menu item, a rule, or Delete All (`"---"` is the rule). */
export interface TemplateMenuItem {
  title: string;
  icon: string;
  func: string | [string, number];
  check_if?: [string, number];
  is_choice?: boolean;
}

/** What the session's grid is, and what can be done with it. */
export interface GridStateView {
  isFixed: boolean;
  isFixedCustom: boolean;
  canSave: boolean;
  isGridSized: boolean;
  isGridCellSizable: boolean;
  rows: number;
  cols: number;
  /** Whether empty cells are shown (`playlist/grid_preallocate`). */
  preallocate: boolean;
  templateNow: (GridTemplateShape & { places?: number; fits?: boolean }) | null;
  own: OwnTemplate[];
  ownMenu: TemplateMenuItem[];
  deleteMenu: (TemplateMenuItem | string)[];
}

/** One thing that happened, in order (upstream's undo and signal trace). */
export interface TraceEventJson {
  event: string;
  args?: unknown[];
  key?: string;
  value?: unknown;
  ids?: string[];
  json?: unknown;
}

/** A playlist setting the command wants saved (`playlist/grid_rows`, …). */
export interface PlaylistSettingValue {
  key: string;
  value: unknown;
}

/** What one command did. */
export interface GridCommandResult {
  ok: boolean;
  error?: string;
  session?: GridSession;
  changed?: boolean;
  applied?: boolean;
  pending?: ConfirmPrompt | null;
  notice?: string | null;
  closed?: string[];
  settings?: PlaylistSettingValue[];
  events?: TraceEventJson[];
  state?: GridStateView;
}

/** A step's name, upstream's `CELL_STEPS` order. */
export type CellStep = "bigger" | "smaller" | "wider" | "narrower" | "taller" | "shorter";

/** Which neighbour a merge takes (`right` grows the columns, `down` the rows). */
export type MergeDirection = "right" | "down";

/** One step of the cell-size menu. */
export interface CellStepAction {
  step: CellStep;
  /** Upstream's menu title (`Bigger`). */
  title: string;
  /** Upstream's keymap title (`Make Cell Bigger`). */
  keymapTitle: string;
  /** Whether it is offered at all (`is_grid_cell_sizable`, and shapable for the
   * four that are not both ways). */
  shown: (view: GridStateView) => boolean;
  /** Whether there is room for it here (`is_grid_cell_steppable`). */
  enabled: boolean;
}
