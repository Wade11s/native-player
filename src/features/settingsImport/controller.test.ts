// The legacy import controller (issue #24): the first-launch rule, the
// one-time offer, the manual import's review → apply → summary flow, and the
// failure paths that must write nothing.
//
// The port is the in-memory fake (`./memoryPort.ts`), so no test reads a real
// GridPlayer file or writes a real `settings.json`. "Relaunching" is just
// creating a second controller over the same fake, which reads the same
// persisted flag the real `legacy-import.json` would hold.
import { expect, test } from "nsh/test";

import { createLegacyImportController } from "./controller";
import { createMemoryLegacyImportPort, type MemoryLegacyImportOptions } from "./memoryPort";
import type { LegacyImportPlan } from "./types";

const CANDIDATE = {
  path: "/Users/test/Library/Application Support/GridPlayer/settings.ini",
  kind: "ini" as const,
  origin: "macOS application support",
};

/** A plan with the shapes the summary must report. */
function makePlan(overrides: Partial<LegacyImportPlan> = {}): LegacyImportPlan {
  return {
    sourcePath: CANDIDATE.path,
    sourceKind: "ini",
    sourceOrigin: CANDIDATE.origin,
    parsedEntries: 8,
    migratedEntries: 7,
    settings: {
      "playlist/grid_rows": 2,
      "playlist/overlay_show": "always",
      "video_defaults/rate": 1.5,
    },
    settingsImported: 3,
    legacyKeymap: {
      "Play / Pause": ["Ctrl+Space", "Click"],
      "Faster": ["Ctrl+U"],
      "Play [ALL]": ["Ctrl+Alt+P"],
      "gesture:pan": ["Middle-Drag"],
      "Zoom In": ["Ctrl+Hyper+Z"],
    },
    ignored: [{ category: "network and proxy", count: 1, keys: ["network/proxy_mode"] }],
    ignoredCount: 1,
    unmapped: [{ key: "last_playlist", reason: "a GridPlayer playlist path" }],
    skippedValues: [],
    warnings: [],
    ...overrides,
  };
}

function setup(options: MemoryLegacyImportOptions = {}) {
  const memory = createMemoryLegacyImportPort({
    candidates: [CANDIDATE],
    plans: { [CANDIDATE.path]: makePlan() },
    settingsExists: false,
    ...options,
  });
  const applied: { patch: Record<string, unknown>; overrides: Record<string, string[]> }[] = [];
  const notices: string[] = [];

  const controller = createLegacyImportController({
    port: memory.port,
    dataDir: "/memory/data",
    applySettings: (patch, overrides) => applied.push({ patch, overrides }),
    onNotice: (kind, message) => notices.push(`${kind}: ${message}`),
  });

  return { memory, controller, applied, notices };
}

test("the first launch offers the import when a legacy file exists", () => {
  const { controller } = setup();
  controller.start();

  expect(controller.state().phase).toBe("prompt");
  expect(controller.state().candidate?.path).toBe(CANDIDATE.path);
});

test("no offer when settings.json already exists", () => {
  const { controller } = setup({ settingsExists: true });
  controller.start();

  expect(controller.state().phase).toBe("idle");
});

test("no offer when no legacy file was found", () => {
  const { controller } = setup({ candidates: [] });
  controller.start();

  expect(controller.state().phase).toBe("idle");
});

test("no offer when the offer was already answered", () => {
  const { controller } = setup({
    offered: { "/memory/data": { offered: true, decision: "dismissed", source: null } },
  });
  controller.start();

  expect(controller.state().phase).toBe("idle");
  expect(controller.state().offered).toBe(true);
});

test("importing from the prompt writes the plan, the keymap and the flag", () => {
  const { controller, memory, applied } = setup();

  controller.start();
  expect(controller.promptImport()).toBe(true);

  expect(controller.state().phase).toBe("done");
  expect(controller.state().summary?.settingsImported).toBe(3);
  // Space + Ctrl+Space for Play/Pause, Ctrl+U for Faster: three keystrokes.
  expect(controller.state().summary?.keymapImported).toBe(3);
  expect(memory.log.applied).toHaveLength(1);
  expect(memory.log.applied[0].patch["playlist/grid_rows"]).toBe(2);
  expect(memory.log.applied[0].keymap["playback.playPause"]).toEqual(["mod+space"]);
  expect(applied).toHaveLength(1);
  expect(memory.offeredFor("/memory/data").decision).toBe("imported");
  expect(controller.state().offered).toBe(true);
});

test("after importing, a new controller over the same store does not prompt", () => {
  const first = setup();
  first.controller.start();
  first.controller.promptImport();

  const second = createLegacyImportController({
    port: first.memory.port,
    dataDir: "/memory/data",
  });
  second.start();

  expect(first.memory.offeredFor("/memory/data").decision).toBe("imported");
  expect(second.state().phase).toBe("idle");
});

test("Start Fresh is remembered, so the prompt never returns", () => {
  const { controller, memory } = setup();

  controller.start();
  expect(controller.startFresh()).toBe(true);
  expect(controller.state().phase).toBe("idle");
  expect(memory.offeredFor("/memory/data").decision).toBe("start_fresh");

  const relaunched = createLegacyImportController({
    port: memory.port,
    dataDir: "/memory/data",
  });
  relaunched.start();
  expect(relaunched.state().phase).toBe("idle");

  // Even a re-render calling `start` again on the same controller is silent.
  controller.start();
  expect(controller.state().phase).toBe("idle");
});

