// The grid's actions and menus against upstream's table (P3.2, issue #26).
//
// The parity rules this file pins are the ones a reviewer would otherwise have
// to re-read `actions.py` for:
//
// - **only two actions come with a default key**, and they are upstream's:
//   Undo Grid Change (`Ctrl+Z` → `mod+z`) and Redo Grid Change (`Ctrl+Y`,
//   `Ctrl+Shift+Z` → `mod+y`, `mod+shift+z`). Every cell step, every preset and
//   every other command has none — upstream gives none, and inventing one is
//   the mistake this test exists to prevent.
// - **the titles are upstream's**, character for character, including the
//   ellipsis on `Save as Template…` and the lowercase `Show grid lines on
//   hover`.
// - **the menus are upstream's lists**: the Fixed Grid menu's order, the own
//   templates inline, the rule before Delete All only when there is more than
//   one, and the Cell Size menu only where the cells can be sized.
import { expect, test } from "nsh/test";
import { GridTemplates } from "player-core";

import {
  GRID_ACTIONS,
  gridAction,
  gridDefaultBindings,
  isPreset,
  type GridActionState,
} from "./gridTemplateActions";
import {
  cellSizeMenu,
  deleteTemplateMenu,
  editGridMenu,
  fixedGridMenu,
  presetIcon,
} from "./gridTemplateMenus";
import { createRustGridTemplatePort } from "./gridTemplateBridge";
import type { BuiltInTemplate, GridSession, GridStateView } from "./types";

const TARGET_ONLY_ERROR = "is not available in the test file under --target";

function moduleReachable(): boolean {
  try {
    GridTemplates.builtInTemplates();
    return true;
  } catch (error) {
    expect(String(error)).toContain(TARGET_ONLY_ERROR);
    return false;
  }
}

/** A 3x3 Fixed grid with `videos` videos, and `big` at its top left. */
function session(videos: number, big = false): GridSession {
  const cells = Array.from({ length: videos }, (_, index) => ({
    video_id: `v${index + 1}`,
    row: Math.floor(index / 3),
    col: index % 3,
    rowspan: big && index === 0 ? 2 : 1,
    colspan: big && index === 0 ? 2 : 1,
  }));
  const ids = cells.map((cell) => cell.video_id);
  return {
    grid_state: { mode: "fixed", rows: 3, cols: 3, cells, video_order: ids },
    is_fixed: true,
    mode: "fixed",
    video_ids: ids,
    flow_order: ids,
    active_id: ids[0] ?? null,
    templates: [],
  };
}

function viewOf(sessionValue: GridSession): GridStateView {
  return createRustGridTemplatePort().state(sessionValue);
}

function presets(): BuiltInTemplate[] {
  return createRustGridTemplatePort().builtIns();
}

function actionState(overrides: Partial<GridActionState> = {}): GridActionState {
  return {
    view: {
      isFixed: true,
      isFixedCustom: true,
      canSave: true,
      isGridSized: false,
      isGridCellSizable: true,
      rows: 3,
      cols: 3,
      preallocate: false,
      templateNow: { cols: 3, rows: 3, big: [] },
      own: [],
      ownMenu: [],
      deleteMenu: [],
    },
    activeId: "v1",
    isSingleMode: false,
    preallocate: false,
    builtIns: [],
    undoable: false,
    redoable: false,
    showGridLines: true,
    gridLineSnap: true,
    steppable: () => false,
    canResize: () => true,
    ...overrides,
  };
}

test("only the grid's undo and redo come with a key, and they are upstream's", () => {
  const bindings = gridDefaultBindings();

  expect(bindings).toEqual([
    { id: "grid.undo", keys: ["mod+z"] },
    { id: "grid.redo", keys: ["mod+y", "mod+shift+z"] },
  ]);

  // Nothing else binds anything: a step, a preset, a size or a save with a
  // default key would be a shortcut upstream does not have.
  for (const action of GRID_ACTIONS) {
    if (action.id === "grid.undo" || action.id === "grid.redo") continue;
    expect(action.defaultKey ?? null).toBeNull();
    expect(action.defaultKeys ?? null).toBeNull();
  }
});

