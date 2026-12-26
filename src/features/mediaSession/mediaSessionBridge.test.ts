// The media session bridge's rules (P2.7, issue #22), with no native module.
//
// What each test proves:
//
// - every call reaches the module with the arguments the contract names (the
//   config as JSON, the handle, the command and its `positionTime`);
// - a refusal (`{"ok": false, …}`) and unreadable JSON become thrown `Error`s
//   with the bridge's message, never a silent half-applied state;
// - a snapshot with a key that is not one of the six throws instead of being
//   shown as a media key;
// - the effects are parsed into typed values, and the scrub's status survives.
import { expect, test } from "nsh/test";

import { createRustMediaSessionPort, type MediaSessionModule } from "./mediaSessionBridge";
import { activeSnapshot } from "./memoryMediaSessionPort";

function envelope(extra: Record<string, unknown>): string {
  return JSON.stringify({ ok: true, ...extra });
}

/** A module that records every call and answers what the test decides. */
function recordingModule(answers: {
  created?: string;
  refresh?: string;
  setContext?: string;
  snapshot?: string;
  handleCommand?: string;
  poll?: string;
  raiseWindow?: string;
  setEnabled?: string;
}) {
  const calls: { method: string; args: readonly unknown[] }[] = [];
  const record = (method: string, answer: string) =>
    (...args: unknown[]): string => {
      calls.push({ method, args });
      return answer;
    };
  const module: MediaSessionModule = {
    create: record("create", answers.created ?? envelope({ handle: "h1", snapshot: activeSnapshot("A"), effects: [] })),
    createNative: record(
      "createNative",
      answers.created ?? envelope({ handle: "h1", snapshot: activeSnapshot("A"), effects: [] }),
    ),
    setContext: record("setContext", answers.setContext ?? envelope({ snapshot: activeSnapshot("A") })),
    refresh: record(
      "refresh",
      answers.refresh ?? envelope({ snapshot: activeSnapshot("A"), effects: [] }),
    ),
    setEnabled: record(
      "setEnabled",
      answers.setEnabled ?? envelope({ snapshot: activeSnapshot("A"), effects: [] }),
    ),
    handleCommand: record(
      "handleCommand",
      answers.handleCommand ?? envelope({ snapshot: activeSnapshot("A"), effects: [], status: 0 }),
    ),
    poll: record(
      "poll",
      answers.poll ?? envelope({ snapshot: activeSnapshot("A"), effects: [], statuses: [0, 100] }),
    ),
    raiseWindow: record(
      "raiseWindow",
      answers.raiseWindow ?? envelope({ snapshot: activeSnapshot("A"), effects: [] }),
    ),
    snapshot: record("snapshot", answers.snapshot ?? envelope({ snapshot: activeSnapshot("A") })),
    count: () => 1,
    destroy: (handle: string) => {
      calls.push({ method: "destroy", args: [handle] });
      return true;
    },
  };
  return { module, calls };
}

test("create passes the config as JSON and answers the handle", () => {
  const { module, calls } = recordingModule({});
  const port = createRustMediaSessionPort(module);

  const created = port.create({
    profile: "nativePlayer",
    targetPolicy: "active",
    mediaKeysBackground: true,
    dataDir: "/tmp/np-i22-bridge",
    context: { cells: [{ id: "a", uriName: "a.mp4" }], anyUnpaused: true },
  });

  expect(created.handle).toBe("h1");
  expect(created.snapshot.sessionActive).toBe(true);
  expect(created.effects).toEqual([]);
  expect(calls.length).toBe(1);
  expect(calls[0].method).toBe("create");
  const sent = JSON.parse(calls[0].args[0] as string);
  expect(sent.targetPolicy).toBe("active");
  expect(sent.dataDir).toBe("/tmp/np-i22-bridge");
  expect(sent.context.cells[0].id).toBe("a");
});

test("createNative is the production constructor and is called explicitly", () => {
  const { module, calls } = recordingModule({});
  const port = createRustMediaSessionPort(module);
  const created = port.createNative?.({ mediaKeysBackground: true });
  expect(created?.handle).toBe("h1");
  expect(calls[0].method).toBe("createNative");
});

