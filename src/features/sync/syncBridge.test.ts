// The production port over `player-core`'s `Sync` (P2.4, issue #19).
//
// Two halves, as issue #15's settings bridge and issue #16's loop bridge do:
//
// 1. the JSON translation, with an injected module object, including the
//    refusals that must never throw silently;
// 2. one end-to-end call to the **real** Rust module in pure headless
//    `nsh test` (the `ActionCommands`/`PlaylistCodec` pattern): create a
//    coordinator, register two cells, execute a timecode seek, read the offset
//    text and the snapshot, destroy it. No session, no mpv.
//
// The real-module block skips itself when the module is not callable from the
// test file (`--target` runs run it in the host process instead).

import { expect, test } from "nsh/test";
import { Sync } from "player-core";

import { rustSyncPort, type SyncModule } from "./syncBridge";
import type { CellDescriptor } from "./types";

const TARGET_ONLY_ERROR = "is not available in the test file under --target";

/** Whether this is a pure headless run where the module is callable. */
function moduleReachable(): boolean {
  try {
    Sync.count();
    return true;
  } catch (error) {
    expect(String(error)).toContain(TARGET_ONLY_ERROR);
    return false;
  }
}

/** An envelope. */
function ok(value: Record<string, unknown>): string {
  return JSON.stringify({ ok: true, ...value });
}

/** A descriptor as the bridge serializes it. */
const cellA: CellDescriptor = {
  cell: "a",
  sessionId: "a",
  durationMs: 60_000,
  positionMs: 0,
  isPaused: false,
  rate: 1,
  syncOffsetMs: 0,
  isInitialized: true,
  isSeekable: true,
  isLive: false,
  isHidden: false,
  msPerFrame: 20,
  uri: "/videos/a.mp4",
};

/** A fake module that answers the exact shapes Rust's bridge produces. */
function fakeModule() {
  const calls: [string, ...unknown[]][] = [];
  let created = 0;
  const record = (name: string, ...args: unknown[]) => {
    calls.push([name, ...args]);
  };

  const module: SyncModule = {
    create() {
      created += 1;
      record("create");
      return `sync-${created}`;
    },
    destroy(handle) {
      record("destroy", handle);
      return true;
    },
    count() {
      return created;
    },
    snapshot(handle) {
      record("snapshot", handle);
      return ok({
        state: {
          config: {
            seekSyncMode: "timecode",
            viewSync: false,
            pauseSync: true,
            rateSync: false,
            seekSteps: { shortS: 5, mediumS: 15, longS: 30 },
          },
          lastToken: 3,
          cells: [
            {
              cell: "a",
              sessionId: "a",
              syncOffsetMs: -3000,
              offsetTxt: "-0:03",
              hold: "WAITING",
              isHeld: true,
              isPausedAfter: true,
              isPaused: true,
              isInitialized: true,
              durationMs: 60_000,
              positionMs: 7000,
              rate: 1,
            },
          ],
          hasOffsets: true,
          isLinedUpOnPlay: true,
        },
      });
    },
    registerCell(handle, cellJson) {
      record("registerCell", handle, cellJson);
      return ok({});
    },
    unregisterCell(handle, cell) {
      record("unregisterCell", handle, cell);
      return ok({ removed: true });
    },
    observe(handle, observationJson) {
      record("observe", handle, observationJson);
      return ok({});
    },
    setActive(handle, cell) {
      record("setActive", handle, cell);
      return ok({});
    },
    execute(handle, actionJson) {
      record("execute", handle, actionJson);
      return ok({
        outcome: {
          commands: [
            { kind: "seek", cell: "a", positionMs: 10_000 },
            { kind: "seekPercent", cell: "b", fraction: 0.5 },
            { kind: "setRate", cell: "b", rate: 1.5 },
            { kind: "play", cell: "b" },
            { kind: "view", cell: "b", patch: { zoom: 2 } },
          ],
          notes: [
            { kind: "offsetNote", cell: "a", text: "-0:03" },
            { kind: "info", cell: "a", text: "Sync offset: -0:03" },
          ],
          playlistWrites: [["playlist/seek_sync_mode", "timecode"]],
          token: 4,
          suppressed: false,
        },
      });
    },
    onSessionState(handle, cell, paused, token) {
      record("onSessionState", handle, cell, paused, token);
      return ok({
        outcome: { commands: [], notes: [], playlistWrites: [], token: null, suppressed: true },
      });
    },
    followClock(handle, cell, timeMs, nowMs) {
      record("followClock", handle, cell, timeMs, nowMs);
      return ok({
        outcome: {
          commands: [{ kind: "seek", cell: "b", positionMs: 2000 }],
          notes: [{ kind: "info", cell: "b", text: "Starts in 0:02" }],
          playlistWrites: [],
          token: null,
          source: "a",
          suppressed: false,
        },
      });
    },
    tick(handle, nowMs) {
      record("tick", handle, nowMs);
      return ok({
        outcome: { commands: [], notes: [], playlistWrites: [], token: null, suppressed: false },
      });
    },
    noteEndReached(handle, cell, nowMs) {
      record("noteEndReached", handle, cell, nowMs);
      return ok({
        outcome: {
          commands: [{ kind: "pause", cell }],
          notes: [{ kind: "info", cell, text: "Ended" }],
          playlistWrites: [],
          token: null,
          suppressed: false,
        },
      });
    },
    configFromPlaylist(text) {
      record("configFromPlaylist", text);
      return ok({
        config: {
          seekSyncMode: "percent",
          viewSync: true,
          pauseSync: false,
          rateSync: true,
          seekSteps: { shortS: 1.5, mediumS: 15, longS: 30 },
        },
      });
    },
    offsetsFromPlaylist(text) {
      record("offsetsFromPlaylist", text);
      return ok({ offsets: [{ uri: "/videos/a.mp4", syncOffsetMs: -3000 }] });
    },
    offsetText(offsetMs) {
      record("offsetText", offsetMs);
      return ok({ text: offsetMs === 0 ? "0:00" : "+0:03" });
    },
    seekStepMs(seconds) {
      record("seekStepMs", seconds);
      return ok({ ms: Math.round(seconds * 1000) });
    },
    sharedTime(handle, cell, timeMs) {
      record("sharedTime", handle, cell, timeMs);
      return ok({ sharedMs: timeMs - -3000 });
    },
    goTo(handle, cell, sharedMs) {
      record("goTo", handle, cell, sharedMs);
      return ok({
        commands: [{ kind: "seek", cell, positionMs: sharedMs - 3000 }],
        notes: [{ kind: "info", cell, text: "Ended" }],
      });
    },
    cellState(handle, cell) {
      record("cellState", handle, cell);
      return ok({
        ok: true,
        cell,
        syncOffsetMs: -3000,
        offsetTxt: "-0:03",
        hold: null,
        isHeld: false,
        isPausedAfter: true,
        isPaused: false,
        positionMs: 7000,
        durationMs: 60_000,
        sharedMs: 10_000,
      });
    },
    stepForSlot(configJson, slot) {
      record("stepForSlot", configJson, slot);
      return ok({ ms: 1500 });
    },
  };

  return { module, calls };
}

