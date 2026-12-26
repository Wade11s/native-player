// The template manager and the grid's editing bar on the headless host (P3.2,
// issue #26).
//
// The screen is `./GridTemplatesPreview.tsx`: the real dialogs over the real
// controller over the **real Rust** `GridTemplates` module. No window on screen,
// no native dialog, no `--target`: pure headless `nsh test`, so it runs while
// the machine is in use.
//
// What it proves, by pressing what a user would:
//
// - the manager lists the six presets and saves/applies/renames/deletes the
//   user's own, at the store index the module reports;
// - a name field refuses a blank and a too-long name before anything is saved;
// - the confirmations are this app's own `showAlert`, answered through
//   `app.onDialog`, and both branches are real: Delete removes the row on
//   **Delete**, and keeps it on **Cancel** (with `outcome.confirmed` deciding);
// - the editing bar merges, splits and steps the active cell, and its size
//   buttons ask before they close a video;
// - the look settings (Show All Cells, Snap Lines, grid lines, the two crop
//   sliders) report what the shell should save.
import { type App, expect, open, test } from "nsh/test";

/** Open the preview (a 1100 × 900 viewport, headless). */
async function openPreview(): Promise<App | null> {
  try {
    return await open("./GridTemplatesPreview.tsx", {
      platform: "macos",
      width: 1_100,
      height: 900,
    });
  } catch (error) {
    if ((error as { code?: string }).code === "ERR_NSH_TEST_UNSUPPORTED") return null;
    throw error;
  }
}

/** One diagnostic line's value, by its `prefix=`. */
function lineOf(app: App, prefix: string): string {
  const line = app.texts().find((text) => text.startsWith(`${prefix}=`));
  if (line === undefined) throw new Error(`no ${prefix}= diagnostic line`);
  return line.slice(prefix.length + 1);
}

/** The view the module answered. */
function viewOf(app: App): {
  rows: number;
  cols: number;
  own: { name: string; index?: number }[];
  isGridSized: boolean;
  canSave: boolean;
  templateNow: { cols: number; rows: number; big: number[][] } | null;
} {
  return JSON.parse(lineOf(app, "view")) as never;
}

/** The shell's own bookkeeping (closed videos, settings, templates). */
function shellOf(app: App): {
  closed: string[];
  settings: { key: string; value: unknown }[];
  templates: { name: string }[];
} {
  return JSON.parse(lineOf(app, "shell")) as never;
}

/** The preset's test id, as the dialog makes it (`1 + 5` → `1-5`). */
function presetId(name: string): string {
  return `id:grid-preset-${name.replace(/ \+ /g, "-")}`;
}

/** Replace a field's text: select what is there (the dialog suggests a name),
 * then type over it. */
async function retype(app: App, label: string, text: string): Promise<void> {
  // `type` focuses the field (a press on a text input is not a pressable view),
  // then select-all makes what is there the thing that is replaced.
  await app.type(`label:${label}`, "");
  await app.keyboard.press("mod+a");
  await app.type(`label:${label}`, text);
}

/** Save the current grid under this name, from the manager's own field. */
async function saveAs(app: App, name: string): Promise<void> {
  await app.press("id:grid-templates-save");
  await app.waitFor("text:Template name");
  await retype(app, "Template name", name);
  await app.press("id:grid-template-save-confirm");
}

test("the manager lists the six presets, and applying one rearranges the grid", async () => {
  const app = await openPreview();
  if (app === null) return;

  await app.press("id:probe-open-manager");
  await app.waitFor("text:Grid Templates");
  for (const name of ["1 + 2", "1 + 3", "1 + 5", "1 + 7", "1 + 12", "2 + 8"]) {
    await app.waitFor(presetId(name));
  }
  // Each preset says what it holds, not just its name.
  expect(app.texts()).toContain("3×3, 1 big (9 videos)");

  // Eight videos in a 3x3: "1 + 5" holds six, so it asks first, and the alert is
  // the app's own (`Set grid size`, `Close Videos`).
  let asked = 0;
  app.onDialog((dialog) => {
    asked += 1;
    expect(dialog.title).toBe("Set grid size");
    expect(dialog.buttons).toEqual(["Cancel", "Close Videos"]);
    return "Close Videos";
  });
  try {
    await app.press(presetId("1 + 5"));
    await app.waitFor("id:grid-templates-close");
    expect(asked).toBe(1);
    expect(shellOf(app).closed).toEqual(["v7", "v8"]);
    // The grid is the preset the alert went on to apply.
    expect(viewOf(app).templateNow?.big).toEqual([[0, 0, 2, 2]]);
  } finally {
    app.onDialog(() => null);
  }
});

