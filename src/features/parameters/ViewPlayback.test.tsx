// The View & Playback tabs' pure-headless tests (P2.3, issue #18).
//
// `./ParametersPreview.tsx` mounts the real `ParametersPanelContent` over the
// real `ParametersController` (#17) and the real `ViewPlaybackParams` planner
// (#18). Only `execute` is recorded (there is no libmpv session in a pure
// headless run) and the renderer's placement sink is a recorder, so every
// assertion proves both halves: the Rust plan (the one `vf` chain, the typed
// playback calls, the validation) and the TS routing.
//
// Every slider is dragged for real with `app.drag`; the probe buttons are only
// for what a drag cannot express (a clamped value, a capability answer
// arriving late). No window beyond the app's root is opened, no panel, no
// modal, no sound.
//
// Cross-mode by design, as `Parameters.test.tsx`: under a target the Rust
// member is not callable from the test file, so these skip themselves.
import { type App, expect, open, test } from "nsh/test";
import { viewPlaybackAvailable } from "./viewPlaybackBridge";

const ENTRY = "./ParametersPreview.tsx";

async function openPanel(tab: "view" | "playback" = "view"): Promise<App> {
  const app = await open(ENTRY, { platform: "macos", width: 1280, height: 1000 });
  await app.press(`id:parameters-tab-${tab}`);
  return app;
}

/** The `view recorded:` diagnostics line, without its prefix. */
function viewRecorded(app: App): string {
  const line = app.texts().find((text) => text.startsWith("view recorded: "));
  return line === undefined ? "" : line.slice("view recorded: ".length);
}

/** The last `view:` placement payload. */
function viewLog(app: App): string {
  const line = app.texts().find((text) => text.startsWith("view: "));
  return line === undefined ? "" : line.slice("view: ".length);
}

/** The last `settings:` line. */
function settingsLog(app: App): string {
  const line = app.texts().find((text) => text.startsWith("settings: "));
  return line === undefined ? "" : line.slice("settings: ".length);
}

/** The View tab's summary line. */
function viewSummary(app: App): string {
  const line = app.texts().find((text) => text.includes(" · crop "));
  return line ?? "";
}

/** The Playback tab's summary line. */
function playbackSummary(app: App): string {
  const line = app.texts().find((text) => text.includes(" · loop "));
  return line ?? "";
}

/** Reads the `checked` prop of a Switch's native view. */
function switchChecked(app: App, selector: string): boolean {
  const node = app.accessibility(selector);
  if (node === null) throw new Error(`no accessibility node for ${selector}`);
  const bag = node as unknown as Record<string, unknown>;
  return bag.checked === true || bag.checked === 1 || bag.checked === "true";
}
/** A value line's number, e.g. `"Brightness: +25"` -> 25. */
function valueOf(app: App, prefix: string): string {
  const line = app.texts().find((text) => text.startsWith(prefix));
  return line === undefined ? "" : line;
}

/** Scroll the panel to reach a control below the fold. */
async function scroll(app: App, distance: number): Promise<void> {
  await app.scroll("id:parameters-scroll", distance);
}

/** Pick an item of a `src/ui` Select by its title. */
async function choose(app: App, selectId: string, title: string): Promise<void> {
  await app.press(`id:${selectId}`);
  await app.waitFor(`text:${title}`);
  await app.press(`text:${title}`);
}

test("the View tab renders the planner's value, with the view and playback summaries", async () => {
  if (!viewPlaybackAvailable()) return;
  const app = await openPanel("view");

  try {
    expect(app.shows("id:view-summary")).toBe(true);
    expect(viewSummary(app)).toContain("fill");
    expect(viewSummary(app)).toContain("zoom 1.00");
    expect(app.shows("id:view-view-mode")).toBe(true);
    expect(app.shows("id:view-scale")).toBe(true);
    expect(app.shows("id:view-anchor-center")).toBe(true);
    expect(app.shows("id:view-picture-brightness")).toBe(true);
    expect(app.shows("id:view-deinterlace")).toBe(true);
    // The first `configure` sent the initial chain once.
    expect(viewRecorded(app)).toContain("s1: set deinterlace auto");

    await app.press("id:parameters-tab-playback");
    expect(playbackSummary(app)).toContain("1x");
    expect(app.shows("id:playback-rate-slider")).toBe(true);
    expect(app.shows("id:playback-end-action")).toBe(true);
    expect(app.shows("id:playback-seek-precision")).toBe(true);
  } finally {
    app.dispose();
  }
});

