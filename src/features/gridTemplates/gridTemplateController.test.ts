// The template controller (P3.2, issue #26), over the real `player-core`
// module.
//
// The port is the compiled Rust one, so what these tests press is the
// production path: the controller's own rules — a question is asked and then
// the same command runs again, the shell's callbacks get the closed videos and
// the playlist values, a cancel changes nothing — around the module's answers.
import { expect, test } from "nsh/test";
import { GridTemplates } from "player-core";

import { createGridTemplatesController, templateAnimation } from "./gridTemplateController";
import { createRustGridTemplatePort } from "./gridTemplateBridge";
import type { ConfirmPrompt, GridSession, OwnTemplate, PlaylistSettingValue } from "./types";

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

/** A 3x3 Fixed grid with `videos` videos in its first places. */
function session(videos: number, templates: OwnTemplate[] = []): GridSession {
  const cells = Array.from({ length: videos }, (_, index) => ({
    video_id: `v${index + 1}`,
    row: Math.floor(index / 3),
    col: index % 3,
    rowspan: 1,
    colspan: 1,
  }));
  const ids = cells.map((cell) => cell.video_id);

  return {
    grid_state: {
      mode: "fixed",
      rows: 3,
      cols: 3,
      preallocate: false,
      cells,
      video_order: ids,
    },
    is_fixed: true,
    mode: "fixed",
    video_ids: ids,
    flow_order: ids,
    active_id: ids[0] ?? null,
    templates,
  };
}

/** A controller with every answer scripted and every side effect recorded. */
function controllerOf(
  videos: number,
  answers: boolean[] = [],
  templates: OwnTemplate[] = [],
) {
  const asked: ConfirmPrompt[] = [];
  const closed: string[] = [];
  const settings: PlaylistSettingValue[] = [];
  const saved: OwnTemplate[][] = [];

  const controller = createGridTemplatesController({
    port: createRustGridTemplatePort(),
    session: session(videos, templates),
    confirm: async (prompt) => {
      asked.push(prompt);
      return answers.shift() ?? false;
    },
    onTemplates: (next) => saved.push(next),
    onPlaylistSettings: (next) => settings.push(...next),
    onCloseVideos: (ids) => closed.push(...ids),
    reduceMotion: () => false,
  });

  return { controller, asked, closed, settings, saved };
}

test("a template that fits applies, and the shell is told what to save", async () => {
  if (!moduleReachable()) return;
  const { controller, asked, closed, settings, saved } = controllerOf(3);

  const changed = await controller.applyBuiltIn("1 + 5");

  expect(changed).toBe(true);
  expect(asked).toHaveLength(0);
  expect(closed).toHaveLength(0);
  expect(controller.view().rows).toBe(3);
  expect(controller.session().grid_state.cells?.[0].rowspan).toBe(2);
  // The playlist's own values, in upstream's order.
  expect(settings.map((setting) => setting.key)).toEqual([
    "playlist/grid_mode",
    "playlist/grid_rows",
    "playlist/grid_cols",
  ]);
  // Nothing closed, so no template written: the session's own are unchanged.
  expect(saved.every((list) => list.length === 0)).toBe(true);
});

test("the question is asked, then the command runs again: confirm closes the extra videos", async () => {
  if (!moduleReachable()) return;
  const { controller, asked, closed } = controllerOf(8, [true]);

  const changed = await controller.applyBuiltIn("1 + 5");

  expect(asked).toHaveLength(1);
  expect(asked[0].message).toBe("Close 2 videos?");
  expect(changed).toBe(true);
  expect(closed).toEqual(["v7", "v8"]);
  expect(controller.session().video_ids).toHaveLength(6);
  expect(controller.lastClosed()).toEqual(["v7", "v8"]);
});

test("a cancel leaves the grid, the videos and the settings alone", async () => {
  if (!moduleReachable()) return;
  const { controller, asked, closed, settings } = controllerOf(8, [false]);

  const changed = await controller.applyBuiltIn("1 + 5");

  expect(asked).toHaveLength(1);
  expect(changed).toBe(false);
  expect(closed).toHaveLength(0);
  expect(settings).toHaveLength(0);
  expect(controller.session().video_ids).toHaveLength(8);
  expect(controller.session().grid_state.cells).toHaveLength(8);
});

test("saving names the grid, refuses a blank name, and reports what it stored", async () => {
  if (!moduleReachable()) return;
  const { controller, saved } = controllerOf(4);

  // A blank name stops in the field, before the module is asked.
  expect(await controller.saveCurrent("   ")).toBe(false);
  expect(controller.error()).toBe("Give the template a name.");

  expect(await controller.saveCurrent("  Mine  ")).toBe(true);
  expect(controller.session().templates.map((template) => template.name)).toEqual(["Mine"]);
  expect(saved.at(-1)?.map((template) => template.name)).toEqual(["Mine"]);
  // Saving it makes the grid no longer a custom one.
  expect(controller.view().canSave).toBe(false);
});

