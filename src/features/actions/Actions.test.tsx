// The P1.7 app-level tests: the mounted verification screen proves the
// menu, keymap, Active Cell indicator, context targeting and single-dispatch
// behavior on the real NSH runtime (issue #13).
//
// Every test opens `./ActionsPreview.tsx` (an `ActionRoot` around
// `ActionsProbe`), whose engine commands and shell intents are recording
// stand-ins: no session, panel, dialog, browser or network is opened. Each
// test's app closes when the test ends, which unmounts `ActionRoot` and
// restores the platform's menu and removes every keymap binding.
import { type App, expect, open, test } from "nsh/test";
import { effectiveBindings, keystrokeLabel } from "../../runtime/actionKeymap";

const ENTRY = "./ActionsPreview.tsx";

async function openPreview(width = 1280, height = 900): Promise<App> {
  return open(ENTRY, { platform: "macos", width, height });
}

/** One diagnostics line by prefix. */
function readLine(app: App, prefix: string): string {
  const line = app.texts().find((text) => text.startsWith(prefix));
  if (line === undefined) throw new Error(`no diagnostics line starting with ${prefix}`);
  return line;
}

/** A number after `key=` on a diagnostics line. */
function readNumber(app: App, prefix: string, key: string): number {
  const match = new RegExp(`${key}=(-?\\d+)`).exec(readLine(app, prefix));
  return match === null ? Number.NaN : Number(match[1]);
}

/** A per-cell state line's JSON. */
function cellState(app: App, id: string): Record<string, unknown> {
  const prefix = `state-${id}|`;
  const line = app.texts().find((text) => text.startsWith(prefix));
  if (line === undefined) throw new Error(`no state line for ${id}`);
  return JSON.parse(line.slice(prefix.length)) as Record<string, unknown>;
}

/** The first border color a view reports. */
function borderColorOf(app: App, selector: string): string {
  const style = app.viewStyle(selector);
  const colors = style?.borderColors ?? null;
  if (colors === null || colors.length === 0) throw new Error(`no border on ${selector}`);
  return colors[0];
}

test("the keymap binds every manifest default and installs the menu", async () => {
  const app = await openPreview();

  try {
    // `ActionRoot` bound every keymap-owned default; `bindActionKeymap` skips a
    // keystroke NSH rejects, so the live count is the proof they all parsed.
    expect(readNumber(app, "keymap=", "keymap")).toBe(effectiveBindings().length);
    expect(effectiveBindings().length).toBeGreaterThan(10);

    // The menu bar is installed: a menu-owned shortcut reaches its item.
    await app.keyboard.press("mod+s");
    expect(readLine(app, "intent=")).toBe("intent=savePlaylist");
    expect(readLine(app, "last=")).toBe("last=1|file.savePlaylist||ok");

    await app.keyboard.press("mod+,");
    expect(readLine(app, "intent=")).toBe("intent=openSettings");
    expect(readNumber(app, "dispatch=", "dispatch")).toBe(2);

    await app.keyboard.press("mod+q");
    expect(readLine(app, "intent=")).toBe("intent=requestQuit");
    expect(readNumber(app, "dispatch=", "dispatch")).toBe(3);
  } finally {
    app.dispose();
  }
});

test("Control+Space dispatches the Active Cell's pause exactly once, through the keymap", async () => {
  const app = await openPreview();

  try {
    expect(readLine(app, "active=")).toBe("active=a");
    expect(readNumber(app, "dispatch=", "dispatch")).toBe(0);

    await app.keyboard.press("ctrl+space");

    // Exactly one dispatch (the Playback menu's own Play/Pause item did not also
    // fire: NSH's keymap handler wins), on the active cell, pausing it.
    expect(readNumber(app, "dispatch=", "dispatch")).toBe(1);
    expect(readLine(app, "last=")).toBe("last=1|playback.playPause|a|ok");
    expect(readLine(app, "engine=")).toBe("engine=pause a");
    expect(cellState(app, "a").playback).toBe("paused");

    // A second press resumes once.
    await app.keyboard.press("ctrl+space");
    expect(readNumber(app, "dispatch=", "dispatch")).toBe(2);
    expect(readLine(app, "engine=")).toBe("engine=play a");
  } finally {
    app.dispose();
  }
});

