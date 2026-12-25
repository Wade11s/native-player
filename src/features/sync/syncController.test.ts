// The sync controller over the in-memory port (P2.4, issue #19).
//
// What this proves, with no native module, no session and no mpv:
//
// - every viewer action reaches the port as the exact `SyncAction`;
// - the state the port answers is what the controller publishes;
// - the commands a seek/pause/rate/view plans are what the shell applies, and
//   a broadcast's token is carried for the report back;
// - the offset commands (typed, ±frame, ±0.1 s, ±1 s, reset, reset all) reach
//   the coordinator and the offset text follows;
// - opening a playlist is silent, and a new file resets the offset;
// - a refusal becomes the notice, never an exception.
//
// The controller's own rules are Rust's; this file is about the wiring.

import { expect, test } from "nsh/test";

import { createMemorySyncPort } from "./memorySyncPort";
import { createSyncController, INITIAL_SYNC_STATE } from "./syncController";
import type { CellDescriptor } from "./types";

/** A 60 s film at 50 fps (one frame is 20 ms). */
function film(cell: string, positionMs: number, offsetMs: number, paused = false): CellDescriptor {
  return {
    cell,
    sessionId: `${cell}-session`,
    durationMs: 60_000,
    positionMs,
    isPaused: paused,
    rate: 1,
    syncOffsetMs: offsetMs,
    isInitialized: true,
    isSeekable: true,
    isLive: false,
    isHidden: false,
    msPerFrame: 20,
    uri: `/videos/${cell}.mp4`,
  };
}

function setup() {
  const port = createMemorySyncPort();
  const controller = createSyncController({
    port,
    cells: [film("a", 10_000, 0), film("b", 7000, -3000)],
  });
  controller.attach();
  return { port, controller };
}

test("attaching creates the coordinator and registers every cell", () => {
  const { port, controller } = setup();
  expect(controller.state().cells.map((cell) => cell.cell)).toEqual(["a", "b"]);
  expect(port.count()).toBe(1);
  expect(controller.cell("b")?.offsetTxt).toBe("-0:03");

  controller.dispose();
  expect(port.count()).toBe(0);
  expect(controller.state()).toEqual(INITIAL_SYNC_STATE);
  expect(controller.lastOutcome()).toBeNull();
});

test("the seek mode reaches the coordinator and persists its setting", () => {
  const { port, controller } = setup();

  controller.setMode("timecode");

  expect(controller.state().config.seekSyncMode).toBe("timecode");
  expect(port.writesFor(controller.handle())).toContainEqual([
    "playlist/seek_sync_mode",
    "timecode",
  ]);
});

test("the three switches reach the coordinator", () => {
  const { controller } = setup();

  controller.setPauseSync(true);
  controller.setRateSync(true);
  controller.setViewSync(true);

  const config = controller.state().config;
  expect(config.pauseSync).toBe(true);
  expect(config.rateSync).toBe(true);
  expect(config.viewSync).toBe(true);
});

test("a timecode seek plans the others by their offsets and never the leader", () => {
  const { controller } = setup();
  controller.setMode("timecode");

  controller.seekTo("a", 10_000);

  const commands = controller.lastOutcome()?.commands ?? [];
  expect(commands).toEqual([
    { kind: "seek", cell: "a", positionMs: 10_000 },
    { kind: "seek", cell: "b", positionMs: 7000 },
  ]);
});

test("a percent seek plans the others by the fraction", () => {
  const { controller } = setup();
  controller.setMode("percent");

  controller.seekPercent("a", 0.5);

  const commands = controller.lastOutcome()?.commands ?? [];
  expect(commands[0]).toEqual({ kind: "seek", cell: "a", positionMs: 30_000 });
  expect(commands[1]).toEqual({ kind: "seekPercent", cell: "b", fraction: 0.5 });
});

test("disabled keeps a seek to its own cell", () => {
  const { controller } = setup();

  controller.seekTo("a", 20_000);

  expect(controller.lastOutcome()?.commands).toEqual([
    { kind: "seek", cell: "a", positionMs: 20_000 },
  ]);
});

test("a pause broadcast carries a token and one transition per cell", () => {
  const { controller } = setup();
  controller.setPauseSync(true);

  controller.playPause("a", true);

  const outcome = controller.lastOutcome();
  expect(outcome?.token).toBe(1);
  expect(outcome?.commands).toEqual([
    { kind: "pause", cell: "a" },
    { kind: "pause", cell: "b" },
  ]);

  // The shell reports what it applied with the token; nothing more is planned.
  controller.reportApplied("b", true, outcome?.token ?? null);
  expect(controller.lastOutcome()?.commands).toEqual([]);
});