test("a rename keeps the index and refuses a name another template has", async () => {
  if (!moduleReachable()) return;
  const templates: OwnTemplate[] = [
    { name: "A", cols: 2, rows: 2, big: [] },
    { name: "B", cols: 3, rows: 2, big: [[0, 0, 2, 2]] },
  ];
  const { controller, saved } = controllerOf(4, [], templates);

  expect(await controller.renameOwn(1, "A")).toBe(false);
  expect(controller.error()).toBe("There is a template “A” already.");

  expect(await controller.renameOwn(1, "Wide")).toBe(true);
  expect(controller.session().templates[0].name).toBe("A");
  expect(controller.session().templates[1].name).toBe("Wide");
  expect(controller.session().templates[1].cols).toBe(3);
  expect(saved.at(-1)?.map((template) => template.name)).toEqual(["A", "Wide"]);
});

test("deleting the last template asks, and clears the list", async () => {
  if (!moduleReachable()) return;
  const templates: OwnTemplate[] = [{ name: "A", cols: 2, rows: 2, big: [] }];
  const { controller, asked } = controllerOf(4, [true], templates);

  expect(await controller.deleteOwn(0)).toBe(true);
  expect(asked[0].message).toBe("Delete the template “A”?");
  expect(controller.session().templates).toEqual([]);
});

test("removing a row that would close videos asks, and a cancel keeps the size", async () => {
  if (!moduleReachable()) return;
  // Eight videos in a 3x3: two rows hold six, so two videos would go.
  const kept = controllerOf(8, [false]);

  expect(await kept.controller.removeRow()).toBe(false);
  expect(kept.asked[0].message).toBe("Close 2 videos?");
  expect(kept.controller.view().rows).toBe(3);
  expect(kept.controller.session().grid_state.cells).toHaveLength(8);

  const closed = controllerOf(8, [true]);
  expect(await closed.controller.removeRow()).toBe(true);
  expect(closed.closed.length).toBeGreaterThan(0);
  expect(closed.controller.view().rows).toBe(2);
});

test("adding a row or a column never asks, and a grid keeps one of each", async () => {
  if (!moduleReachable()) return;
  const { controller, asked } = controllerOf(4);

  expect(await controller.addRow()).toBe(true);
  expect(controller.view().rows).toBe(4);
  expect(await controller.addColumn()).toBe(true);
  expect(controller.view().cols).toBe(4);
  expect(asked).toHaveLength(0);

  // Down to one, then the buttons stop: a grid needs a row and a column.
  expect(await controller.removeRow()).toBe(true);
  expect(await controller.removeRow()).toBe(true);
  expect(await controller.removeRow()).toBe(true);
  expect(controller.view().rows).toBe(1);
  expect(await controller.removeRow()).toBe(false);
  expect(controller.notice()).toBe("A grid has at least one row.");
});

test("a merge needs a neighbour and room, and a split always comes back", async () => {
  if (!moduleReachable()) return;
  const { controller } = controllerOf(4);

  // v1 and v2 are beside each other: a 1x2.
  expect(controller.canMerge("v1", "right")).toBe(true);
  // Nothing below v1's row that lines up.
  expect(controller.canSplit("v1")).toBe(false);

  expect(await controller.mergeWith("v1", "right")).toBe(true);
  expect(controller.session().grid_state.cells?.[0].colspan).toBe(2);
  expect(controller.canSplit("v1")).toBe(true);

  expect(await controller.splitCell("v1")).toBe(true);
  expect(controller.session().grid_state.cells?.[0].colspan).toBe(1);
  expect(controller.view().isGridSized).toBe(false);
});

test("a cell step is offered by the grid's own answer, and reset undoes them", async () => {
  if (!moduleReachable()) return;
  const { controller } = controllerOf(4);

  expect(controller.canStep("v1", "bigger")).toBe(true);
  expect(controller.canStep("v1", "smaller")).toBe(false);

  expect(await controller.stepCell("v1", "bigger")).toBe(true);
  expect(controller.session().grid_state.cells?.[0].rowspan).toBe(2);
  expect(controller.view().isGridSized).toBe(true);

  expect(await controller.resetSizes()).toBe(true);
  expect(controller.session().grid_state.cells?.[0].rowspan).toBe(1);
});

test("a merge with no neighbour says so instead of failing silently", async () => {
  if (!moduleReachable()) return;
  const { controller } = controllerOf(4);

  // v3 is in the second row and the third is empty below it.
  expect(controller.canMerge("v3", "down")).toBe(false);
  expect(await controller.mergeWith("v3", "down")).toBe(false);
  expect(controller.notice()).toBe("There is no cell there to merge with.");
});

test("the cells rearrange in one motion, and not at all when motion is reduced", () => {
  expect(templateAnimation(false)).toBe(240);
  expect(templateAnimation(true)).toBe(0);
});