test("Space toggles every video as one group, the way upstream's [ALL] action does", async () => {
  const app = await openPreview();

  try {
    // The fixture: A holds a playing video, B a paused one, C is an empty slot.
    expect(readLine(app, "active=")).toBe("active=a");
    expect(cellState(app, "a").playback).toBe("playing");
    expect(cellState(app, "b").playback).toBe("paused");

    await app.keyboard.press("space");

    // One dispatch over every video: at least one was unpaused, so ALL pause.
    expect(readNumber(app, "dispatch=", "dispatch")).toBe(1);
    expect(readLine(app, "last=")).toBe("last=1|playback.playPauseAll|a,b|ok");
    expect(cellState(app, "a").playback).toBe("paused");
    expect(cellState(app, "b").playback).toBe("paused");
    // The empty slot never becomes a target of the group toggle.
    expect(cellState(app, "c").playback).toBe("stopped");

    // Every video paused: the same key plays ALL of them again.
    await app.keyboard.press("space");
    expect(readNumber(app, "dispatch=", "dispatch")).toBe(2);
    expect(readLine(app, "last=")).toBe("last=2|playback.playPauseAll|a,b|ok");
    expect(readLine(app, "engine=")).toBe("engine=play b");
    expect(cellState(app, "a").playback).toBe("playing");
    expect(cellState(app, "b").playback).toBe("playing");
  } finally {
    app.dispose();
  }
});

test("typing a space in the focused field types a space and never pauses", async () => {
  const app = await openPreview();

  try {
    await app.type("label:Filter", "a");
    await app.keyboard.press("space");

    // The keymap's `when: "notEditing"` leaves the key to the focused input.
    expect(readLine(app, "filter=")).toBe("filter=a ");
    expect(readNumber(app, "dispatch=", "dispatch")).toBe(0);
    expect(readLine(app, "engine=")).toBe("engine=-");
  } finally {
    app.dispose();
  }
});

test("a shortcut whose action is disabled does not run its handler", async () => {
  const app = await openPreview();

  try {
    // C is an empty slot: pressing it still makes it the Active Cell.
    await app.press("id:cell-c");
    expect(readLine(app, "active=")).toBe("active=c");

    await app.keyboard.press("ctrl+space");

    // The binding ran, dispatchAction's guard refused it, and nothing played.
    expect(readNumber(app, "dispatch=", "dispatch")).toBe(1);
    expect(readLine(app, "last=")).toBe("last=1|playback.playPause|c|disabled");
    expect(readLine(app, "engine=")).toBe("engine=-");
  } finally {
    app.dispose();
  }
});

test("the Active Cell indicator follows presses and the border setting", async () => {
  const app = await openPreview();

  try {
    const borderA = borderColorOf(app, "id:cell-a");
    const borderB = borderColorOf(app, "id:cell-b");
    expect(borderA).not.toBe(borderB);

    await app.press("id:cell-b");
    expect(readLine(app, "active=")).toBe("active=b");
    expect(borderColorOf(app, "id:cell-b")).toBe(borderA);
    expect(borderColorOf(app, "id:cell-a")).toBe(borderB);

    // Upstream's `playlist/show_overlay_border` turns the indicator off.
    await app.press("id:toggle-border");
    expect(readLine(app, "settings=")).toContain('"border":false');
    expect(borderColorOf(app, "id:cell-a")).toBe(borderColorOf(app, "id:cell-b"));
  } finally {
    app.dispose();
  }
});

test("the active border follows the app's light and dark tokens", async () => {
  const app = await openPreview();

  try {
    await app.setColorScheme("light");
    const light = borderColorOf(app, "id:cell-a");
    expect(light.endsWith("ff")).toBe(true);

    await app.setColorScheme("dark");
    const dark = borderColorOf(app, "id:cell-a");
    expect(dark.endsWith("ff")).toBe(true);

    // The primary token differs between the two schemes; the surface border
    // is read too, so the assertion is about tokens, not one hard-coded value.
    expect(light).not.toBe(dark);
    expect(borderColorOf(app, "id:cell-b")).not.toBe(light);
  } finally {
    app.dispose();
  }
});