test("speeds follow when synced, and views reach the six-field patch", () => {
  const { controller } = setup();
  controller.setRateSync(true);

  controller.setRate("a", 1.5);
  expect(controller.lastOutcome()?.commands).toEqual([
    { kind: "setRate", cell: "a", rate: 1.5 },
    { kind: "setRate", cell: "b", rate: 1.5 },
  ]);

  controller.setViewSync(true);
  const patch = { zoom: 1.5, anchor: "top_left", x: 0.25, y: -0.5, shift: "free", zoomAt: true };
  controller.setView("a", patch);
  expect(controller.lastOutcome()?.commands).toEqual([
    { kind: "view", cell: "b", patch },
  ]);
});

test("the offset commands move the cell and answer the bar's text", () => {
  const { controller } = setup();
  controller.setMode("timecode");

  // A frame at 50 fps: +20 ms from -3000.
  controller.shiftOffsetFrames("b", 1);
  expect(controller.cell("b")?.syncOffsetMs).toBe(-2980);
  expect(controller.cell("b")?.offsetTxt).toBe("-0:02.980");
  expect(controller.lastOutcome()?.commands).toEqual([
    { kind: "seek", cell: "b", positionMs: 7020 },
  ]);

  controller.shiftOffset("b", -100);
  expect(controller.cell("b")?.syncOffsetMs).toBe(-3080);

  controller.setOffset("b", -3000);
  expect(controller.cell("b")?.offsetTxt).toBe("-0:03");

  controller.resetOffset("b");
  expect(controller.cell("b")?.syncOffsetMs).toBe(0);

  controller.shiftOffset("a", 1000);
  controller.resetAllOffsets();
  expect(controller.state().cells.every((cell) => cell.syncOffsetMs === 0)).toBe(true);
});

test("opening a playlist applies its settings and offsets silently", () => {
  const { controller } = setup();
  const config = {
    seekSyncMode: "timecode" as const,
    viewSync: true,
    pauseSync: true,
    rateSync: true,
    seekSteps: { shortS: 5, mediumS: 15, longS: 30 },
  };

  controller.applyPlaylist(config, [
    ["a", 0],
    ["b", -3000],
  ]);

  expect(controller.lastOutcome()?.commands).toEqual([]);
  expect(controller.lastOutcome()?.playlistWrites).toEqual([]);
  expect(controller.state().config.seekSyncMode).toBe("timecode");
  expect(controller.cell("b")?.syncOffsetMs).toBe(-3000);

  // The next action does sync, with the loaded settings.
  controller.seekTo("a", 10_000);
  expect(controller.lastOutcome()?.commands).toContainEqual({
    kind: "seek",
    cell: "b",
    positionMs: 7000,
  });
});

test("a new file resets the offset and a reload keeps it", () => {
  const { controller } = setup();

  controller.fileChanged("b", {
    uri: "/videos/b.mp4",
    sameFile: true,
    syncOffsetMs: -3000,
  });
  expect(controller.cell("b")?.syncOffsetMs).toBe(-3000);

  controller.fileChanged("b", { uri: "/videos/c.mp4", sameFile: false, durationMs: 30_000 });
  expect(controller.cell("b")?.syncOffsetMs).toBe(0);
});

test("a refusal becomes the notice and leaves the state alone", () => {
  const { controller } = setup();

  controller.seekTo("missing", 1000);

  expect(controller.notice()).toContain("Sync:");
  expect(controller.notice()).toContain("missing");
  expect(controller.state().cells).toHaveLength(2);
});

test("a report updates the cell and never plans anything", () => {
  const { controller } = setup();

  controller.report({ cell: "a", positionMs: 12_000, isPaused: true, rate: 2 });

  expect(controller.cell("a")?.positionMs).toBe(12_000);
  expect(controller.cell("a")?.isPaused).toBe(true);
  expect(controller.cell("a")?.rate).toBe(2);
  expect(controller.lastOutcome()).toBeNull();
});

test("the dialog is opened for a registered cell only", () => {
  const { controller } = setup();

  controller.openOffsetDialog("b");
  expect(controller.dialogCell()).toBe("b");
  expect(controller.isDialogOpen()).toBe(true);

  controller.closeOffsetDialog();
  expect(controller.dialogCell()).toBeNull();

  controller.openOffsetDialog("missing");
  expect(controller.dialogCell()).toBeNull();
});