test("a refusal and unreadable JSON throw the bridge's message", () => {
  const refused = createRustMediaSessionPort({
    ...recordingModule({}).module,
    create: () => JSON.stringify({ ok: false, error: "no Now Playing center" }),
  });
  expect(() => refused.create({})).toThrow(/no Now Playing center/);

  const garbage = createRustMediaSessionPort({
    ...recordingModule({}).module,
    create: () => "not json",
  });
  expect(() => garbage.create({})).toThrow(/unreadable JSON/);
});

test("a snapshot with an unknown key is rejected instead of shown", () => {
  const snapshot = activeSnapshot("A");
  const port = createRustMediaSessionPort(
    recordingModule({
      snapshot: envelope({
        snapshot: { ...snapshot, enabledKeys: ["Media Fast Forward"] },
      }),
    }).module,
  );
  expect(() => port.snapshot("h1")).toThrow(/not one of the six media keys/);
});

test("the scrub command carries its positionTime and answers the status", () => {
  const { module, calls } = recordingModule({
    handleCommand: envelope({
      snapshot: activeSnapshot("A"),
      effects: [{ kind: "seekAbsolute", cellId: "a", positionMs: 12_345 }],
      status: 0,
    }),
  });
  const port = createRustMediaSessionPort(module);

  const answered = port.handleCommand("h1", "changePlaybackPositionCommand", 12.345);

  expect(answered.status).toBe(0);
  expect(answered.effects).toEqual([
    { kind: "seekAbsolute", cellId: "a", positionMs: 12_345 },
  ]);
  expect(calls[0].args).toEqual(["h1", "changePlaybackPositionCommand", 12.345]);
});

test("a command without a payload sends null, not undefined", () => {
  const { module, calls } = recordingModule({});
  const port = createRustMediaSessionPort(module);
  port.handleCommand("h1", "pauseCommand");
  expect(calls[0].args[2]).toBeNull();
});

test("poll answers one status per drained event and parses its effects", () => {
  const { module } = recordingModule({
    poll: envelope({
      snapshot: activeSnapshot("A"),
      effects: [
        { kind: "triggerAction", actionId: "playback.playPause" },
        { kind: "forgetMinimizePause" },
        { kind: "activateWindow" },
      ],
      statuses: [0],
    }),
  });
  const port = createRustMediaSessionPort(module);

  const polled = port.poll("h1");

  expect(polled.statuses).toEqual([0]);
  expect(polled.effects).toEqual([
    { kind: "triggerAction", actionId: "playback.playPause" },
    { kind: "forgetMinimizePause" },
    { kind: "activateWindow" },
  ]);
});

test("setContext sends the facts and does not push a dictionary", () => {
  const { module, calls } = recordingModule({});
  const port = createRustMediaSessionPort(module);

  const snapshot = port.setContext("h1", {
    cells: [{ id: "a", title: "My Vacation", uriName: "a.mp4" }],
    activeCellId: "a",
    anyUnpaused: true,
    unavailableActions: ["playback.fullscreen"],
  });

  expect(snapshot.sessionActive).toBe(true);
  const sent = JSON.parse(calls[0].args[1] as string);
  expect(sent.activeCellId).toBe("a");
  expect(sent.anyUnpaused).toBe(true);
  expect(sent.unavailableActions).toEqual(["playback.fullscreen"]);
});

test("destroy answers the module's boolean", () => {
  const { module, calls } = recordingModule({});
  const port = createRustMediaSessionPort(module);
  expect(port.destroy("h1")).toBe(true);
  expect(calls[0]).toEqual({ method: "destroy", args: ["h1"] });
  expect(port.count?.()).toBe(1);
});

test("the config is validated: a wrong-typed snapshot field throws", () => {
  const snapshot = activeSnapshot("A");
  const port = createRustMediaSessionPort(
    recordingModule({
      snapshot: envelope({ snapshot: { ...snapshot, timerIntervalMs: "soon" } }),
    }).module,
  );
  expect(() => port.snapshot("h1")).toThrow(/timerIntervalMs is not a number/);
});