test("the port parses the state Rust answers", () => {
  const { module } = fakeModule();
  const port = rustSyncPort(module);
  const handle = port.create();
  expect(handle).toBe("sync-1");

  const state = port.snapshot(handle);
  expect(state.config.seekSyncMode).toBe("timecode");
  expect(state.config.pauseSync).toBe(true);
  expect(state.config.seekSteps.mediumS).toBe(15);
  expect(state.lastToken).toBe(3);
  expect(state.cells[0].offsetTxt).toBe("-0:03");
  expect(state.cells[0].hold).toBe("WAITING");
  expect(state.hasOffsets).toBe(true);
  expect(state.isLinedUpOnPlay).toBe(true);
});

test("the port parses every command kind and the notes", () => {
  const { module } = fakeModule();
  const port = rustSyncPort(module);
  const handle = port.create();

  const outcome = port.execute(handle, { kind: "userSeek", cell: "a", positionMs: 10_000 });

  expect(outcome.commands).toEqual([
    { kind: "seek", cell: "a", positionMs: 10_000 },
    { kind: "seekPercent", cell: "b", fraction: 0.5 },
    { kind: "setRate", cell: "b", rate: 1.5 },
    { kind: "play", cell: "b" },
    { kind: "view", cell: "b", patch: { zoom: 2 } },
  ]);
  expect(outcome.notes).toEqual([
    { kind: "offsetNote", cell: "a", text: "-0:03" },
    { kind: "info", cell: "a", text: "Sync offset: -0:03" },
  ]);
  expect(outcome.playlistWrites).toEqual([["playlist/seek_sync_mode", "timecode"]]);
  expect(outcome.token).toBe(4);
  expect(outcome.suppressed).toBe(false);
});

test("the port serializes what it registers", () => {
  const { module, calls } = fakeModule();
  const port = rustSyncPort(module);
  const handle = port.create();

  port.registerCell(handle, cellA);
  port.observe(handle, { cell: "a", positionMs: 1000, isPaused: true });

  const register = calls.find((call) => call[0] === "registerCell");
  expect(register?.[1]).toBe(handle);
  const descriptor = JSON.parse(String(register?.[2])) as Record<string, unknown>;
  expect(descriptor.cell).toBe("a");
  expect(descriptor.msPerFrame).toBe(20);
  expect(descriptor.syncOffsetMs).toBe(0);

  const observe = calls.find((call) => call[0] === "observe");
  expect(JSON.parse(String(observe?.[2]))).toEqual({
    cell: "a",
    positionMs: 1000,
    isPaused: true,
  });
});