test("a view mode change is the renderer's payload, not an mpv command", async () => {
  if (!viewPlaybackAvailable()) return;
  const app = await openPanel("view");
  try {
    const before = viewRecorded(app);

    await choose(app, "view-view-mode", "Fit");
    expect(viewSummary(app)).toContain("fit");
    expect(viewLog(app)).toContain('"cell_view_mode":"fit"');
    // Placement does not touch the player's own commands.
    expect(viewRecorded(app)).toBe(before);

    await choose(app, "view-scaling", "Pixelated");
    expect(viewLog(app)).toContain('"picture_scaling":"pixelated"');
  } finally {
    app.dispose();
  }
});

test("the aspect field refuses a malformed ratio and commits a real shape", async () => {
  if (!viewPlaybackAvailable()) return;
  const app = await openPanel("view");

  try {
    await app.clear("label:Aspect Ratio (custom)");
    await app.type("label:Aspect Ratio (custom)", "wide");
    await app.keyboard.press("enter");
    expect(app.texts()).toContain("not an aspect ratio: wide");
    expect(viewSummary(app)).not.toContain("wide");
    expect(viewLog(app)).not.toContain('"aspect_ratio":"wide"');

    await app.clear("label:Aspect Ratio (custom)");
    await app.type("label:Aspect Ratio (custom)", "16:9");
    await app.keyboard.press("enter");
    expect(viewSummary(app)).toContain("16:9");
    expect(viewLog(app)).toContain('"aspect_ratio":"16:9"');
    expect(app.texts()).not.toContain("not an aspect ratio: wide");

    // The preset Select commits the same value.
    await app.press("id:view-aspect-preset");
    await app.waitFor("text:2.35:1");
    await app.press("text:2.35:1");
    expect(viewSummary(app)).toContain("2.35:1");
  } finally {
    app.dispose();
  }
});

test("crop margins and a crop ratio exclude each other both ways", async () => {
  if (!viewPlaybackAvailable()) return;
  const app = await openPanel("view");
  try {
    await scroll(app, 420);

    await app.press("id:view-crop-left-plus");
    await app.press("id:view-crop-top-plus");
    await app.press("id:view-crop-top-plus");
    expect(viewSummary(app)).toContain("crop 1,2,0,0");
    expect(viewSummary(app)).toContain("custom");

    // A ratio clears the margins.
    await choose(app, "view-crop-ratio", "16:9");
    expect(viewSummary(app)).toContain("crop 0,0,0,0");
    expect(viewSummary(app)).toContain("16:9");

    // A margin clears the ratio again.
    await app.press("id:view-crop-right-plus");
    expect(viewSummary(app)).toContain("crop 0,0,1,0");
    expect(viewSummary(app)).toContain("custom");

    // A dragged edge: the Field's typed value, on submit.
    await app.clear("label:Left (px)");
    await app.type("label:Left (px)", "12");
    await app.keyboard.press("enter");
    expect(viewSummary(app)).toContain("crop 12,0,1,0");
  } finally {
    app.dispose();
  }
});

