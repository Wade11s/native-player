// The sync actions as `#13`'s registry sees them (P2.4, issue #19).
//
// Upstream's action ids are the contract (`params/actions.py`), so this proves
// every id the file claims to answer really is there, that the cell-taking ones
// hand the viewer's cell to the controller, and — the round-1 finding — that the
// two "Seek Others" one-shots are **implemented** and reach the coordinator
// rather than being described in a comment and missing from the API.

import { expect, test } from "nsh/test";

import { createMemorySyncPort } from "./memorySyncPort";
import { createSyncActionIntents } from "./syncActionIntents";
import { createSyncController } from "./syncController";
import type { CellDescriptor } from "./types";

function film(cell: string, positionMs: number): CellDescriptor {
  return {
    cell,
    durationMs: 60_000,
    positionMs,
    isPaused: false,
    rate: 1,
    syncOffsetMs: 0,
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
  const controller = createSyncController({ port, cells: [film("a", 10_000), film("b", 0)] });
  controller.attach();
  return { port, controller };
}

test("every upstream action id is offered, with the ones the review found missing", () => {
  const ids = createSyncActionIntents().map((intent) => intent.id);

  for (const id of [
    "Offset +1 Frame",
    "Offset -1 Frame",
    "Offset +0.1 s",
    "Offset -0.1 s",
    "Offset +1 s",
    "Offset -1 s",
    "Offset Reset",
    "Clear Offsets",
    "Line Up Here",
    "Seek Sync (Disabled)",
    "Seek Sync (Percent)",
    "Seek Sync (Timecode)",
    "Sync Play / Pause",
    "Sync Speed",
    "Sync Zoom and Position",
    // `params/actions.py:1479,1486,1489`.
    "Seek Others (Percent)",
    "Seek Others (Timecode)",
    "Sync Others (Zoom and Position)",
  ]) {
    expect(ids).toContain(id);
  }
});

test("seek others percent sends every cell to the active cell's own share", () => {
  const { port, controller } = setup();
  const intent = createSyncActionIntents().find(
    (entry) => entry.id === "Seek Others (Percent)",
  );
  expect(intent).toBeDefined();

  intent?.run(controller, "a");

  expect(controller.lastOutcome()?.commands).toEqual([
    { kind: "seekPercent", cell: "a", fraction: 1 / 6 },
    { kind: "seekPercent", cell: "b", fraction: 1 / 6 },
  ]);
  expect(port.cell(controller.handle(), "b").positionMs).toBe(10_000);

  controller.dispose();
});

test("seek others timecode sends the others to the active cell's moment only", () => {
  const { controller } = setup();
  controller.setMode("timecode");
  const intent = createSyncActionIntents().find(
    (entry) => entry.id === "Seek Others (Timecode)",
  );
  expect(intent).toBeDefined();

  intent?.run(controller, "a");

  expect(controller.lastOutcome()?.commands).toEqual([
    { kind: "seek", cell: "b", positionMs: 10_000 },
  ]);
  expect(controller.cell("b")?.positionMs).toBe(10_000);

  controller.dispose();
});

test("the toggles and modes answer the configuration they switch", () => {
  const { controller } = setup();
  const byId = new Map(createSyncActionIntents().map((entry) => [entry.id, entry]));

  byId.get("Seek Sync (Percent)")?.run(controller, "a");
  expect(controller.state().config.seekSyncMode).toBe("percent");

  byId.get("Sync Play / Pause")?.run(controller, "a");
  expect(controller.state().config.pauseSync).toBe(true);

  byId.get("Sync Speed")?.run(controller, "a");
  expect(controller.state().config.rateSync).toBe(true);

  byId.get("Sync Zoom and Position")?.run(controller, "a");
  expect(controller.state().config.viewSync).toBe(true);

  controller.dispose();
});
