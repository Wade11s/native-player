// The grid's actions, with upstream's titles and upstream's keymap (P3.2, issue
// #26).
//
// A registry of this feature's own, like P2.5's bookmark actions: the shell
// merges these descriptors into its menus and its keymap, and nothing under
// `src/runtime/` is touched. Every `title`, `keymapTitle`, `icon`, enable rule
// and default key comes from `gridplayer/params/actions.py` at commit
// `0d39520`, at the line recorded on each entry — **verified, never invented**.
//
// # Which ones come with a key
//
// Upstream gives exactly two of them a default key, and both are the grid's own
// undo history:
//
// - `Undo Grid Change` — `"key": "Ctrl+Z"` (`actions.py:3510`);
// - `Redo Grid Change` — `"keys": ["Ctrl+Y", "Ctrl+Shift+Z"]`
//   (`actions.py:3517-3519`).
//
// Everything else — every cell step, Reset Sizes, Show All Cells, Edit Grid,
// Save as Template…, Snap Lines, Show grid lines, the six presets, the size
// dialog — carries **no** `key` and no `keys` upstream, so `defaultKey` is
// absent here too: whoever wants one binds it in `player/keymap`. Converting
// upstream's `Ctrl+…` to this app's `mod+…` is the one translation (Ctrl is
// Command on macOS in every other action of this build: `src/runtime/actions.ts`
// `mod+o`, `mod+right`, …).
//
// # What the enable rules read
//
// Upstream's predicates (`is_grid_cell_steppable`, `can_save_grid_template`,
// `is_grid_sized`, `is_grid_undoable`, …) need the grid and the shell's own
// state, so each entry takes a `GridActionState` and answers for that. The
// authoritative answers for the *cells* come from `player-core` (the
// controller's `canStep`, `canMerge`, `canSplit`, `canResize`); the shell fills
// the state in and passes it.

import { isPresetShape } from "./gridStructure";
import type { BuiltInTemplate, CellStep, GridStateView } from "./types";

/** What an action reads. */
export interface GridActionState {
  /** What the grid is, and what can be done with it (`player-core`'s answer). */
  view: GridStateView;
  /** The active cell's video, `null` when nothing is active. */
  activeId: string | null;
  /** Whether Single Mode is on (Edit Grid is not offered then). */
  isSingleMode: boolean;
  /** Whether empty cells are shown, the shell's `playlist/grid_preallocate`
   * (the grid state carries it, but it is a playlist setting the UI toggles). */
  preallocate: boolean;
  /** The six presets, so a checkmark compares the grid with the real table. */
  builtIns: readonly BuiltInTemplate[];
  /** Whether the grid's own undo history has something to undo (the shell's
   * engine, not this feature). */
  undoable: boolean;
  /** Whether it has something to redo. */
  redoable: boolean;
  /** `playlist/show_grid_lines`. */
  showGridLines: boolean;
  /** `playlist/grid_line_snap`. */
  gridLineSnap: boolean;
  /** Whether a cell step is offered at all for the active cell: the
   * controller's `canStep` for that step. */
  steppable: (step: CellStep) => boolean;
  /** Whether the Fixed grid can be this size with no video closed
   * (`canResizeFixed`). */
  canResize: (rows: number, cols: number) => boolean;
}

/** One action of the feature. */
export interface GridActionDef {
  /** This build's stable id (`grid.step.bigger`). */
  id: string;
  /** Upstream's action name, for `player/keymap` overrides. */
  upstreamKey: string;
  /** Upstream's title, as the menu shows it. */
  title: string;
  /** Upstream's `keymap_title`, when it has one (what the keymap editor says). */
  keymapTitle?: string;
  /** Upstream's icon name, kept for the shell's own icon set. */
  icon: string;
  /** Upstream's `key` (one default keystroke), in this build's format. */
  defaultKey?: string;
  /** Upstream's `keys` (more than one default keystroke). */
  defaultKeys?: readonly string[];
  /** Upstream's `show_if`: whether the item is in the menu at all. */
  showIf?: (state: GridActionState) => boolean;
  /** Upstream's `enable_if`. */
  enabled: (state: GridActionState) => boolean;
  /** Upstream's `check_if`, for a checkmark (`Show All Cells`, a preset). */
  checked?: (state: GridActionState) => boolean;
  /** A menu generator rather than a command (Delete Template). */
  menuGenerator?: boolean;
}

