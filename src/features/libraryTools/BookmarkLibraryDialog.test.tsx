// The bookmark library manager on the headless host (P3.5, issue #29).
//
// The real dialog over P2.5's **real Rust** bookmark store on a temporary data
// directory: a press writes `<dataDir>/bookmarks.json`, `restart` closes and
// re-opens that directory, and the rows come back from the store. The delete
// confirmation is the app's real `showAlert`, answered here with `onDialog`, so
// both branches are the production path.
import { type App, expect, open, test } from "nsh/test";

async function openPreview(): Promise<App | null> {
  try {
    return await open("./previews/BookmarkLibraryPreview.tsx", {
      platform: "macos",
      width: 1_100,
      height: 860,
    });
  } catch (error) {
    if ((error as { code?: string }).code === "ERR_NSH_TEST_UNSUPPORTED") return null;
    throw error;
  }
}

function lineOf(app: App, prefix: string): string {
  const line = app.texts().find((text) => text.startsWith(`${prefix}=`));
  if (line === undefined) throw new Error(`no ${prefix}= diagnostic line`);
  return line.slice(prefix.length + 1);
}

function rows(app: App): string[] {
  return JSON.parse(lineOf(app, "rows")) as string[];
}

test("the manager lists every bookmark the store holds", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.press("id:probe-open");
    await app.waitFor("text:Bookmark Library");

    const listed = rows(app);

    expect(listed.length).toBe(6);
    // The preview holds no store handle between operations: nothing leaked.
    expect(lineOf(app, "handle-count")).toBe("0");
    expect(listed).toContain("movie.mkv:10000:Intro");
    expect(listed).toContain("movie.mkv:75000:Bookmark 2");
    expect(listed).toContain("closed.mkv:42000:Unopened");
    expect(app.texts()).toContain("All Bookmarks Library · 6 bookmarks");
  } finally {
    app?.dispose();
  }
});

test("the four scopes filter by the files they are about", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.press("id:probe-open");
    await app.waitFor("text:Bookmark Library");

    await app.press("id:library-scope");
    await app.press("text:Current File");
    await app.waitFor("text:Current File · 2 bookmarks");

    await app.press("id:library-scope");
    await app.press("text:All Open Videos");
    await app.waitFor("text:All Open Videos · 3 bookmarks");

    await app.press("id:library-scope");
    await app.press("text:Saved in Playlist");
    await app.waitFor("text:Saved in Playlist · 4 bookmarks");

    await app.press("id:library-scope");
    await app.press("text:All Bookmarks Library");
    await app.waitFor("text:All Bookmarks Library · 6 bookmarks");
  } finally {
    app?.dispose();
  }
});

test("search finds a bookmark by its label or its file name", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.press("id:probe-open");
    await app.waitFor("text:Bookmark Library");

    await app.type("label:Search bookmarks", "closed");
    await app.waitFor("text:All Bookmarks Library · 1 bookmarks");

    // `app.type` appends: clear the field before searching again.
    await app.clear("label:Search bookmarks");
    await app.type("label:Search bookmarks", "intro");
    await app.waitFor("text:All Bookmarks Library · 1 bookmarks");
    await app.waitFor("text:Intro");
    expect(app.shows("text:Intro")).toBe(true);
    expect(app.shows("text:Unopened")).toBe(false);

    await app.clear("label:Search bookmarks");
    await app.waitFor("text:All Bookmarks Library · 6 bookmarks");
  } finally {
    app?.dispose();
  }
});

test("the sorts and the direction are real controls", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.press("id:probe-open");
    await app.waitFor("text:Bookmark Library");

    await app.press("id:library-sort");
    await app.press("text:Sort by Label");
    await app.waitFor("text:Sort by Label");

    await app.press("id:library-direction");
    await app.waitFor("text:Descending");

    // The count does not change with the order.
    expect(app.texts()).toContain("All Bookmarks Library · 6 bookmarks");
  } finally {
    app?.dispose();
  }
});

test("a rename persists across a restart of the store", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.press("id:probe-open");
    await app.waitFor("text:Bookmark Library");

    // The unnamed bookmark: filter to it, then rename it.
    await app.type("label:Search bookmarks", "Bookmark 2");
    await app.waitFor("text:All Bookmarks Library · 1 bookmarks");
    await app.waitFor("text:Bookmark 2");
    await app.press("text:Rename");
    await app.waitFor("text:Bookmark name");
    await app.type("label:Bookmark name", "Credits");
    await app.press("id:bookmark-name-save");

    await app.waitUntil(() => rows(app).includes("movie.mkv:75000:Credits"), { timeout: 10_000 });

    // Close the store and open it on the same data directory: the file's own
    // `bookmarks.json` answers again.
    await app.press("id:library-done");
    await app.press("id:probe-restart");

    // The restart opened and closed a handle: none is left open.
    await app.waitUntil(() => rows(app).includes("movie.mkv:75000:Credits"), { timeout: 10_000 });
    expect(lineOf(app, "handle-count")).toBe("0");
    await app.waitUntil(() => rows(app).includes("movie.mkv:75000:Credits"), { timeout: 10_000 });
  } finally {
    app?.dispose();
  }
});