test("a right click on B while A is active shows B's state and changes only B", async () => {
  const app = await openPreview();

  try {
    expect(readLine(app, "active=")).toBe("active=a");
    expect(readLine(app, "mutes=")).toBe("mutes=a:true,b:false");

    await app.rightClick("id:hit-b");
    const menu = app.menu();
    expect(menu).not.toBeNull();

    const mute = (menu ?? []).find((entry) => entry.label === "Mute");
    expect(mute !== undefined).toBe(true);
    // B is unmuted: the item is unchecked, proving it read the clicked cell.
    expect(mute?.checked).toBe(false);

    await app.chooseMenuItem("Mute");
    expect(app.menu()).toBeNull();

    expect(readLine(app, "mutes=")).toBe("mutes=a:true,b:true");
    expect(readLine(app, "last=")).toBe("last=1|audio.toggleMute|b|ok");
    expect(readLine(app, "active=")).toBe("active=a");
    expect(readLine(app, "engine=")).toBe("engine=muted b true");

    // A's own state is untouched by the context menu.
    const a = cellState(app, "a");
    expect(a.muted).toBe(true);
    expect(a.playback).toBe("playing");
    expect(cellState(app, "b").muted).toBe(true);
  } finally {
    app.dispose();
  }
});

test("a disabled context-menu item rejects the choice and leaves the app intact", async () => {
  const app = await openPreview();

  try {
    await app.press("id:cell-c");
    await app.rightClick("id:hit-c");

    const close = (app.menu() ?? []).find((entry) => entry.label === "Close Video");
    expect(close !== undefined).toBe(true);
    expect(close?.disabled).toBe(true);

    await expect(app.chooseMenuItem("Close Video")).rejects.toMatchObject({
      code: "ERR_NSH_TEST_DISABLED",
    });

    // The rejection did not dispatch anything, and the menu can still be
    // dismissed idempotently.
    expect(readNumber(app, "dispatch=", "dispatch")).toBe(0);
    await app.closeMenu();
    expect(app.menu()).toBeNull();
    expect(readLine(app, "active=")).toBe("active=c");
  } finally {
    app.dispose();
  }
});

test("closing the active cell falls back, and the last close leaves no active cell", async () => {
  const app = await openPreview();

  try {
    // The fixture: A active, B the previously active cell, C empty.
    await app.press("id:close-active");
    expect(readLine(app, "active=")).toBe("active=b");
    expect(cellState(app, "a").hasVideo).toBe(false);
    expect(cellState(app, "b").hasVideo).toBe(true);

    await app.press("id:close-active");
    expect(readLine(app, "active=")).toBe("active=none");

    // With no active cell, an active-target shortcut has nothing to run.
    const dispatches = readNumber(app, "dispatch=", "dispatch");
    await app.keyboard.press("space");
    expect(readNumber(app, "dispatch=", "dispatch")).toBe(dispatches + 1);
    expect(readLine(app, "last=")).toContain("|no-target");
  } finally {
    app.dispose();
  }
});

test("closing all cells empties the grid but keeps the slots", async () => {
  const app = await openPreview();

  try {
    await app.press("id:close-all");
    expect(readLine(app, "active=")).toBe("active=none");
    expect(readLine(app, "order=")).toBe("order=a,b,c");
    for (const id of ["a", "b", "c"]) {
      expect(cellState(app, id).hasVideo).toBe(false);
    }
  } finally {
    app.dispose();
  }
});

test("repeated seek presses dispatch once each with a bounded step", async () => {
  const app = await openPreview();

  try {
    for (let press = 0; press < 5; press += 1) {
      await app.keyboard.press("mod+right");
    }

    // One dispatch per press: no double execution, no runaway accumulation.
    expect(readNumber(app, "dispatch=", "dispatch")).toBe(5);
    expect(readLine(app, "seeks=")).toBe("seeks=5");
    expect(readLine(app, "engine=")).toBe("engine=seek a 5000");
    expect(readLine(app, "last=")).toBe("last=5|playback.seekForwardShort|a|ok");

    // Nothing is queued after the last press: the step stays bounded.
    await app.waitFor("id:actions-root");
    expect(readLine(app, "seeks=")).toBe("seeks=5");
  } finally {
    app.dispose();
  }
});

test("keymap.label renders macOS symbols for the menu and help hints", () => {
  expect(keystrokeLabel("mod+s")).toBe("⌘S");
  expect(keystrokeLabel("mod+shift+o")).toBe("⇧⌘O");
  expect(keystrokeLabel("mod+,")).toBe("⌘,");
});