/** The six cell steps, in upstream's `CELL_STEPS` order, with upstream's
 * titles and keymap titles (`actions.py:3390-3437`). */
const CELL_STEP_ACTIONS: GridActionDef[] = [
  {
    id: "grid.step.bigger",
    upstreamKey: "Make Cell Bigger",
    title: "Bigger",
    keymapTitle: "Make Cell Bigger",
    icon: "grid-cell-bigger",
    showIf: (state) => state.view.isGridCellSizable,
    enabled: (state) => state.steppable("bigger"),
  },
  {
    id: "grid.step.smaller",
    upstreamKey: "Make Cell Smaller",
    title: "Smaller",
    keymapTitle: "Make Cell Smaller",
    icon: "grid-cell-smaller",
    showIf: (state) => state.view.isGridCellSizable,
    enabled: (state) => state.steppable("smaller"),
  },
  {
    id: "grid.step.wider",
    upstreamKey: "Make Cell Wider",
    title: "Wider",
    keymapTitle: "Make Cell Wider",
    icon: "grid-cell-wider",
    // `is_grid_cell_shapable`: a Fixed Grid, and the cells sizable.
    showIf: (state) => state.view.isGridCellSizable,
    enabled: (state) => state.steppable("wider"),
  },
  {
    id: "grid.step.narrower",
    upstreamKey: "Make Cell Narrower",
    title: "Narrower",
    keymapTitle: "Make Cell Narrower",
    icon: "grid-cell-narrower",
    showIf: (state) => state.view.isGridCellSizable,
    enabled: (state) => state.steppable("narrower"),
  },
  {
    id: "grid.step.taller",
    upstreamKey: "Make Cell Taller",
    title: "Taller",
    keymapTitle: "Make Cell Taller",
    icon: "grid-cell-taller",
    showIf: (state) => state.view.isGridCellSizable,
    enabled: (state) => state.steppable("taller"),
  },
  {
    id: "grid.step.shorter",
    upstreamKey: "Make Cell Shorter",
    title: "Shorter",
    keymapTitle: "Make Cell Shorter",
    icon: "grid-cell-shorter",
    showIf: (state) => state.view.isGridCellSizable,
    enabled: (state) => state.steppable("shorter"),
  },
];

/** The six built-in presets, in upstream's order (`actions.py:3438-3485`). */
const TEMPLATE_ACTIONS: GridActionDef[] = [
  ["1 + 2", "grid-template-1-2"],
  ["1 + 3", "grid-template-1-3"],
  ["1 + 5", "grid-template-1-5"],
  ["1 + 7", "grid-template-1-7"],
  ["1 + 12", "grid-template-1-12"],
  ["2 + 8", "grid-template-2-8"],
].map(([name, icon]) => ({
  id: `grid.template.${name.replace(/ \+ /g, "-")}`,
  upstreamKey: `Grid Template ${name}`,
  title: name,
  keymapTitle: `Template ${name}`,
  icon,
  enabled: () => true,
  // The grid is this preset: its size and its big cells, from the module's own
  // table (no second copy of the six live here).
  checked: (state) => isPreset(state, name),
}));

/** Whether the grid is this preset, by the module's own table. */
export function isPreset(state: GridActionState, name: string): boolean {
  const preset = state.builtIns.find((template) => template.name === name);
  return preset !== undefined && isPresetShape(state.view.templateNow, preset);
}

