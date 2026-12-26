// The grid's menus, built from upstream's own entries (P3.2, issue #26).
//
// Upstream's Fixed Grid menu (`params/actions.py:3189-3520`) is, in order: the
// size dialog, the six presets, the user's own templates inline, Save as
// Template…, the Delete Template submenu; and the grid's own menu holds the
// cell steps, Reset Sizes, Show All Cells and Edit Grid. These builders answer
// the same lists as data — `{ title, icon, checked, enabled, command }` — so a
// menu, a context menu and a toolbar can all draw them and a test can assert
// exactly what a state offers.
//
// The two checkmark rules are upstream's, and both are load-bearing:
//
// - a preset (or an own template) is checked when the grid **is** it: its size
//   and its big cells (`is_grid_template`/`is_own_grid_template`);
// - the cell steps are `enabled` by `is_grid_cell_steppable` — the grid's own
//   "is there room" search, not an increment — and `shown` only when
//   `is_grid_cell_sizable` (and, for the four that are not both ways,
//   `is_grid_cell_shapable`, which is the same thing in a Fixed grid).

import type { GridTemplatesController } from "./gridTemplateController";
import { isPresetShape, mergeSpan } from "./gridStructure";
import type {
  BuiltInTemplate,
  CellStep,
  GridSession,
  GridStateView,
  MergeDirection,
  OwnTemplate,
  TemplateMenuItem,
} from "./types";

/** One row of a menu. */
export interface GridMenuItem {
  /** A stable id for a test (`grid.template.1 + 2`, `grid.step.bigger`). */
  id: string;
  /** What it says. */
  title: string;
  /** Upstream's icon name. */
  icon: string;
  /** A checkmark, when it has one (`undefined` for a command). */
  checked?: boolean;
  /** A radio-style choice (one of the presets, one of the sizes). */
  isChoice?: boolean;
  /** Whether it can be chosen. */
  enabled: boolean;
  /** The rule or the section, which runs nothing. */
  separator?: boolean;
}

/** The Fixed Grid submenu: sizes, presets, the user's own, saving, deleting. */
export function fixedGridMenu(
  view: GridStateView,
  builtIns: readonly BuiltInTemplate[],
  options: { canSave?: boolean } = {},
): GridMenuItem[] {
  const items: GridMenuItem[] = [
    {
      id: "grid.chooseSize",
      title: "Choose Size…",
      icon: "grid",
      isChoice: true,
      checked: view.isFixedCustom,
      enabled: true,
    },
    { id: "grid.separator.templates", title: "---", icon: "empty", separator: true, enabled: false },
  ];

  for (const preset of builtIns) {
    items.push({
      id: `grid.template.${preset.name}`,
      title: preset.name,
      icon: presetIcon(preset.name),
      isChoice: true,
      checked: isPresetShape(view.templateNow, preset),
      enabled: true,
    });
  }

  if (view.own.length > 0) {
    items.push({
      id: "grid.separator.own",
      title: "---",
      icon: "empty",
      separator: true,
      enabled: false,
    });
    for (const own of view.own) {
      items.push({
        id: `grid.own.${own.index ?? own.name}`,
        title: own.name,
        icon: ownTemplateIcon(own),
        isChoice: true,
        enabled: true,
      });
    }
  }

  items.push(
    {
      id: "grid.separator.save",
      title: "---",
      icon: "empty",
      separator: true,
      enabled: false,
    },
    {
      id: "grid.saveTemplate",
      title: "Save as Template…",
      icon: "add",
      enabled: options.canSave ?? view.canSave,
    },
  );

  const deleteMenu = deleteTemplateMenu(view);
  if (deleteMenu.length > 0) {
    items.push({
      id: "grid.deleteTemplate",
      title: "Delete Template",
      icon: "trash",
      enabled: true,
    });
  }

  return items;
}

/** The Delete Template submenu: one row each, then the rule and Delete All
 * (upstream's `menu_generator_delete_grid_template`). */
