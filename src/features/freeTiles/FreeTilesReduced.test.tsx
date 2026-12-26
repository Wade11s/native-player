// The reduced-motion Free Tiles screen (P3.1, issue #25).
//
// A file of its own because a test block keeps every app it opened mounted:
// one more preview in `FreeTilesLayer.test.tsx` would make every `id:free-tile-…`
// selector ambiguous. This screen runs Mosaic with `tile_animate` on and the
// system's reduced-motion preference on, so nothing may animate: every tile
// must land at its new place at once, with no view left mid-animation.
import { type App, expect, open, test } from "nsh/test";

/** The reduced screen's window id (see `FreeTilesReducedPreview.tsx`). */
const WINDOW = "free-tiles-reduced-preview";

async function openReduced(): Promise<App | null> {
  try {
    return await open("./FreeTilesReducedPreview.tsx", {
      platform: "macos",
      width: 1000,
      height: 700,
    });
  } catch (error) {
    if ((error as { code?: string }).code === "ERR_NSH_TEST_UNSUPPORTED") return null;
    throw error;
  }
}

/** The last line a prefix matches. */
function lastText(app: App, prefix: string): string | undefined {
  const matches = app.texts().filter((text) => text.startsWith(prefix));
  return matches[matches.length - 1];
}

/** The controller's diagnostic line. */
function diagnostic(app: App): Record<string, string> {
  const line = lastText(app, "mode=");
  if (line === undefined) throw new Error("no free-tiles diagnostic line");
  const fields: Record<string, string> = {};
  for (const part of line.split(" ")) {
    const [key, value] = part.split("=");
    fields[key] = value;
  }
  return fields;
}

test("reduced motion lands every tile at once, with nothing left mid-animation", async () => {
  const app = await openReduced();
  if (app === null) return;

  try {
    // The tiles would animate, but the system's preference turns it off.
    expect(lastText(app, "animates=")).toBe("animates=no");
    expect(diagnostic(app).mode).toBe("mosaic");

    // A drag and an arrange still land the tiles: the boxes are the new ones.
    await app.drag("id:free-tile-b", { x: 90, y: 60 });
    await app.waitFor("id:free-tiles-arrange");
    expect(diagnostic(app).drag).toBe("none");

    await app.press("id:free-tiles-arrange");
    await app.waitFor("id:free-tiles-undo");
    expect(diagnostic(app).mode).toBe("mosaic");

    for (const id of ["a", "b", "c", "d"]) {
      expect(app.shows(`id:free-tile-${id}`)).toBe(true);
    }
  } finally {
    try {
      await app.window(WINDOW).pressClose();
    } catch {
      // Nothing to close.
    }
    app.dispose();
  }
});