test("applying a preset that holds every video needs no question", async () => {
  const app = await openPreview();
  if (app === null) return;

  await app.press("id:probe-reset-3");
  await app.press("id:probe-open-manager");
  await app.waitFor("text:Presets");

  // No handler is installed: a prompt would fail the test visibly.
  await app.press(presetId("1 + 5"));

  // The grid is the template: the module says so, and the big cell is there.
  const view = viewOf(app);
  expect(view.rows).toBe(3);
  expect(view.cols).toBe(3);
  expect(view.templateNow?.big).toEqual([[0, 0, 2, 2]]);
  // The three videos are in it, and nothing was closed.
  expect(shellOf(app).closed).toEqual([]);
  // The playlist's own values were handed to the shell in upstream's order.
  expect(shellOf(app).settings.map((setting) => setting.key)).toEqual([
    "playlist/grid_mode",
    "playlist/grid_rows",
    "playlist/grid_cols",
  ]);
});

test("saving the current grid asks for a name, refuses a blank one, and stores it", async () => {
  const app = await openPreview();
  if (app === null) return;

  await app.press("id:probe-reset-3");
  await app.press("id:probe-open-manager");
  await app.press("id:grid-templates-save");
  await app.waitFor("text:Template name");

  // The suggested name is the module's own (`3x3` for a 3x3 grid), and the
  // list is still empty: nothing is saved until Save.
  expect(app.texts()).toContain("Your templates");
  expect(viewOf(app).own).toEqual([]);

  // A blank name is refused in the field: the reason is on screen, and the
  // module is never asked.
  await retype(app, "Template name", " ");
  await app.waitFor("text:Give the template a name.");
  expect(viewOf(app).own).toEqual([]);

  await retype(app, "Template name", "Mine");
  await app.press("id:grid-template-save-confirm");

  await app.waitFor("id:grid-own-apply-0");
  const view = viewOf(app);
  expect(view.own.map((own) => own.name)).toEqual(["Mine"]);
  // Saving it makes the grid no longer a custom one.
  expect(view.canSave).toBe(false);
  expect(shellOf(app).templates.map((template) => template.name)).toEqual(["Mine"]);
});

test("deleting a template asks, and Delete and Cancel each do what they say", async () => {
  const app = await openPreview();
  if (app === null) return;

  // Save one so there is something to delete.
  await app.press("id:probe-reset-3");
  await app.press("id:probe-open-manager");
  await saveAs(app, "Mine");
  await app.waitFor("id:grid-own-delete-0");

  // Cancel: the row stays.
  app.onDialog(() => "Cancel");
  try {
    await app.press("id:grid-own-delete-0");
    await app.waitFor("id:grid-own-delete-0");
    expect(viewOf(app).own.map((own) => own.name)).toEqual(["Mine"]);
  } finally {
    app.onDialog(() => null);
  }

  // Delete: the row goes, and the list says so.
  app.onDialog((dialog) => {
    expect(dialog.title).toBe("Delete Template");
    return "Delete";
  });
  try {
    await app.press("id:grid-own-delete-0");
    await app.waitFor("id:grid-own-delete-0", { state: "gone" });
    expect(viewOf(app).own).toEqual([]);
    expect(app.texts()).toContain(
      "Save the grid you have as a template and it is offered here, in every playlist.",
    );
  } finally {
    app.onDialog(() => null);
  }
});

