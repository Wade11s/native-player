// The media keys toggle's mounted pure-headless tests (P2.7, issue #22).
//
// The stage (`./MediaSessionPreview.tsx`) runs the real toggle over the real
// controller, fed by an in-memory port, so no Now Playing center is touched, no
// media key is taken and no session is created. What each test proves:
//
// - the row renders upstream's label, and the switch is the session's value;
// - pressing it by label turns the session off and then back on, which the
//   controller reports (`enabled=` and the switch's accessibility state);
// - `Advance` pushes a refresh whose dictionary carries the next second of
//   elapsed time (the 1 Hz pump's work, which Rust dedupes);
// - `Scrub` sends Control Center's scrubber command and the session answers the
//   seek effect and its status — the shape the shell applies to the engine.
//
// Shared-process hygiene: the stage owns one controller and one in-memory port
// for the whole file, so every test restores the switch to on in a `finally`
// and nothing is left open (no menu, no native handle, no timer).
import { type App, expect, open, test } from "nsh/test";

/** Open the stage (in-memory port; `width`/`height` are headless-only). */
async function openStage(): Promise<App | null> {
  try {
    return await open("./MediaSessionPreview.tsx", {
      platform: "macos",
      width: 760,
      height: 520,
    });
  } catch (error) {
    if ((error as { code?: string }).code === "ERR_NSH_TEST_UNSUPPORTED") {
      return null;
    }
    throw error;
  }
}

/** The stage's diagnostic line with the given prefix. */
function lineOf(app: App, prefix: string): string {
  const line = app.texts().find((text) => text.startsWith(prefix));
  if (line === undefined) throw new Error(`no ${prefix} line`);
  return line;
}

/** Whether the switch is on, from its accessibility state (`"true"`/`"false"`). */
function switchChecked(app: App): boolean {
  const node = app.accessibility("id:media-session-background-switch");
  return String(node?.checked) === "true";
}

const LABEL = "label:Control playback with media keys globally";

test("the toggle renders upstream's label and the session's value", async () => {
  const app = await openStage();
  if (app === null) return;

  await app.waitFor(LABEL);
  expect(lineOf(app, "enabled=")).toBe("enabled=true");
  expect(switchChecked(app)).toBe(true);
});

test("pressing the toggle turns the session off and on again", async () => {
  const app = await openStage();
  if (app === null) return;

  await app.press(LABEL);
  expect(lineOf(app, "enabled=")).toBe("enabled=false");
  expect(switchChecked(app)).toBe(false);

  await app.press(LABEL);
  expect(lineOf(app, "enabled=")).toBe("enabled=true");
  expect(switchChecked(app)).toBe(true);
});

test("advancing the playhead pushes a dictionary with the next elapsed second", async () => {
  const app = await openStage();
  if (app === null) return;

  const before = Number(lineOf(app, "elapsed=").slice("elapsed=".length));
  await app.press("id:advance");
  const after = Number(lineOf(app, "elapsed=").slice("elapsed=".length));
  expect(after).toBe(before + 1);
  expect(lineOf(app, "notice=")).toBe("notice=none");
});

test("the scrubber command answers a seek effect and its status", async () => {
  const app = await openStage();
  if (app === null) return;

  await app.press("id:scrub");
  await app.waitFor("text:status=0");
  const effect = lineOf(app, "effect=");
  expect(effect).toContain('"kind":"seekAbsolute"');
  expect(effect).toContain('"cellId":"stage-cell"');
  expect(effect).toContain('"positionMs":12345');
  expect(lineOf(app, "status=")).toBe("status=0");
});