test("the titles are upstream's, character for character", () => {
  const titles = GRID_ACTIONS.map((action) => action.title);

  for (const title of [
    "Bigger",
    "Smaller",
    "Wider",
    "Narrower",
    "Taller",
    "Shorter",
    "Reset Sizes",
    "Reset Size",
    "Choose Size…",
    "Show All Cells",
    "Edit Grid",
    "Save as Template…",
    "Delete Template",
    "Undo",
    "Redo",
    "Snap Lines",
    "Show grid lines on hover",
    "Fit Lines to Videos",
    "Reset Lines",
  ]) {
    expect(titles).toContain(title);
  }

  // Upstream's keymap titles, which the keymap editor shows.
  expect(gridAction("grid.undo")?.keymapTitle).toBe("Undo Grid Change");
  expect(gridAction("grid.redo")?.keymapTitle).toBe("Redo Grid Change");
  expect(gridAction("grid.saveTemplate")?.keymapTitle).toBe("Save Grid as Template");
  expect(gridAction("grid.chooseSize")?.keymapTitle).toBe("Fixed Grid");
  expect(gridAction("grid.gridSize")?.keymapTitle).toBe("Set Grid Size");
  expect(gridAction("grid.step.bigger")?.keymapTitle).toBe("Make Cell Bigger");

  // The six presets are actions of their own, with upstream's names.
  for (const [name, icon] of [
    ["1 + 2", "grid-template-1-2"],
    ["1 + 3", "grid-template-1-3"],
    ["1 + 5", "grid-template-1-5"],
    ["1 + 7", "grid-template-1-7"],
    ["1 + 12", "grid-template-1-12"],
    ["2 + 8", "grid-template-2-8"],
  ]) {
    const action = GRID_ACTIONS.find((entry) => entry.upstreamKey === `Grid Template ${name}`);
    expect(action?.title).toBe(name);
    expect(action?.icon).toBe(icon);
    expect(presetIcon(name)).toBe(icon);
    expect(action?.keymapTitle).toBe(`Template ${name}`);
  }
});

test("the enable rules are upstream's predicates", () => {
  // A step is only offered where the grid answers there is room.
  expect(gridAction("grid.step.bigger")?.enabled(actionState())).toBe(false);
  expect(
    gridAction("grid.step.bigger")?.enabled(actionState({ steppable: (step) => step === "bigger" })),
  ).toBe(true);

  // Show All Cells is a checkmark on `playlist/grid_preallocate`.
  expect(gridAction("grid.showAllCells")?.checked?.(actionState())).toBe(false);
  expect(gridAction("grid.showAllCells")?.checked?.(actionState({ preallocate: true }))).toBe(true);

  // Snap Lines and Show grid lines are checkmarks on their settings.
  expect(gridAction("grid.snapLines")?.checked?.(actionState({ gridLineSnap: false }))).toBe(false);
  expect(
    gridAction("grid.showGridLines")?.checked?.(actionState({ showGridLines: false })),
  ).toBe(false);

  // Edit Grid is not offered in Single Mode.
  expect(gridAction("grid.edit")?.enabled(actionState({ isSingleMode: true }))).toBe(false);
  expect(gridAction("grid.edit")?.enabled(actionState())).toBe(true);

  // Save as Template… needs a grid no template is.
  expect(
    gridAction("grid.saveTemplate")?.enabled(
      actionState({ view: { ...actionState().view, canSave: false } }),
    ),
  ).toBe(false);

  // Undo and Redo follow the shell's own history.
  expect(gridAction("grid.undo")?.enabled(actionState())).toBe(false);
  expect(gridAction("grid.undo")?.enabled(actionState({ undoable: true }))).toBe(true);

  // Reset Sizes needs a sized grid.
  expect(
    gridAction("grid.resetSizes")?.enabled(
      actionState({ view: { ...actionState().view, isGridSized: true } }),
    ),
  ).toBe(true);
});