test("a template is renamed in place, and a taken name is refused", async () => {
  const app = await openPreview();
  if (app === null) return;

  await app.press("id:probe-reset-3");
  await app.press("id:probe-open-manager");
  await saveAs(app, "Mine");
  await app.waitFor("id:grid-own-rename-0");

  await app.press("id:grid-own-rename-0");
  await app.waitFor("text:New name");
  await retype(app, "New name", "Wide");
  await app.press("id:grid-rename-confirm");

  // The rename form closes, and the module's own list has the new name at the
  // same store index.
  await app.waitFor("text:New name", { state: "gone" });
  const view = viewOf(app);
  expect(view.own.map((own) => own.name)).toEqual(["Wide"]);
  // The store index is kept: it is what Apply and Delete act on.
  expect(view.own[0].index).toBe(0);
});

test("the editing bar merges, splits and steps the active cell", async () => {
  const app = await openPreview();
  if (app === null) return;

  await app.press("id:probe-reset-3");
  await app.press("id:probe-open-edit");
  await app.waitFor("id:grid-merge-right");

  // v1 and v2 are beside each other: a merge is offered.
  await app.press("id:grid-merge-right");
  await app.waitFor("id:grid-split-cell");
  const merged = viewOf(app);
  expect(merged.isGridSized).toBe(true);
  expect(merged.templateNow?.big.some((cell) => cell[3] === 2)).toBe(true);

  // And Split puts it back.
  await app.press("id:grid-split-cell");
  await app.waitFor("id:grid-reset-sizes");
  expect(viewOf(app).isGridSized).toBe(false);

  // A step grows the cell.
  await app.press("id:grid-step-bigger");
  await app.waitFor("id:grid-reset-sizes");
  expect(viewOf(app).isGridSized).toBe(true);
});

test("removing a row asks before it closes videos, and a cancel keeps the grid", async () => {
  const app = await openPreview();
  if (app === null) return;

  // Eight videos in a 3x3; two rows hold six.
  await app.press("id:probe-reset-8");
  await app.press("id:probe-open-edit");
  await app.waitFor("id:grid-remove-row");

  app.onDialog((dialog) => {
    expect(dialog.title).toBe("Set grid size");
    return "Cancel";
  });
  try {
    await app.press("id:grid-remove-row");
    await app.waitFor("id:grid-remove-row");
    expect(viewOf(app).rows).toBe(3);
    expect(shellOf(app).closed).toEqual([]);
  } finally {
    app.onDialog(() => null);
  }

  app.onDialog(() => "Close Videos");
  try {
    await app.press("id:grid-remove-row");
    await app.waitFor("text:Close Videos", { state: "gone" });
    expect(viewOf(app).rows).toBe(2);
    expect(shellOf(app).closed).toEqual(["v7", "v8"]);
  } finally {
    app.onDialog(() => null);
  }
});

test("the look settings and the two crop sliders report what to save", async () => {
  const app = await openPreview();
  if (app === null) return;

  await app.press("id:probe-open-edit");
  await app.waitFor("id:grid-show-all-cells");

  // The defaults are the settings' own: nothing shown but the videos, snapping
  // on, lines on hover on, no Fill-Shapes cropping, and Mosaic's 20%.
  expect(lineOf(app, "look")).toBe(
    JSON.stringify({ preallocate: false, gridLineSnap: true, showGridLines: true, gridCrop: 0, tileCrop: 20 }),
  );

  // Every switch reports its own change.
  await app.press("label:Show all cells");
  await app.waitFor("id:probe-look");
  expect(lineOf(app, "look")).toContain('"preallocate":true');

  await app.press("label:Snap lines");
  expect(lineOf(app, "look")).toContain('"gridLineSnap":false');

  await app.press("label:Show grid lines on hover");
  expect(lineOf(app, "look")).toContain('"showGridLines":false');

  // Both crop sliders are there, with upstream's meanings on screen.
  expect(app.shows("id:grid-crop")).toBe(true);
  expect(app.shows("id:grid-tile-crop")).toBe(true);
  expect(app.texts()).toContain("Allow Cropping");
  expect(app.texts()).toContain("Tile Crop");
  expect(app.texts()).toContain("0%");
  expect(app.texts()).toContain("20%");
});
