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

test("the seek-others one-shots reach the coordinator", () => {
  const { port, controller } = setup();

  // "Seek Others (Percent)": every cell, the leader included, at the same share
  // of its own duration (`all_seek_percent`).
  controller.seekOthersPercent("a", 0.5);
  expect(controller.lastOutcome()?.commands).toEqual([
    { kind: "seekPercent", cell: "a", fraction: 0.5 },
    { kind: "seekPercent", cell: "b", fraction: 0.5 },
  ]);
  expect(port.cell(controller.handle(), "b").positionMs).toBe(30_000);

  // "Seek Others (Timecode)": the others to this cell's moment, each by its
  // offset in timecode mode. The leader is not moved.
  controller.setMode("timecode");
  controller.seekOthersTimecode("a", 10_000);
  expect(controller.lastOutcome()?.commands).toEqual([
    { kind: "seek", cell: "b", positionMs: 7000 },
  ]);
  // The leader is not moved by the seek-others action.
  expect(controller.cell("a")?.positionMs).toBe(30_000);
});

test("the seek-others one-shots default to the cell's own moment", () => {
  const { port, controller } = setup();
  controller.setMode("timecode");

  controller.seekOthersPercent("a");
  expect(port.executed).toContainEqual({
    kind: "userSeekOthersPercent",
    cell: "a",
    fraction: null,
  });

  controller.seekOthersTimecode("a");
  expect(port.executed).toContainEqual({
    kind: "userSeekOthersTimecode",
    cell: "a",
    positionMs: null,
  });
});

test("the clock, tick and end-of-media drivers reach the coordinator", () => {
  const { port, controller } = setup();
  const handle = controller.handle();
  // `hold_at_end` only applies where seeks go by the time.
  controller.setMode("timecode");

  controller.followClock("a", 5000, 1000);
  expect(port.followsFor(handle)).toEqual([{ cell: "a", timeMs: 5000, nowMs: 1000 }]);

  controller.tick(1400);
  expect(port.ticksFor(handle)).toEqual([1400]);

  controller.noteEndReached("b", 2000);
  expect(port.endsFor(handle)).toEqual([{ cell: "b", nowMs: 2000 }]);

  // The end seam holds the cell on its last frame and says it ended.
  const outcome = controller.lastOutcome();
  expect(outcome?.notes).toEqual([{ kind: "info", cell: "b", text: "Ended" }]);
  expect(controller.cell("b")?.isHeld).toBe(true);
  expect(controller.cell("b")?.hold).toBe("ENDED");
});

test("a viewer seek to the very end lands where it was asked", () => {
  // M2: the fake used to clamp every user seek to `duration - 250`, a rule the
  // Rust coordinator only has on its shared-time (`goTo`) path. A viewer's own
  // seek is exact (`user_seek_absolute`).
  const { controller } = setup();

  controller.seekTo("a", 60_000);

  expect(controller.lastOutcome()?.commands).toEqual([
    { kind: "seek", cell: "a", positionMs: 60_000 },
  ]);
  expect(controller.cell("a")?.positionMs).toBe(60_000);
});

test("two controllers on one port keep their pause state apart", () => {
  // L4: `onSessionState` is scoped to the handle that reported, as Rust's is.
  const port = createMemorySyncPort();
  const first = createSyncController({ port, cells: [film("a", 0, 0), film("b", 0, 0)] });
  const second = createSyncController({ port, cells: [film("a", 0, 0), film("b", 0, 0)] });
  first.attach();
  second.attach();

  first.reportApplied("a", true, null);

  expect(port.cell(first.handle(), "a").isPaused).toBe(true);
  expect(port.cell(second.handle(), "a").isPaused).toBe(false);

  first.dispose();
  second.dispose();
});

test("a frame step on an audio-only cell pauses nobody", () => {
  // L5: upstream emits the step's pause only `if self.video_tracks`.
  const port = createMemorySyncPort();
  const controller = createSyncController({
    port,
    cells: [
      film("a", 5000, 0),
      { ...film("b", 5000, 0), hasVideo: false },
    ],
  });
  controller.attach();
  controller.setPauseSync(true);

  controller.frameStep("b");
  expect(controller.lastOutcome()?.commands).toEqual([]);

  controller.frameStep("a");
  expect(controller.lastOutcome()?.commands).toEqual([{ kind: "pause", cell: "b" }]);

  controller.dispose();
});
