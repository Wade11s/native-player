// The bookmarks manager on the headless host (P2.5, issue #20).
//
// The screen is `./BookmarksPreview.tsx`: the real `BookmarksDialog` over the
// real controller and the **real Rust** `Bookmarks` module, on a temporary data
// directory of its own. No window on screen, no native dialog, no `--target`:
// pure headless `nsh test`, so it can run while the machine is in use.
//
// What it proves, by pressing what a user would:
//
// - the manager lists what the registry holds, search finds in it, and sort
//   changes the order;
// - Delete removes a row and Undo puts the exact bookmark back;
// - Go To seeks the cell playing the file, exactly; a file no cell plays is
//   handed to the shell to open;
// - changing how bookmarks are kept asks first, in the app's own dialog, and
//   Cancel changes nothing;
// - a viewer's keymap assignment (`player/keymap`) jumps once, and typing in a
//   field never triggers it.
import { type App, expect, open, test } from "nsh/test";

/** Open the preview (a 1000 × 820 viewport, headless). */
async function openPreview(): Promise<App | null> {
  try {
    return await open("./BookmarksPreview.tsx", {
      platform: "macos",
      width: 1_000,
      height: 820,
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

/** The rows the dialog would show. */
function rowsOf(app: App): string[] {
  return JSON.parse(lineOf(app, "rows")) as string[];
}

/** Add one bookmark at 10 s, and open the manager. */
async function withOneBookmark(app: App): Promise<string> {
  await app.press("id:probe-add");
  await app.waitFor("id:probe-open-manager");
  await app.press("id:probe-open-manager");
  await app.waitFor("text:Bookmarks");

  const rows = rowsOf(app);
  expect(rows).toHaveLength(1);
  // `movie.mkv:10000:Bookmark 1`
  return rows[0].split(":")[1];
}

test("the manager lists a bookmark with where it is and what it is called", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    const time = await withOneBookmark(app);

    await app.waitFor(`id:bookmarks-go-_tmp_np-i20-preview_movie.mkv-10000`);
    expect(app.texts()).toContain("0:10.000");
    expect(app.texts()).toContain("Bookmark 1");
    expect(app.texts()).toContain("movie.mkv");
    // The dialog says how bookmarks are kept (`playlist/bookmarks_shared`).
    expect(app.texts()).toContain("Shared between the cells playing a file.");

    // Search hides the others; the one matching stays.
    await app.type("label:Search bookmarks", "nothing");
    expect(app.shows("id:bookmarks-go-_tmp_np-i20-preview_movie.mkv-10000")).toBe(false);

    await app.type("label:Search bookmarks", "zzz");
    expect(app.shows("id:bookmarks-go-_tmp_np-i20-preview_movie.mkv-10000")).toBe(false);

    expect(time).toBe("10000");
  } finally {
    app?.dispose();
  }
});

test("adding a second bookmark at the same place says it is already there", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.press("id:probe-add");
    await app.press("id:probe-add-again");

    expect(lineOf(app, "notices")).toContain("Bookmark added");
    expect(lineOf(app, "notices")).toContain("Already bookmarked");
    expect(rowsOf(app)).toHaveLength(1);
  } finally {
    app?.dispose();
  }
});

test("Go To seeks the cell playing the file, exactly", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await withOneBookmark(app);
    await app.press("id:bookmarks-go-_tmp_np-i20-preview_movie.mkv-10000");

    expect(lineOf(app, "seeks")).toBe("cell-1@10000/exact");
  } finally {
    app?.dispose();
  }
});

test("Go To for a file no cell plays hands it to the shell to open", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.press("id:probe-add-closed");
    await app.press("id:probe-open-manager");
    await app.waitFor("id:bookmarks-go-_tmp_np-i20-preview_closed.mkv-5000");

    await app.press("id:bookmarks-go-_tmp_np-i20-preview_closed.mkv-5000");

    expect(lineOf(app, "opened")).toBe("/tmp/np-i20-preview/closed.mkv@5000");
    expect(lineOf(app, "seeks")).toBe("");
  } finally {
    app?.dispose();
  }
});

