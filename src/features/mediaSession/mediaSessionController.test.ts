// The media session controller's rules (P2.7, issue #22), with no native
// module, no session, no media key and no Objective-C object.
//
// What each test proves:
//
// - creating adopts the snapshot and the setting's value, and a refused
//   creation leaves a controller with no handle and a notice (no exception);
// - the context is **reported, not pushed**: `setContext` calls the port once
//   and does not push a dictionary;
// - `refresh` and `tick` hand every effect to the shell in order, which is the
//   only way a system callback ever reaches the engine;
// - the toggle persists through the port and the snapshot follows it;
// - a refused call becomes the notice and the last good snapshot stays;
// - `dispose` releases the handle exactly once, two controllers are
//   independent, and twenty create/dispose cycles leave one press one effect —
//   the acceptance criterion's "opening and closing 20 cells then pressing
//   Pause once pauses once", at the controller/port seam.
import { expect, test } from "nsh/test";

import { createMediaSessionController } from "./mediaSessionController";
import {
  activeSnapshot,
  createMemoryMediaSessionPort,
  idleSnapshot,
} from "./memoryMediaSessionPort";
import { formatVideoCount } from "./types";

test("creating adopts the snapshot and the setting's value", () => {
  const port = createMemoryMediaSessionPort(activeSnapshot("Stage Clip"));
  const controller = createMediaSessionController({ port });

  expect(controller.handle()).toBe("memory-media-session-1");
  expect(controller.snapshot()?.sessionActive).toBe(true);
  expect(controller.isEnabled()).toBe(true);
  expect(controller.refreshIntervalMs).toBe(1000);
  expect(controller.notice()).toBe(null);
  controller.dispose();
});

test("a refused creation leaves a controller with a notice, never an exception", () => {
  const port = createMemoryMediaSessionPort();
  port.create = () => {
    throw new Error("the macOS Now Playing center is unavailable");
  };
  const controller = createMediaSessionController({ port, native: true });

  expect(controller.handle()).toBe(null);
  expect(controller.snapshot()).toBe(null);
  expect(controller.notice()).toMatch(/unavailable/);
  // Nothing to dispose: no handle was created.
  controller.dispose();
  expect(port.handles().length).toBe(0);
});

test("the context is stored through the port and pushes nothing", () => {
  const port = createMemoryMediaSessionPort(activeSnapshot("Before"));
  const controller = createMediaSessionController({ port });
  port.setSnapshot(activeSnapshot("After"));
  const callsBefore = port.calls.length;

  controller.setContext({
    cells: [{ id: "a", title: "After", uriName: "a.mp4" }],
    activeCellId: "a",
    anyUnpaused: true,
  });

  expect(port.calls.length).toBe(callsBefore + 1);
  expect(port.calls[callsBefore].method).toBe("setContext");
  expect(port.contextOf("memory-media-session-1")?.activeCellId).toBe("a");
  controller.dispose();
});

test("refresh hands every effect to the shell in order", () => {
  const port = createMemoryMediaSessionPort(activeSnapshot("A"));
  const applied: string[] = [];
  const controller = createMediaSessionController({
    port,
    applyEffect: (effect) => applied.push(JSON.stringify(effect)),
  });

  port.nextEffects = [
    { kind: "triggerAction", actionId: "playback.playPause" },
    { kind: "forgetMinimizePause" },
  ];
  const result = controller.refresh();

  expect(result?.snapshot.sessionActive).toBe(true);
  expect(applied).toEqual([
    JSON.stringify({ kind: "triggerAction", actionId: "playback.playPause" }),
    JSON.stringify({ kind: "forgetMinimizePause" }),
  ]);
  controller.dispose();
});

test("tick drains the system's commands and applies their effects", () => {
  const port = createMemoryMediaSessionPort(activeSnapshot("A"));
  const applied: string[] = [];
  const controller = createMediaSessionController({
    port,
    applyEffect: (effect) => applied.push(effect.kind),
  });

  port.nextStatuses = [0, 0];
  port.nextEffects = [{ kind: "activateWindow" }];
  expect(controller.tick()).toBe(2);
  expect(applied).toEqual(["activateWindow"]);
  controller.dispose();
});

test("the toggle goes through the port and the snapshot follows it", () => {
  const port = createMemoryMediaSessionPort(activeSnapshot("A"));
  const controller = createMediaSessionController({ port });

  controller.setEnabled(false);
  expect(port.enabledOf("memory-media-session-1")).toBe(false);
  expect(controller.isEnabled()).toBe(false);
  expect(controller.snapshot()?.sessionActive).toBe(false);
  expect(controller.snapshot()?.targets).toBe(0);

  controller.setEnabled(true);
  expect(controller.isEnabled()).toBe(true);
  expect(controller.snapshot()?.targets).toBe(6);
  controller.dispose();
});