test("the pure helpers parse their values", () => {
  const { module } = fakeModule();
  const port = rustSyncPort(module);
  const handle = port.create();

  expect(port.offsetText(3000)).toBe("+0:03");
  expect(port.offsetText(0)).toBe("0:00");
  expect(port.seekStepMs(1.5)).toBe(1500);
  expect(port.sharedTime(handle, "a", 10_000)).toBe(13_000);
  expect(port.goTo(handle, "a", 10_000)).toEqual({
    commands: [{ kind: "seek", cell: "a", positionMs: 7000 }],
    notes: [{ kind: "info", cell: "a", text: "Ended" }],
  });
  expect(
    port.configFromPlaylist('{"settings":{"seekSyncMode":"percent"}}').seekSteps.shortS,
  ).toBe(1.5);
  expect(port.offsetsFromPlaylist("{}")).toEqual([
    { uri: "/videos/a.mp4", syncOffsetMs: -3000 },
  ]);
});

test("a refusal throws the bridge's own message", () => {
  const { module } = fakeModule();
  const refusing: SyncModule = {
    ...module,
    execute: () => JSON.stringify({ ok: false, error: "no sync cell missing" }),
    snapshot: () => "not json",
  };
  const port = rustSyncPort(refusing);
  const handle = port.create();

  let refusal = "";
  try {
    port.execute(handle, { kind: "userSeek", cell: "missing", positionMs: 0 });
  } catch (error) {
    refusal = String(error);
  }
  expect(refusal).toContain("no sync cell missing");

  let unreadable = "";
  try {
    port.snapshot(handle);
  } catch (error) {
    unreadable = String(error);
  }
  expect(unreadable).toContain("unreadable JSON");
});

test("the real Rust module answers through the port, end to end", () => {
  if (!moduleReachable()) return;

  const port = rustSyncPort();
  const handle = port.create();

  port.registerCell(handle, cellA);
  port.registerCell(handle, {
    ...cellA,
    cell: "b",
    sessionId: "b",
    positionMs: 0,
    syncOffsetMs: -3000,
    uri: "/videos/b.mp4",
  });
  port.setActive(handle, "a");

  port.execute(handle, { kind: "setSeekSyncMode", mode: "timecode" });
  const outcome = port.execute(handle, { kind: "userSeek", cell: "a", positionMs: 10_000 });
  expect(outcome.commands).toEqual([
    { kind: "seek", cell: "a", positionMs: 10_000 },
    { kind: "seek", cell: "b", positionMs: 7000 },
  ]);

  const state = port.snapshot(handle);
  expect(state.config.seekSyncMode).toBe("timecode");
  expect(state.cells.map((cell) => cell.offsetTxt)).toEqual(["0:00", "-0:03"]);

  expect(port.offsetText(-3000)).toBe("-0:03");
  expect(port.seekStepMs(1.5)).toBe(1500);
  expect(port.sharedTime(handle, "b", 7000)).toBe(10_000);
  expect(port.cellState(handle, "b").offsetTxt).toBe("-0:03");
  expect(port.stepForSlot(state.config, "long")).toBe(30_000);

  // The end seam holds `b` on its last frame (60 s less `END_HOLD_MS`).
  const ended = port.noteEndReached(handle, "b", 2000);
  expect(ended.commands).toContainEqual({ kind: "seek", cell: "b", positionMs: 59_750 });
  expect(ended.notes).toContainEqual({ kind: "info", cell: "b", text: "Ended" });

  // The continuous-clock driver takes it back in: the shared time at `a`'s 5000
  // is 2000 in `b`'s file (5000 - 3000), so it plays again there.
  const followed = port.followClock(handle, "a", 5000, 1000);
  expect(followed.commands).toEqual([
    { kind: "play", cell: "b" },
    { kind: "seek", cell: "b", positionMs: 2000 },
  ]);

  // Nothing is due at this clock, so the tick is empty.
  expect(port.tick(handle, 1000).commands).toEqual([]);

  // `goTo` carries its notes as well as its seek (L2): an offset of -3000 at a
  // shared 1000 puts it 2000 before its start, so it waits and says so.
  const goTo = port.goTo(handle, "b", 1000);
  expect(goTo.commands).toEqual([{ kind: "seek", cell: "b", positionMs: 0 }]);
  expect(goTo.notes).toContainEqual({ kind: "info", cell: "b", text: "Starts in 0:02" });

  // A sink's echo with the broadcast's token: nothing more, and suppressed
  // only for a token that is not the last one.
  const echo = port.onSessionState(handle, "b", true, outcome.token);
  expect(echo.commands).toEqual([]);

  expect(port.destroy(handle)).toBe(true);
  expect(() => port.snapshot(handle)).toThrow();
});