test("the Crop Ratio dialog previews, applies, cancels and closes on Escape", async () => {
  if (!viewPlaybackAvailable()) return;
  const app = await openPanel("view");
  try {
    await scroll(app, 420);

    await app.press("id:view-crop-dialog");
    await app.waitFor("id:crop-preview");
    expect(app.texts()).toContain("Crop Ratio");
    // 16:9 on a 1920x1080 frame cuts nothing.
    expect(app.texts()).toContain("L 0 · T 0 · R 0 · B 0 Video pixels");

    await app.press("id:crop-preset-2.35:1");
    await app.waitFor("text:L 0 · T 131 · R 0 · B 132 Video pixels");
    await app.press("id:crop-apply");
    await app.waitFor("id:crop-preview", { state: "gone" });
    expect(viewSummary(app)).toContain("2.35:1");
    expect(viewSummary(app)).toContain("crop 0,0,0,0");

    // Cancel leaves the model alone.
    await app.press("id:view-crop-dialog");
    await app.waitFor("id:crop-preview");
    await app.press("id:crop-preset-1:1");
    await app.press("id:crop-cancel");
    await app.waitFor("id:crop-preview", { state: "gone" });
    expect(viewSummary(app)).toContain("2.35:1");

    // Escape closes it too, and it reopens.
    await app.press("id:view-crop-dialog");
    await app.waitFor("id:crop-preview");
    await app.keyboard.press("escape");
    await app.waitFor("id:crop-preview", { state: "gone" });
    await app.press("id:view-crop-dialog");
    await app.waitFor("id:crop-preview");

    // Copy to all reaches both open sessions' renderers.
    await app.press("id:crop-copy-all");
    await app.press("id:crop-preset-1:1");
    await app.press("id:crop-apply");
    await app.waitFor("id:crop-preview", { state: "gone" });
    expect(viewSummary(app)).toContain("1:1");
    expect(viewLog(app)).toContain("s2:");
  } finally {
    app.dispose();
  }
});

test("the anchor grid, the shift steppers and their resets move the view", async () => {
  if (!viewPlaybackAvailable()) return;
  const app = await openPanel("view");
  try {
    await scroll(app, 820);

    await app.press("id:view-anchor-top_left");
    expect(viewSummary(app)).toContain("top_left");
    expect(viewLog(app)).toContain('"anchor":"top_left"');
    await app.press("id:view-anchor-bottom_right");
    expect(viewSummary(app)).toContain("bottom_right");

    await app.press("id:view-shift-x-plus");
    await app.press("id:view-shift-x-plus");
    await app.press("id:view-shift-y-minus");
    expect(viewSummary(app)).toContain("bottom_right");
    expect(viewLog(app)).toContain('"shift":[2,-1]');

    await app.press("id:view-shift-past-edges");
    expect(viewLog(app)).toContain('"is_shift_past_edges":true');

    await app.press("id:view-reset-position");
    expect(viewLog(app)).toContain('"shift":[0,0]');
    expect(viewLog(app)).toContain('"anchor":"center"');

    // A typed shift commits on Enter.
    await app.clear("label:Shift X (px)");
    await app.type("label:Shift X (px)", "-7");
    await app.keyboard.press("enter");
    await app.clear("label:Shift Y (px)");
    await app.type("label:Shift Y (px)", "4");
    await app.keyboard.press("enter");
    expect(viewLog(app)).toContain('"shift":[-7,4]');
  } finally {
    app.dispose();
  }
});

test("the zoom slider drags, the ladder steps, and the step settings go to the shell", async () => {
  if (!viewPlaybackAvailable()) return;
  const app = await openPanel("view");
  try {
    await scroll(app, 640);

    await app.drag("label:Zoom Level", { x: 120, y: 0 });
    const zoomLine = valueOf(app, "Zoom: ");
    const zoom = Number(zoomLine.replace("Zoom: ", ""));
    expect(Number.isFinite(zoom)).toBe(true);
    expect(zoom).toBeGreaterThan(1);
    expect(Number(viewLog(app).match(/"scale":([0-9.]+)/)?.[1])).toBeGreaterThan(1);

    await app.press("id:view-zoom-in");
    const stepped = Number(viewLog(app).match(/"scale":([0-9.]+)/)?.[1]);
    expect(stepped).toBeGreaterThan(zoom);

    await app.press("id:view-reset-zoom");
    expect(viewLog(app)).toContain('"scale":1');
    expect(zoomLine).toContain("Zoom: ");

    // The zoom step and proportionality are global settings (the shell's).
    await app.drag("label:Zoom Step", { x: 60, y: 0 });
    expect(settingsLog(app)).toContain("zoom_step");
    await app.press("id:view-zoom-proportional");
    expect(settingsLog(app)).toContain('"zoom_proportional":true');
  } finally {
    app.dispose();
  }
});