test("a command answers its status and its seek effect reaches the shell", () => {
  const port = createMemoryMediaSessionPort(activeSnapshot("A"));
  const applied: string[] = [];
  const controller = createMediaSessionController({
    port,
    applyEffect: (effect) => applied.push(`${effect.kind}:${"cellId" in effect ? effect.cellId : ""}`),
  });

  port.nextEffects = [{ kind: "seekAbsolute", cellId: "stage-cell", positionMs: 12_345 }];
  port.nextStatus = 0;
  expect(controller.handleCommand("changePlaybackPositionCommand", 12.345)).toBe(0);
  expect(applied).toEqual(["seekAbsolute:stage-cell"]);

  port.nextStatus = 100;
  expect(controller.handleCommand("playCommand", null)).toBe(100);
  controller.dispose();
});

test("a refused call becomes the notice and the last good snapshot stays", () => {
  const port = createMemoryMediaSessionPort(activeSnapshot("A"));
  const controller = createMediaSessionController({ port });
  const before = controller.snapshot();

  port.refresh = () => {
    throw new Error("no media session handle");
  };
  expect(controller.refresh()).toBe(null);
  expect(controller.notice()).toBe("no media session handle");
  expect(controller.snapshot()).toBe(before);
  controller.clearNotice();
  expect(controller.notice()).toBe(null);
  controller.dispose();
});

test("dispose releases the handle exactly once and is idempotent", () => {
  const port = createMemoryMediaSessionPort(activeSnapshot("A"));
  const controller = createMediaSessionController({ port });

  controller.dispose();
  controller.dispose();

  const destroys = port.calls.filter((call) => call.method === "destroy");
  expect(destroys.length).toBe(1);
  expect(controller.handle()).toBe(null);
  expect(port.handles().length).toBe(0);
});

test("two controllers hold independent handles", () => {
  const port = createMemoryMediaSessionPort(activeSnapshot("One"));
  const one = createMediaSessionController({ port });
  port.setSnapshot(activeSnapshot("Two"));
  const two = createMediaSessionController({ port });

  expect(one.handle()).toBe("memory-media-session-1");
  expect(two.handle()).toBe("memory-media-session-2");
  expect(port.handles().length).toBe(2);

  one.dispose();
  expect(one.handle()).toBe(null);
  expect(port.handles()).toEqual(["memory-media-session-2"]);
  expect(two.handle()).toBe("memory-media-session-2");

  // Disposing one controller's handle never touches the other's.
  expect(() => two.setEnabled(false)).not.toThrow();
  expect(port.enabledOf("memory-media-session-2")).toBe(false);
  two.dispose();
  expect(port.handles().length).toBe(0);
});

test("twenty create/dispose cycles then one pause press runs one effect", () => {
  const port = createMemoryMediaSessionPort(activeSnapshot("A"));

  for (let cycle = 0; cycle < 20; cycle += 1) {
    const controller = createMediaSessionController({ port });
    expect(controller.handle()).not.toBe(null);
    expect(port.handles().length).toBe(1);
    controller.dispose();
    expect(port.handles().length).toBe(0);
  }

  const effects: string[] = [];
  const controller = createMediaSessionController({
    port,
    applyEffect: (effect) => effects.push(effect.kind),
  });
  port.nextEffects = [
    { kind: "triggerAction", actionId: "playback.pause" },
  ];
  controller.handleCommand("pauseCommand", null);

  expect(effects).toEqual(["triggerAction"]);
  controller.dispose();
  expect(port.handles().length).toBe(0);
});

test("an idle session costs nothing: refresh and tick are no-ops after dispose", () => {
  const port = createMemoryMediaSessionPort(idleSnapshot());
  const controller = createMediaSessionController({ port });
  expect(controller.isEnabled()).toBe(false);

  controller.dispose();
  const calls = port.calls.length;
  expect(controller.refresh()).toBe(null);
  expect(controller.tick()).toBe(0);
  expect(controller.handleCommand("pauseCommand")).toBe(null);
  controller.setEnabled(true);
  controller.setContext({ cells: [] });
  expect(port.calls.length).toBe(calls);
});

test("upstream's video-count title is grouped in English", () => {
  expect(formatVideoCount(0)).toBe("Videos: 0");
  expect(formatVideoCount(40)).toBe("Videos: 40");
  expect(formatVideoCount(1234)).toBe("Videos: 1,234");
  expect(formatVideoCount(1_000_000)).toBe("Videos: 1,000,000");
});
