// Move to Trash's confirmation and branches on the headless host (P3.5,
// issue #29).
//
// The dialog is the app's **real** `showAlert`, answered here by
// `app.onDialog`; the trash executor is a stub, so no file is moved. What is
// proved: Cancel and Escape leave everything alone, confirming releases the
// cell before the stubbed move and lets it go on, a failed move reloads, a
// stored `permanent` mode is refused without asking anyone, and the bookmark
// store is never touched.
import { type App, expect, open, test } from "nsh/test";

async function openPreview(): Promise<App | null> {
  try {
    return await open("./previews/TrashPreview.tsx", {
      platform: "macos",
      width: 900,
      height: 620,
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

function outcomes(app: App): string[] {
  return JSON.parse(lineOf(app, "outcomes")) as string[];
}

test("Cancel leaves the file untouched and names the exact file in the alert", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    const alerts: { title: string | null; buttons: string[]; cancelable: boolean }[] = [];

    app.onDialog((dialog) => {
      alerts.push({ title: dialog.title ?? null, buttons: dialog.buttons, cancelable: dialog.cancelable });
      return "Cancel";
    });

    await app.press("id:probe-run");
    await app.waitUntil(() => outcomes(app).length === 1, { timeout: 10_000 });

    expect(alerts.length).toBe(1);
    expect(alerts[0].title).toBe("Move to Trash");
    expect(alerts[0].buttons).toEqual(["Cancel", "Move to Trash"]);
    expect(alerts[0].cancelable).toBe(true);

    expect(outcomes(app)[0]).toBe(
      "attempted=false,trashed=false,releasedFirst=false,notice=none",
    );
    expect(lineOf(app, "steps")).toBe("[]");
    expect(lineOf(app, "release-calls")).toBe("0");
    expect(lineOf(app, "bookmark-calls")).toBe("0");
    expect(lineOf(app, "requests")).toContain('Move \\"My Video.mp4\\" to the Trash?');
    expect(lineOf(app, "requests")).toContain("|Move to Trash|true|Cancel");
  } finally {
    app?.dispose();
  }
});

test("an Escape dismissal (no action) leaves the file untouched too", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    app.onDialog(() => null);

    await app.press("id:probe-run");
    await app.waitUntil(() => outcomes(app).length === 1, { timeout: 10_000 });

    expect(outcomes(app)[0]).toBe(
      "attempted=false,trashed=false,releasedFirst=false,notice=none",
    );
    expect(lineOf(app, "steps")).toBe("[]");
    expect(lineOf(app, "release-calls")).toBe("0");
  } finally {
    app?.dispose();
  }
});

test("confirming releases the cell first, then moves, advances and updates the lists", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    app.onDialog(() => "Move to Trash");

    await app.press("id:probe-run");
    await app.waitUntil(() => outcomes(app).length === 1, { timeout: 10_000 });

    expect(outcomes(app)[0]).toBe("attempted=true,trashed=true,releasedFirst=true,notice=none");
    expect(lineOf(app, "steps")).toBe('["release","trash","go_on","lists"]');
    expect(lineOf(app, "release-calls")).toBe("1");
    expect(lineOf(app, "bookmark-calls")).toBe("0");
    expect(lineOf(app, "notices")).toBe("[]");
  } finally {
    app?.dispose();
  }
});

test("a failed move reloads the cell and says why, with no permanent fallback", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    app.onDialog(() => "Move to Trash");

    await app.press("id:probe-fail");
    await app.press("id:probe-run");
    await app.waitUntil(() => outcomes(app).length === 1, { timeout: 10_000 });

    expect(outcomes(app)[0]).toBe("attempted=true,trashed=false,releasedFirst=true,notice=yes");
    expect(lineOf(app, "steps")).toBe('["release","trash","reload"]');
    expect(lineOf(app, "bookmark-calls")).toBe("0");
    expect(lineOf(app, "notices")).toContain("My Video.mp4");
    expect(lineOf(app, "notices")).toContain("error 4");
  } finally {
    app?.dispose();
  }
});

test("a stored permanent mode is refused without asking, with the explanation", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    const alerts: string[] = [];

    app.onDialog((dialog) => {
      alerts.push(dialog.title ?? "");
      return null;
    });

    await app.press("id:probe-permanent");
    await app.press("id:probe-run");
    await app.waitUntil(() => outcomes(app).length === 1, { timeout: 10_000 });

    expect(alerts).toEqual([]);
    expect(lineOf(app, "requests")).toBe("[]");
    expect(lineOf(app, "steps")).toBe("[]");
    expect(lineOf(app, "release-calls")).toBe("0");
    expect(lineOf(app, "notices")).toContain(
      "Permanent deletion is disabled in NativePlayer. Set delete mode to Trash to move files to the macOS Trash.",
    );
  } finally {
    app?.dispose();
  }
});

test("a file already gone is never released, and the move's own answer is reported", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    app.onDialog(() => "Move to Trash");

    await app.press("id:probe-missing");
    await app.press("id:probe-run");
    await app.waitUntil(() => outcomes(app).length === 1, { timeout: 10_000 });

    expect(lineOf(app, "release-calls")).toBe("0");
    expect(lineOf(app, "steps")).toBe('["trash"]');
    expect(outcomes(app)[0]).toBe("attempted=true,trashed=true,releasedFirst=false,notice=none");
  } finally {
    app?.dispose();
  }
});