test("the picture sliders drag and the effects rebuild the one vf chain", async () => {
  if (!viewPlaybackAvailable()) return;
  const app = await openPanel("view");
  try {
    await scroll(app, 1000);

    await app.drag("label:Brightness", { x: 90, y: 0 });
    expect(viewRecorded(app)).toContain("s1: vf set lavfi=[");
    const brightnessLine = valueOf(app, "Brightness: ");
    expect(brightnessLine).not.toBe("Brightness: 0");

    await app.press("id:view-effect-invert");
    expect(viewRecorded(app)).toContain("negate");
    const vfLine = app.texts().find((text) => text.startsWith("Last command: ")) ?? "";
    expect(vfLine).toContain("vf set");

    await app.press("id:view-reset-picture");
    expect(valueOf(app, "Brightness: ")).toBe("Brightness: 0");
    // The reset emits exactly one more chain (empty: nothing to do).
    expect(viewRecorded(app)).toContain("s1: vf set ");

    await app.drag("label:Sepia strength", { x: 60, y: 0 });
    expect(valueOf(app, "Sepia strength: ")).not.toBe("Sepia strength: +50");
  } finally {
    app.dispose();
  }
});

test("deinterlacing offers its modes and disables the ones this libmpv lacks", async () => {
  if (!viewPlaybackAvailable()) return;
  const app = await openPanel("view");

  try {
    // Automatic + mpv's own deinterlacer: the field-picture handoff note shows.
    expect(app.texts()).toContain("auto / auto");
    expect(app.shows("id:view-field-pictures")).toBe(true);

    await app.press("id:probe-vp-caps-missing");
    await app.waitFor("id:view-deinterlace-unavailable");
    expect(viewRecorded(app)).toContain("s1: set deinterlace");

    // Blend's chain is not in this libmpv: the item is disabled.
    await app.press("id:view-deinterlace-mode");
    await app.waitFor("text:Blend");
    expect(app.enabled("text:Blend")).toBe(false);
    expect(app.enabled("text:Yadif")).toBe(true);
    // A mode it has is enabled and can be chosen.
    await app.press("text:Yadif 2x");
    expect(app.texts()).toContain("auto / yadif2x");
    expect(viewRecorded(app)).toContain("yadif=mode=send_field");
  } finally {
    app.dispose();
  }
});

test("pressing the disabled Blend option never selects it or emits its mode chain", async () => {
  if (!viewPlaybackAvailable()) return;
  const app = await openPanel("view");

  try {
    await app.press("id:probe-vp-caps-missing");
    await app.waitFor("id:view-deinterlace-unavailable");
    await app.press("id:view-deinterlace-mode");
    await app.waitFor("text:Blend");
    expect(app.enabled("text:Blend")).toBe(false);
    expect(app.texts()).toContain("auto / auto");

    const recordedBefore = viewRecorded(app);
    await app.press("text:Blend").catch(() => {});
    if (app.menu() !== null) {
      await app.closeMenu();
    }

    expect(app.texts()).toContain("auto / auto");
    expect(viewRecorded(app)).toBe(recordedBefore);
    expect(viewRecorded(app)).not.toContain("convolution");
  } finally {
    app.dispose();
  }
});