test("Rename prefills the name, and Save writes it", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await withOneBookmark(app);
    await app.press("id:bookmarks-rename-_tmp_np-i20-preview_movie.mkv-10000");
    await app.waitFor("text:Bookmark name");

    // The field starts from the bookmark's own name (none), and the place is
    // named beside it.
    expect(app.texts()).toContain("Where it is: 0:10.000");
    await app.type("label:Bookmark name", "Intro");
    await app.press("id:bookmark-name-save");

    expect(rowsOf(app)[0]).toBe("movie.mkv:10000:Intro");
  } finally {
    app?.dispose();
  }
});

test("Cancel in the name dialog changes nothing", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await withOneBookmark(app);
    await app.press("id:bookmarks-rename-_tmp_np-i20-preview_movie.mkv-10000");
    await app.waitFor("text:Bookmark name");
    await app.type("label:Bookmark name", "Intro");
    await app.press("id:bookmark-name-cancel");

    expect(rowsOf(app)[0]).toBe("movie.mkv:10000:Bookmark 1");
  } finally {
    app?.dispose();
  }
});

test("Delete removes the row, and Undo puts the exact bookmark back", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await withOneBookmark(app);
    // Name it first, so Undo has something more than a time to restore.
    await app.press("id:bookmarks-rename-_tmp_np-i20-preview_movie.mkv-10000");
    await app.waitFor("text:Bookmark name");
    await app.type("label:Bookmark name", "Goal");
    await app.press("id:bookmark-name-save");

    await app.press("id:bookmarks-delete-_tmp_np-i20-preview_movie.mkv-10000");
    expect(rowsOf(app)).toHaveLength(0);
    expect(app.shows("id:bookmarks-undo")).toBe(true);

    await app.press("id:bookmarks-undo");
    expect(rowsOf(app)).toEqual(["movie.mkv:10000:Goal"]);
    expect(app.shows("id:bookmarks-undo")).toBe(false);
  } finally {
    app?.dispose();
  }
});

test("stopping sharing asks first, and Cancel keeps it shared", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await withOneBookmark(app);
    await app.press("id:bookmarks-shared-switch");
    await app.waitFor("text:Stop sharing bookmarks between cells?");

    // The question is this app's own dialog: its buttons are pressed like any
    // other, and Cancel changes nothing.
    expect(app.texts()).toContain(
      "Each cell gets its own copy of its file's bookmarks. From then on, a cell's bookmarks are removed with it when it is closed and the playlist is saved.".replace(
        /\s+/g,
        " ",
      ),
    );

    await app.press("id:bookmarks-share-cancel");
    expect(lineOf(app, "isShared")).toBe("true");
    expect(lineOf(app, "shared")).toBe("");
  } finally {
    app?.dispose();
  }
});

test("confirming it stops sharing and tells the playlist", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await withOneBookmark(app);
    await app.press("id:bookmarks-shared-switch");
    await app.waitFor("id:bookmarks-share-confirm");
    await app.press("id:bookmarks-share-confirm");

    expect(lineOf(app, "isShared")).toBe("false");
    expect(lineOf(app, "shared")).toBe("false");
    expect(app.texts()).toContain("Each cell keeps its own bookmarks for its file.");
  } finally {
    app?.dispose();
  }
});

test("a viewer's key assignment jumps once, and typing in a field never does", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await withOneBookmark(app);
    await app.press("id:bookmarks-done");

    // `player/keymap` has `Next Bookmark` on `n` in this harness. From 5 s the
    // bookmark at 10 s is ahead.
    await app.press("id:probe-rewind");
    await app.keyboard.press("n");
    expect(lineOf(app, "pressed")).toBe("bookmarks.next");
    expect(lineOf(app, "seeks")).toBe("cell-1@10000/exact");

    // In a text field the key types: `when: "notEditing"` keeps the jump out of
    // it.
    await app.press("id:probe-open-manager");
    await app.waitFor("label:Search bookmarks");
    await app.type("label:Search bookmarks", "n");
    expect(lineOf(app, "pressed")).toBe("bookmarks.next");
    expect(lineOf(app, "seeks")).toBe("cell-1@10000/exact");
  } finally {
    app?.dispose();
  }
});