test("dismissing the prompt is remembered too", () => {
  const { controller, memory } = setup();

  controller.start();
  expect(controller.dismissPrompt()).toBe(true);
  expect(memory.offeredFor("/memory/data").decision).toBe("dismissed");
  expect(controller.state().phase).toBe("idle");
});

test("a parse failure shows the error and writes nothing", () => {
  const { controller, memory } = setup({ plans: {} });

  controller.start();
  expect(controller.promptImport()).toBe(false);

  expect(controller.state().phase).toBe("error");
  expect(controller.state().error).toContain("no memory plan");
  expect(controller.state().summary).toBeNull();
  expect(memory.log.applied).toHaveLength(0);
  expect(memory.offeredFor("/memory/data").offered).toBe(false);
});

test("a failed apply shows the error, keeps no summary and does not mark imported", () => {
  const { controller, memory } = setup({ applyError: "could not save settings.json" });

  controller.start();
  controller.promptImport();

  expect(controller.state().phase).toBe("error");
  expect(controller.state().error).toBe("could not save settings.json");
  expect(controller.state().summary).toBeNull();
  // Nothing was written, so the dialog may say exactly that.
  expect(controller.state().errorApplied).toBe(false);
  expect(memory.offeredFor("/memory/data").decision).not.toBe("imported");
});

test("an error after the settings write is reported as applied, not as nothing changed", () => {
  // Only the one-time record can fail after `set_many`, so the state must carry
  // the truth through to the dialog (review L1).
  const { controller, memory } = setup({
    applyError: "the settings were imported, but the one-time import record could not be saved: no space left",
    applyErrorApplied: true,
  });

  controller.start();
  expect(controller.promptImport()).toBe(false);

  expect(controller.state().phase).toBe("error");
  expect(controller.state().errorApplied).toBe(true);
  expect(controller.state().error).toContain("were imported");
  expect(controller.state().summary).toBeNull();
  // The plan was still sent to the store; only the record failed.
  expect(memory.log.applied).toHaveLength(1);
});

test("the manual import reviews, then applies with a backup when settings exist", () => {
  const { controller, memory } = setup({ settingsExists: true });

  controller.start();
  expect(controller.state().phase).toBe("idle");

  controller.openManual();
  expect(controller.state().phase).toBe("review");
  expect(controller.state().candidate?.origin).toBe(CANDIDATE.origin);

  expect(controller.confirm()).toBe(true);
  expect(controller.state().phase).toBe("done");
  expect(controller.state().summary?.backupPath).toBe("/memory/data/settings.json.pre-import-backup");
  expect(memory.log.applied).toHaveLength(1);
});

test("the summary reports ignored categories, unmapped keys and dropped groups", () => {
  const { controller } = setup();

  controller.openManual();
  expect(controller.confirm()).toBe(true);

  const summary = controller.state().summary;
  expect(summary?.ignored).toEqual([{ category: "network and proxy", count: 1, keys: ["network/proxy_mode"] }]);
  expect(summary?.ignoredCount).toBe(1);
  expect(summary?.unmapped).toEqual([{ key: "last_playlist", reason: "a GridPlayer playlist path" }]);
  const dropped = summary?.dropped ?? [];
  expect(dropped).toContainEqual({ action: "gesture:pan", count: 1 });
  expect(dropped.find((entry) => entry.action === "Play / Pause")?.count).toBe(1);
  expect(summary?.storedUnbound).toContainEqual({ action: "Play [ALL]", count: 1 });
  expect(summary?.unparseable[0].shortcut).toBe("Ctrl+Hyper+Z");
});

test("a manual import with no candidate asks for a file and applies nothing", () => {
  const { controller, memory } = setup({ candidates: [] });

  controller.openManual();
  expect(controller.state().phase).toBe("review");
  expect(controller.state().plan).toBeNull();

  expect(controller.confirm()).toBe(false);
  expect(controller.state().phase).toBe("error");
  expect(controller.state().error).toContain("Choose a GridPlayer settings file first");
  expect(controller.state().errorApplied).toBe(false);
  expect(memory.log.applied).toHaveLength(0);
});

test("the injected picker's path is analyzed and reviewed", () => {
  const memory = createMemoryLegacyImportPort({
    candidates: [],
    plans: {
      "/chosen/settings.ini": makePlan({ sourcePath: "/chosen/settings.ini", sourceOrigin: "chosen file" }),
    },
  });
  const controller = createLegacyImportController({
    port: memory.port,
    dataDir: "/memory/data",
    chooseFile: () => "/chosen/settings.ini",
  });

  expect(controller.chooseFile()).toBe(true);
  expect(memory.log.analyzed).toEqual(["/chosen/settings.ini"]);
  expect(controller.state().phase).toBe("review");
  expect(controller.state().candidate?.origin).toBe("chosen file");

  expect(controller.confirm()).toBe(true);
  expect(controller.state().summary?.sourcePath).toBe("/chosen/settings.ini");
});

test("closing the dialog returns to idle without writing", () => {
  const { controller, memory } = setup({ settingsExists: true });

  controller.openManual();
  controller.close();

  expect(controller.state().phase).toBe("idle");
  expect(memory.log.applied).toHaveLength(0);
});

test("a failed decision write shows an error instead of pretending", () => {
  const { controller, memory } = setup();
  memory.port.markOffered = () => false;

  controller.start();
  expect(controller.startFresh()).toBe(false);
  expect(controller.state().phase).toBe("error");
  expect(controller.state().error).toContain("could not be saved");
  expect(controller.state().errorApplied).toBe(false);
});