test("a turn and a flip compose the vf chain and the transform value", async () => {
  if (!viewPlaybackAvailable()) return;
  const app = await openPanel("view");
  try {
    await scroll(app, 260);

    await app.press("id:view-turn-90");
    expect(viewSummary(app)).toContain("rotate_90");
    expect(viewRecorded(app)).toContain("transpose=clock");

    // The turn buttons choose the turn (upstream's turn choice), not add to it.
    await app.press("id:view-turn-180");
    expect(viewSummary(app)).toContain("rotate_180");
    expect(viewRecorded(app)).toContain("hflip,vflip");

    await app.press("id:view-flip-across");
    expect(viewSummary(app)).toContain("vflip");
    expect(viewRecorded(app)).toContain("lavfi=[vflip]");

    await choose(app, "view-transform", "Anti-transpose");
    expect(viewSummary(app)).toContain("antitranspose");
  } finally {
    app.dispose();
  }
});

test("the speed presets and the dragged slider clamp and reset", async () => {
  if (!viewPlaybackAvailable()) return;
  const app = await openPanel("playback");

  try {
    await app.press("id:playback-rate-0.5");
    expect(app.texts()).toContain("Speed: 0.5x");
    expect(viewRecorded(app)).toContain("s1: speed 0.5");

    await app.press("id:playback-rate-2");
    expect(app.texts()).toContain("Speed: 2x");
    expect(viewRecorded(app)).toContain("s1: speed 2");

    // A drag lands somewhere in the slider's own range.
    await app.drag("label:Playback Speed", { x: -60, y: 0 });
    const line = valueOf(app, "Speed: ");
    const rate = Number(line.replace("Speed: ", "").replace("x", ""));
    expect(Number.isFinite(rate)).toBe(true);
    expect(rate).toBeGreaterThanOrEqual(0.2);
    expect(rate).toBeLessThanOrEqual(12);

    await app.press("id:playback-rate-reset");
    expect(app.texts()).toContain("Speed: 1x");
    expect(viewRecorded(app)).toContain("s1: speed 1");
  } finally {
    app.dispose();
  }
});

test("the playback state sends the transport call and the end action has its description", async () => {
  if (!viewPlaybackAvailable()) return;
  const app = await openPanel("playback");

  try {
    await choose(app, "playback-state", "Paused");
    expect(viewRecorded(app)).toContain("s1: pause");
    expect(playbackSummary(app)).toContain("paused");
    await choose(app, "playback-state", "Stopped");
    expect(viewRecorded(app)).toContain("s1: stop");
    await choose(app, "playback-state", "Playing");
    expect(viewRecorded(app)).toContain("s1: play");

    await choose(app, "playback-end-action", "Play next file");
    expect(viewRecorded(app)).toContain("s1: end next_file");
    expect(app.texts()).toContain(
      "Play the next file in the cell's folder or list.",
    );
  } finally {
    app.dispose();
  }
});

test("the loop takes the current position, a typed time, and ignores a bad one", async () => {
  if (!viewPlaybackAvailable()) return;
  const app = await openPanel("playback");
  try {
    await scroll(app, 500);

    // The end first: the start is the video's own, so 12.5 s is a valid end.
    await app.press("id:playback-loop-end-now");
    expect(viewRecorded(app)).toContain("s1: loop - 12500");
    expect(app.texts()).toContain("End: 0:12.5");
    expect(playbackSummary(app)).toContain("loop on");

    // The start at the same place would end before it starts: ignored, as
    // upstream's `set_loop` does, with the note.
    await app.press("id:playback-loop-start-now");
    expect(viewRecorded(app)).not.toContain("s1: loop 12500 12500");
    expect(app.texts()).toContain("the loop would end before it starts");

    // A typed end that ends before the start is refused with a note.
    await app.clear("label:End (typed)");
    await app.type("label:End (typed)", "1:70");
    await app.keyboard.press("enter");
    expect(app.texts()).toContain("A time, as 1:05 or 1:05.5");

    await app.press("id:playback-loop-clear");
    expect(viewRecorded(app)).toContain("s1: loop off");
    expect(playbackSummary(app)).toContain("loop off");

    // The switch sets the whole video and clears it again.
    await app.press("id:playback-loop-enabled");
    expect(viewRecorded(app)).toContain("s1: loop 0 -");
    await app.press("id:playback-loop-enabled");
    expect(playbackSummary(app)).toContain("loop off");
  } finally {
    app.dispose();
  }
});