export function deleteTemplateMenu(view: GridStateView): GridMenuItem[] {
  const items: GridMenuItem[] = view.own.map((own) => ({
    id: `grid.delete.${own.index ?? own.name}`,
    title: own.name,
    icon: ownTemplateIcon(own),
    enabled: true,
  }));

  // With one, deleting it is deleting all.
  if (view.own.length > 1) {
    items.push(
      { id: "grid.separator.deleteAll", title: "---", icon: "empty", separator: true, enabled: false },
      { id: "grid.deleteAll", title: "Delete All", icon: "trash", enabled: true },
    );
  }

  return items;
}

/** The Cell Size submenu: the six steps and Reset Size. */
export function cellSizeMenu(
  view: GridStateView,
  steppable: (step: CellStep) => boolean,
): GridMenuItem[] {
  const titles: [CellStep, string, string][] = [
    ["bigger", "Bigger", "grid-cell-bigger"],
    ["smaller", "Smaller", "grid-cell-smaller"],
    ["wider", "Wider", "grid-cell-wider"],
    ["narrower", "Narrower", "grid-cell-narrower"],
    ["taller", "Taller", "grid-cell-taller"],
    ["shorter", "Shorter", "grid-cell-shorter"],
  ];

  if (!view.isGridCellSizable) return [];

  return titles.map(([step, title, icon]) => ({
    id: `grid.step.${step}`,
    title,
    icon,
    enabled: steppable(step),
  }));
}

/** The Edit Grid menu: the cell operations a Fixed grid gives a cell. */
export function editGridMenu(
  session: GridSession,
  activeId: string | null,
  canMerge: (videoId: string, direction: MergeDirection) => boolean,
  canSplit: (videoId: string) => boolean,
): GridMenuItem[] {
  const videoId = activeId ?? "";
  const hasCell = (session.grid_state.cells ?? []).some((cell) => cell.video_id === videoId);
  if (!hasCell) return [];

  const items: GridMenuItem[] = [
    {
      id: "grid.merge.right",
      title: "Merge Right",
      icon: "grid-merge-right",
      enabled: canMerge(videoId, "right"),
    },
    {
      id: "grid.merge.down",
      title: "Merge Down",
      icon: "grid-merge-down",
      enabled: canMerge(videoId, "down"),
    },
    {
      id: "grid.split",
      title: "Split Cell",
      icon: "grid-split",
      enabled: canSplit(videoId),
    },
  ];
  return items;
}

/** Fixed grid sizes offered as plain choices: the two everyone expects. */
export const SIZE_PRESETS: { rows: number; cols: number }[] = [
  { rows: 1, cols: 1 },
  { rows: 2, cols: 2 },
  { rows: 3, cols: 3 },
  { rows: 4, cols: 4 },
];

/** A built-in's icon, as upstream names it (`grid-template-1-2`). */
export function presetIcon(name: string): string {
  return `grid-template-${name.replace(/ \+ /g, "-")}`;
}

/** An own template's icon: the module's own tag (`icon:3x2:1`), turned into a
 * name this app's icon set can draw. The tag is the oracle's, so the module's
 * menu JSON and this menu agree on which template is which. */
export function ownTemplateIcon(own: OwnTemplate | TemplateMenuItem): string {
  if ("icon" in own && typeof own.icon === "string") {
    const tag = own.icon;
    const match = /^icon:(\d+)x(\d+):(\d+)$/.exec(tag);
    if (match) return match[3] === "0" ? "grid" : "grid-template";
    return tag;
  }
  return "grid";
}

/** Whether a cell can be merged at all (a helper for a UI that has a session
 * but not the controller). */
export function isMergeable(
  session: GridSession,
  videoId: string,
  direction: MergeDirection,
): boolean {
  return mergeSpan(session.grid_state, videoId, direction) !== null;
}

/** The controller's own checks, as one object a menu can read. */
export function menuState(controller: GridTemplatesController) {
  return {
    view: controller.view(),
    builtIns: controller.builtIns(),
    canSave: controller.view().canSave,
    steppable: (step: CellStep) => controller.canStep(controller.session().active_id, step),
    canMerge: (videoId: string, direction: MergeDirection) =>
      controller.canMerge(videoId, direction),
    canSplit: (videoId: string) => controller.canSplit(videoId),
  };
}