test("a preset is checked only when the grid is it", () => {
  if (!moduleReachable()) return;
  const builtIns = presets();

  const onePlusFive = viewOf(session(3));
  expect(onePlusFive.templateNow).not.toBeNull();
  expect(isPreset(actionState({ view: onePlusFive, builtIns }), "1 + 5")).toBe(false);

  const applied = viewOf(session(6, true));
  expect(isPreset(actionState({ view: applied, builtIns }), "1 + 5")).toBe(true);
  expect(isPreset(actionState({ view: applied, builtIns }), "1 + 2")).toBe(false);
});

test("the Fixed Grid menu is upstream's list, in order", () => {
  if (!moduleReachable()) return;
  const view = viewOf(session(4));
  const menu = fixedGridMenu(view, presets());

  expect(menu[0].title).toBe("Choose Size…");
  expect(menu[1].separator).toBe(true);
  expect(menu.slice(2, 8).map((item) => item.title)).toEqual([
    "1 + 2",
    "1 + 3",
    "1 + 5",
    "1 + 7",
    "1 + 12",
    "2 + 8",
  ]);
  // No own templates, so no own section: the next rows are Save as Template…
  // (with its rule above it) and, once there is one to delete, its row.
  expect(menu.map((item) => item.title)).toContain("Save as Template…");
  expect(menu.map((item) => item.title)).not.toContain("Delete Template");
  expect(menu.filter((item) => item.separator).length).toBeGreaterThanOrEqual(2);
});

test("the own templates are inline rows, and Delete All only with two", () => {
  if (!moduleReachable()) return;
  const one = viewOf({
    ...session(4),
    templates: [{ name: "Mine", cols: 2, rows: 2, big: [] }],
  });
  const two = viewOf({
    ...session(4),
    templates: [
      { name: "Mine", cols: 2, rows: 2, big: [] },
      { name: "Other", cols: 3, rows: 3, big: [[0, 0, 2, 2]] },
    ],
  });

  expect(one.own.map((own) => own.index)).toEqual([0]);
  expect(one.ownMenu.map((item) => item.title)).toEqual(["Mine"]);

  const oneDelete = deleteTemplateMenu(one);
  expect(oneDelete.map((item) => item.title)).toEqual(["Mine"]);

  const twoDelete = deleteTemplateMenu(two);
  expect(twoDelete.map((item) => item.title)).toEqual(["Mine", "Other", "---", "Delete All"]);
  expect(twoDelete[2].separator).toBe(true);

  // And the Fixed Grid menu gets them inline, then the Delete Template row.
  const menu = fixedGridMenu(two, presets());
  const titles = menu.map((item) => item.title);
  expect(titles).toContain("Mine");
  expect(titles).toContain("Other");
  expect(titles).toContain("Delete Template");
});

test("the Cell Size menu is offered only where the cells can be sized", () => {
  const sizable = actionState();
  const menu = cellSizeMenu(sizable.view, () => true);
  expect(menu.map((item) => item.title)).toEqual([
    "Bigger",
    "Smaller",
    "Wider",
    "Narrower",
    "Taller",
    "Shorter",
  ]);
  expect(menu.every((item) => item.enabled)).toBe(true);

  // One place: nothing to size.
  const onePlace = { ...sizable.view, rows: 1, cols: 1, isGridCellSizable: false };
  expect(cellSizeMenu(onePlace, () => true)).toEqual([]);

  // And only the steps the grid has room for are enabled.
  const mixed = cellSizeMenu(sizable.view, (step) => step === "bigger" || step === "taller");
  expect(mixed.filter((item) => item.enabled).map((item) => item.title)).toEqual([
    "Bigger",
    "Taller",
  ]);
});

test("the Edit Grid menu merges and splits the active cell", () => {
  const menu = editGridMenu(
    session(4),
    "v1",
    (_videoId, direction) => direction === "right",
    () => false,
  );

  expect(menu.map((item) => item.title)).toEqual(["Merge Right", "Merge Down", "Split Cell"]);
  expect(menu.map((item) => item.enabled)).toEqual([true, false, false]);

  // Nothing active, nothing offered.
  expect(editGridMenu(session(4), null, () => true, () => true)).toEqual([]);
  // An active video that has no cell (it was closed): nothing offered either.
  expect(editGridMenu(session(4), "gone", () => true, () => true)).toEqual([]);
});