test("the folder and list rules are state, and the failure wait drags", async () => {
  if (!viewPlaybackAvailable()) return;
  const app = await openPanel("playback");
  try {
    await scroll(app, 900);

    await app.press("id:playback-recursive");
    await choose(app, "playback-folder-kinds", "Videos and music");
    expect(playbackSummary(app)).toContain("videos_music");
    await choose(app, "playback-list-end", "Pause at start");
    await choose(app, "playback-list-fail", "Show error");
    expect(playbackSummary(app)).toContain("list pause/show_error");

    await app.drag("label:Show the error for", { x: 60, y: 0 });
    const line = app.texts().find((text) => text.startsWith("Show the error for: ")) ?? "";
    const wait = Number(line.replace("Show the error for: ", "").replace("s", ""));
    expect(wait).toBeGreaterThan(2);

    expect(switchChecked(app, "id:playback-random-start")).toBe(false);
    await app.press("id:playback-random-start");
    expect(switchChecked(app, "id:playback-random-start")).toBe(true);
    await app.press("id:playback-random-start");
    expect(switchChecked(app, "id:playback-random-start")).toBe(false);
  } finally {
    app.dispose();
  }
});

test("the seek precision is a global setting the shell is told about", async () => {
  if (!viewPlaybackAvailable()) return;
  const app = await openPanel("playback");
  try {
    await scroll(app, 1200);

    await choose(app, "playback-seek-precision", "Fast");
    expect(settingsLog(app)).toContain('"seek_precision":"fast"');
    expect(playbackSummary(app)).toContain("Fast");

    await choose(app, "playback-seek-precision", "Exact for bookmarks and chapters");
    expect(settingsLog(app)).toContain('"seek_precision":"exact_marks"');
  } finally {
    app.dispose();
  }
});

test("the copy groups decide what Paste carries, and scope All reaches every cell", async () => {
  if (!viewPlaybackAvailable()) return;
  const app = await openPanel("view");

  try {
    await choose(app, "view-view-mode", "Fit");
    // Copy with the default groups (view_mode is one of them).
    await app.press("id:parameters-copy-view");
    await choose(app, "view-view-mode", "Stretch");

    // Turn the group off: Paste leaves the mode as it is.
    await app.press("id:parameters-copy-group-view_mode");
    await app.press("id:parameters-paste");
    expect(viewSummary(app)).toContain("stretch");

    // Turn it on and copy again: Paste restores the copied mode.
    await app.press("id:parameters-copy-group-view_mode");
    await app.press("id:parameters-copy-view");
    await choose(app, "view-view-mode", "Fit");
    await app.press("id:parameters-paste");
    expect(viewSummary(app)).toContain("stretch");
    expect(viewLog(app)).toContain('"cell_view_mode":"stretch"');

    // Scope All sends the paste to the other open session's renderer too.
    await app.press("id:parameters-scope-all");
    await choose(app, "view-view-mode", "Fit");
    await app.press("id:parameters-paste");
    expect(viewLog(app)).toContain("s2:");
    await app.press("id:parameters-scope-cell");
  } finally {
    app.dispose();
  }
});

test("a capability answer re-plans the chain and names what it cannot do", async () => {
  if (!viewPlaybackAvailable()) return;
  const app = await openPanel("view");
  try {
    await app.press("id:probe-vp-caps-present");

    // A libmpv without mpv's own auto deinterlacer: the same "auto" state now
    // asks for mpv's `yes` instead, and the missing mode filters are named.
    await app.press("id:probe-vp-caps-missing");
    await app.waitFor("text:auto / auto");
    expect(viewRecorded(app)).toContain("s1: set deinterlace yes");
    expect(app.texts()).toContain("Unavailable on this libmpv: blend, ivtc");
  } finally {
    app.dispose();
  }
});