/** Every action of the feature, in upstream's menu order. */
export const GRID_ACTIONS: readonly GridActionDef[] = [
  ...CELL_STEP_ACTIONS,
  {
    id: "grid.resetSizes",
    upstreamKey: "Reset Sizes",
    title: "Reset Sizes",
    icon: "reset",
    showIf: (state) => state.view.isFixed,
    enabled: (state) => state.view.isGridSized,
  },
  {
    id: "grid.resetCellSize",
    upstreamKey: "Reset Cell Size",
    title: "Reset Size",
    keymapTitle: "Reset Cell Size",
    icon: "reset",
    showIf: (state) => state.view.isGridCellSizable,
    enabled: (state) => state.view.isGridSized,
  },
  {
    id: "grid.chooseSize",
    upstreamKey: "Choose Size…",
    title: "Choose Size…",
    keymapTitle: "Fixed Grid",
    icon: "grid",
    enabled: () => true,
    checked: (state) => state.view.isFixedCustom,
  },
  {
    id: "grid.gridSize",
    upstreamKey: "Grid Size: %v",
    title: "Grid Size",
    keymapTitle: "Set Grid Size",
    icon: "grid-size",
    showIf: (state) => state.view.isFixed,
    enabled: () => true,
  },
  ...TEMPLATE_ACTIONS,
  {
    id: "grid.showAllCells",
    upstreamKey: "Show All Cells",
    title: "Show All Cells",
    icon: "grid-show-all",
    showIf: (state) => state.view.isFixed,
    enabled: () => true,
    checked: (state) => state.preallocate,
  },
  {
    id: "grid.edit",
    upstreamKey: "Edit Grid",
    title: "Edit Grid",
    icon: "grid-edit",
    enabled: (state) => !state.isSingleMode,
  },
  {
    id: "grid.saveTemplate",
    upstreamKey: "Save Grid Template",
    title: "Save as Template…",
    keymapTitle: "Save Grid as Template",
    icon: "add",
    enabled: (state) => state.view.canSave,
  },
  {
    id: "grid.deleteTemplate",
    upstreamKey: "Delete Grid Template",
    title: "Delete Template",
    icon: "trash",
    enabled: (state) => state.view.own.length > 0,
    menuGenerator: true,
  },
  {
    id: "grid.undo",
    upstreamKey: "Undo Grid Change",
    title: "Undo",
    keymapTitle: "Undo Grid Change",
    icon: "grid-undo",
    defaultKey: "mod+z",
    enabled: (state) => state.undoable,
  },
  {
    id: "grid.redo",
    upstreamKey: "Redo Grid Change",
    title: "Redo",
    keymapTitle: "Redo Grid Change",
    icon: "grid-redo",
    defaultKeys: ["mod+y", "mod+shift+z"],
    enabled: (state) => state.redoable,
  },
  {
    id: "grid.snapLines",
    upstreamKey: "Snap Lines",
    title: "Snap Lines",
    keymapTitle: "Snap Lines",
    icon: "snap",
    enabled: () => true,
    checked: (state) => state.gridLineSnap,
  },
  {
    id: "grid.showGridLines",
    upstreamKey: "Show grid lines on hover",
    title: "Show grid lines on hover",
    icon: "empty",
    enabled: () => true,
    checked: (state) => state.showGridLines,
  },
  {
    id: "grid.fitLines",
    upstreamKey: "Fit Lines to Videos",
    title: "Fit Lines to Videos",
    icon: "grid-fit-lines",
    showIf: (state) => state.view.isFixed,
    enabled: () => true,
  },
  {
    id: "grid.resetLines",
    upstreamKey: "Reset Lines",
    title: "Reset Lines",
    icon: "grid-reset-lines",
    showIf: (state) => state.view.isFixed,
    enabled: () => true,
  },
];

/** An action by id. */
export function gridAction(id: string): GridActionDef | undefined {
  return GRID_ACTIONS.find((action) => action.id === id);
}

/** Every action a default key binds (`grid.undo`, `grid.redo`). */
export function gridDefaultBindings(): { id: string; keys: string[] }[] {
  return GRID_ACTIONS.filter(
    (action) => action.defaultKey !== undefined || action.defaultKeys !== undefined,
  ).map((action) => ({
    id: action.id,
    keys: action.defaultKeys !== undefined ? [...action.defaultKeys] : [action.defaultKey ?? ""],
  }));
}