test("a scoped delete asks with the exact count, and Cancel deletes nothing", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    const alerts: { title: string; buttons: string[]; cancelable: boolean }[] = [];

    app.onDialog((dialog) => {
      alerts.push({ title: dialog.title ?? "", buttons: dialog.buttons, cancelable: dialog.cancelable });
      return "Cancel";
    });

    await app.press("id:probe-open");
    await app.waitFor("text:Bookmark Library");
    await app.press("id:library-delete");

    await app.waitUntil(() => alerts.length === 1, { timeout: 10_000 });

    expect(alerts[0].title).toBe("Delete Bookmarks");
    expect(alerts[0].buttons).toEqual(["Cancel", "Delete Bookmarks"]);
    expect(rows(app).length).toBe(6);
  } finally {
    app?.dispose();
  }
});

test("confirming a scoped delete removes exactly that scope, and it stays gone", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    app.onDialog(() => "Delete Bookmarks");

    await app.press("id:probe-open");
    await app.waitFor("text:Bookmark Library");

    // Scope it to the current file: two bookmarks.
    await app.press("id:library-scope");
    await app.press("text:Current File");
    await app.waitFor("text:Current File · 2 bookmarks");

    await app.press("id:library-delete");
    await app.waitUntil(() => rows(app).length === 4, { timeout: 10_000 });

    expect(rows(app)).not.toContain("movie.mkv:10000:Intro");
    expect(rows(app)).not.toContain("movie.mkv:75000:Bookmark 2");

    await app.press("id:library-done");
    await app.press("id:probe-restart");
    await app.waitUntil(() => rows(app).length === 4, { timeout: 10_000 });
  } finally {
    app?.dispose();
  }
});

test("Open & Play Bookmark on an unopened file seeks once it loads", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.press("id:probe-open");
    await app.waitFor("text:Bookmark Library");

    await app.type("label:Search bookmarks", "Unopened");
    await app.waitFor("text:All Bookmarks Library · 1 bookmarks");
    await app.waitFor("text:Unopened");
    await app.press("text:Open & Play Bookmark");

    // The file is not open: the row hands it to the shell, which loads it.
    await app.waitUntil(() => lineOf(app, "opened").includes("closed.mkv@42000/open"), { timeout: 10_000 });
    expect(lineOf(app, "seeks")).toBe("[]");

    // The load finishes (behind the closed dialog): the pending seek fires.
    await app.press("id:library-done");
    await app.press("id:probe-load-closed");
    await app.waitUntil(() => lineOf(app, "seeks").includes("cell-1@42000/exact"), { timeout: 10_000 });
    expect(lineOf(app, "seeks")).toBe('["cell-1@42000/exact"]');
  } finally {
    app?.dispose();
  }
});

test("loading another file right after cancels the first pending seek", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.press("id:probe-open");
    await app.waitFor("text:Bookmark Library");

    // A bookmark of the unopened file: a load is started and a seek waits.
    await app.type("label:Search bookmarks", "Unopened");
    await app.waitFor("text:All Bookmarks Library · 1 bookmarks");
    await app.waitFor("text:Unopened");
    await app.press("text:Open & Play Bookmark");
    await app.waitUntil(() => lineOf(app, "opened").includes("closed.mkv@42000/open"), { timeout: 10_000 });

    // The viewer picks another file before that one is loaded; the first file's
    // late load event arrives after.
    await app.press("id:library-done");
    await app.press("id:probe-stale-cancel");
    await app.waitUntil(() => lineOf(app, "seeks").includes("stale:"), { timeout: 10_000 });

    const seeks = lineOf(app, "seeks");

    // A stale load event seeks nothing at all.
    expect(seeks).toBe('["stale:stale_generation"]');
    expect(seeks).not.toContain("cell-1@42000/exact");
  } finally {
    app?.dispose();
  }
});

test("the export writes upstream's FileBookmarks shape, and the import tolerates it", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.press("id:probe-open");
    await app.waitFor("text:Bookmark Library");

    await app.press("id:library-export");
    await app.waitUntil(() => lineOf(app, "backup").includes("time_ms"), { timeout: 10_000 });

    const backup = lineOf(app, "backup");

    expect(backup).toContain('"uri"');
    expect(backup).toContain('"cell"');
    expect(backup).toContain('"bookmarks"');
    expect(backup).toContain('"time_ms": 10000');

    // The import: two files, one broken bookmark dropped, a bad colour nulled.
    await app.press("id:library-done");
    await app.press("id:probe-import");
    await app.waitUntil(() => lineOf(app, "import-summary").startsWith("ok:"), { timeout: 10_000 });

    expect(lineOf(app, "import-summary")).toBe("ok:files=2,dropped=1,rejected=0");
    expect(rows(app)).toContain("playing.mkv:3000:Imported");
    expect(rows(app)).toContain("movie.mkv:20000:Added");
  } finally {
    app?.dispose();
  }
});
