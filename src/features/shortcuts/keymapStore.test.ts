// The keymap store: persistence, filtering, conflicts, reset, import/export,
// recording suspension and the live binding (P3.3, issue #27).
//
// The settings port is the in-memory one (`src/features/settings/memoryPorts.ts`)
// for the behaviour tests, and the **real** `player-core` `SettingsStore` on a
// unique temporary data directory for the persistence round-trip and for
// Rust's own `Kind::Keymap` guard — never the user's `settings.json`.
//
// Every store is disposed in `finally`, and the fake binding port counts
// binds/unbinds so "the recorder leaves no binding behind" is asserted rather
// than assumed. No test opens an app or binds a real key.

import { expect, test } from "nsh/test";
import { SettingsStore } from "player-core";

import { dispatchAction, KEYMAP_DEVIATIONS } from "../../runtime/actions";
import {
  defaultCellActionState,
  emptyActionContextState,
  type ActionContext,
} from "../../runtime/actionTypes";
import { createMemorySettingsPort } from "../settings/memoryPorts";
import { rustSettingsPort } from "../settings";
import {
  EXTRA_DEFAULT_BINDINGS,
  localDefaults,
  REOPEN_CLOSED_VIDEO_ID,
  shortcutCatalog,
} from "./canonicalMap";
import { KEYMAP_GESTURES_ORACLE } from "./fixtures/keymapOracleData";
import { createKeymapRules, type SparseOverrides } from "./keymapRules";
import { createKeymapStore, type KeymapStore } from "./keymapStore";
import type { KeymapBindingPort } from "./shortcutBindings";

/** A binding port that records what the store asked for, and binds nothing. */
interface SpyBindingPort extends KeymapBindingPort {
  binds: { size: number; keys: string[] }[];
  unbinds: number;
  bound: boolean;
}

function spyBindingPort(): SpyBindingPort {
  const port: SpyBindingPort = {
    binds: [],
    unbinds: 0,
    bound: false,
    bind(_ctx, effective) {
      port.bound = true;
      port.binds.push({
        size: Object.keys(effective).length,
        keys: Object.values(effective).flatMap((chords) => chords),
      });
    },
    unbind() {
      port.unbinds += 1;
      port.bound = false;
    },
    resume() {
      port.bound = true;
    },
    isBound: () => port.bound,
    size: () => (port.bound ? (port.binds[port.binds.length - 1]?.size ?? 0) : 0),
  };
  return port;
}

/** A dispatch context on one playing cell, with recording engine spies. */
function dispatchContext(): { ctx: ActionContext; calls: string[] } {
  const state = emptyActionContextState();
  const cell = defaultCellActionState("a");
  state.activeCellId = "a";
  state.order = ["a"];
  state.cells = {
    a: {
      ...cell,
      hasVideo: true,
      pausable: true,
      seekable: true,
      playback: "playing",
      durationMs: 60_000,
      positionMs: 1_000,
    },
  };
  const calls: string[] = [];
  const ctx: ActionContext = {
    state: () => state,
    engine: {
      play: () => calls.push("play"),
      pause: () => calls.push("pause"),
      togglePause: () => calls.push("togglePause"),
      seekRelative: (_id, delta) => calls.push(`seek:${delta}`),
    },
  };
  return { ctx, calls };
}

/** A store over the in-memory port, disposed by the caller. */
function memoryStore(options: {
  initial?: Record<string, unknown>;
  binding?: SpyBindingPort;
  autoApplyBindings?: boolean;
  rules?: ReturnType<typeof createKeymapRules>;
  labelOf?: (chord: string) => string;
  reopenClosedVideo?: () => void;
}): { store: KeymapStore; memory: ReturnType<typeof createMemorySettingsPort>; handle: string } {
  const memory = createMemorySettingsPort();
  if (options.initial !== undefined) {
    memory.port.set("memory-1", "player/keymap", options.initial);
  }
  const handle = memory.port.create("/memory/keymap");
  const { ctx } = dispatchContext();
  const store = createKeymapStore({
    port: memory.port,
    handle,
    binding: options.binding,
    dispatchContext: () => ctx,
    autoApplyBindings: options.autoApplyBindings ?? false,
    labelOf: options.labelOf,
    rules: options.rules,
    reopenClosedVideo: options.reopenClosedVideo,
  });
  store.load();
  return { store, memory, handle };
}

test("the store loads what P2.9 wrote and shows it editable", () => {
  // #24's legacy importer writes NSH keystrokes under local action ids.
  const { store, memory, handle } = memoryStore({
    initial: {
      "playback.playPause": ["mod+shift+p"],
      "file.openFiles": ["mod+alt+p"],
    },
  });
  try {
    const pause = store.rows({ query: "play/pause" })[0];
    expect(pause?.bindings).toEqual(["Ctrl+Shift+P"]);
    expect(pause?.isOverridden).toBe(true);
    expect(pause?.editable).toBe(true);

    // A menu-owned action's imported shortcut is visible and editable too.
    const open = store.rows({ query: "open files" })[0];
    expect(open?.bindings).toEqual(["Ctrl+Alt+P"]);
    expect(open?.menuOwned).toBe(true);
    expect(open?.isOverridden).toBe(true);

    // Nothing is rewritten by loading: the store only reads, canonicalizing in
    // memory and persisting canonical text on the first write.
    expect(memory.state.writes.length).toBe(1); // the fixture's own setup write
    expect(memory.port.keymapOverrides(handle)).toEqual({
      "playback.playPause": ["mod+shift+p"],
      "file.openFiles": ["mod+alt+p"],
    });
  } finally {
    store.dispose();
    memory.port.destroy(handle);
  }
});

test("rows search by title, category and shortcut text, and filter", () => {
  const labels: Record<string, string> = { "Ctrl+Right": "⌘→", Space: "Space" };
  const { store, memory, handle } = memoryStore({
    labelOf: (chord) => labels[chord] ?? chord,
  });
  try {
    // Title.
    const byTitle = store.rows({ query: "cycle audio" });
    expect(byTitle.map((row) => row.id)).toEqual(["audio.cycleTrack"]);
    expect(store.rows({ query: "mute" }).map((row) => row.id)).toContain("audio.toggleMute");

    // Category label.
    const byCategory = store.rows({ category: "gestures" });
    expect(byCategory.map((row) => row.id)).toEqual([
      "gesture:move_video",
      "gesture:drop_switch",
      "gesture:pan",
      "gesture:zoom_select",
    ]);
    expect(store.rows({ query: "playback" }).length).toBeGreaterThan(10);

    // Shortcut text in all three notations: the canonical Qt chord, the NSH
    // keystroke and the macOS label.
    expect(store.rows({ query: "Ctrl+Right" }).map((row) => row.id)).toEqual([
      "playback.seekForwardShort",
    ]);
    expect(store.rows({ query: "mod+right" }).map((row) => row.id)).toEqual([
      "playback.seekForwardShort",
    ]);
    expect(store.rows({ query: "⌘→" }).map((row) => row.id)).toEqual([
      "playback.seekForwardShort",
    ]);
    expect(store.rows({ query: "space" }).length).toBeGreaterThan(0);

    // Only overridden: nothing yet, then one assignment.
    expect(store.rows({ onlyOverridden: true })).toEqual([]);
    const applied = store.applyAssignment("playback.rateUp", ["Ctrl+P"], "reassign");
    expect(applied.ok).toBe(true);
    expect(store.rows({ onlyOverridden: true }).map((row) => row.id)).toEqual([
      "playback.rateUp",
    ]);

    // Kind filter.
    expect(store.rows({ kind: "gesture" }).every((row) => row.kind === "gesture")).toBe(true);
    expect(store.rows({ kind: "keyboard" }).every((row) => row.kind !== "gesture")).toBe(true);
    expect(store.rows({ category: "all" }).length).toBe(shortcutCatalog().length);
  } finally {
    store.dispose();
    memory.port.destroy(handle);
  }
});

test("the default map is the local defaults, gestures and extras included", () => {
  const { store, memory, handle } = memoryStore({});
  try {
    const effective = store.effectiveMap();
    expect(effective).toEqual(localDefaults());
    expect(effective[REOPEN_CLOSED_VIDEO_ID]).toEqual(["Ctrl+Shift+T"]);
    expect(effective["gesture:pan"]).toEqual(["Middle-Drag"]);
    expect(effective["file.closeVideo"]).toEqual(["Ctrl+W", "Ctrl+F4"]);
    expect(effective["video.zoomIn"]).toEqual(["+", "Ctrl+Wheel-Up"]);

    // Conflicts: upstream's own defaults deliberately share nothing locally.
    for (const row of store.rows()) expect(row.conflicts).toEqual([]);
  } finally {
    store.dispose();
    memory.port.destroy(handle);
  }
});

test("a clean assignment persists the sparse override and nothing else", () => {
  const binding = spyBindingPort();
  const { store, memory, handle } = memoryStore({ binding, autoApplyBindings: true });
  try {
    expect(store.recordCandidate("playback.rateUp", "Ctrl+Shift+M")).toEqual({
      ok: true,
      candidate: "Ctrl+Shift+M",
      status: "clean",
      conflicts: [],
    });

    const result = store.applyAssignment("playback.rateUp", ["Ctrl+Shift+M"], "auto");
    expect(result.ok).toBe(true);
    expect(result.overrides).toEqual({ "playback.rateUp": ["Ctrl+Shift+M"] });
    expect(store.effectiveMap()["playback.rateUp"]).toEqual(["Ctrl+Shift+M"]);
    expect(memory.port.keymapOverrides(handle)).toEqual({ "playback.rateUp": ["Ctrl+Shift+M"] });
    // The live binding was refreshed once, through the port.
    expect(binding.binds.length).toBeGreaterThan(0);

    // Assigning an action its own default again stores nothing.
    const same = store.applyAssignment("playback.rateUp", ["C"], "auto");
    expect(same.ok).toBe(true);
    expect(memory.port.keymapOverrides(handle)).toEqual({});
  } finally {
    store.dispose();
    memory.port.destroy(handle);
  }
});

test("a candidate is refused when the target cannot hold it", () => {
  const { store, memory, handle } = memoryStore({});
  try {
    // A drag on an action: upstream's `fit_shortcuts` never allows it.
    expect(store.recordCandidate("playback.playPause", "Middle-Drag")).toEqual({
      ok: false,
      reason: "not-allowed",
      candidate: "Middle-Drag",
    });
    // `Hyper` is not a key.
    expect(store.recordCandidate("playback.playPause", "Hyper+K")).toEqual({
      ok: false,
      reason: "not-a-shortcut",
    });
    // The hold key may hold exactly one key: two are refused outright.
    expect(store.recordCandidate("gesture:drop_switch", "Hold Alt").ok).toBe(true);
    const twoHolds = store.applyAssignment(
      "gesture:drop_switch",
      ["Hold Alt", "Hold Ctrl"],
      "auto",
    );
    expect(twoHolds.ok).toBe(false);
    expect(twoHolds.reason).toBe("not-allowed");
    expect(twoHolds.rejected).toEqual(["Hold Ctrl"]);
    // The fixed gesture never changes.
    expect(store.applyAssignment("gesture:move_video", ["Ctrl+Drag"], "auto").ok).toBe(false);
    expect(memory.port.keymapOverrides(handle)).toEqual({});
  } finally {
    store.dispose();
    memory.port.destroy(handle);
  }
});

test("a conflict names the other action, and Reassign takes the chord", () => {
  const binding = spyBindingPort();
  const { store, memory, handle } = memoryStore({ binding, autoApplyBindings: true });
  try {
    // `Space` is `Play / Pause [ALL]`'s default (issue #87).
    const candidate = store.recordCandidate("playback.rateUp", "Space");
    expect(candidate.ok).toBe(true);
    expect(candidate.status).toBe("conflict");
    expect(candidate.conflicts).toEqual([
      { actionId: "playback.playPauseAll", title: "Play / Pause All", isDefault: true },
    ]);

    // Cancel writes nothing.
    const cancelled = store.applyAssignment("playback.rateUp", ["Space"], "cancel");
    expect(cancelled).toEqual({ ok: false, reason: "cancelled" });
    expect(memory.port.keymapOverrides(handle)).toEqual({});

    // Reassign: the chord moves, and the other action keeps working from menus.
    const reassigned = store.applyAssignment("playback.rateUp", ["Space"], "reassign");
    expect(reassigned.ok).toBe(true);
    expect(reassigned.reassignedFrom).toEqual(["playback.playPauseAll"]);
    expect(reassigned.lostChords).toBe(undefined);
    expect(store.effectiveMap()["playback.rateUp"]).toEqual(["Space"]);
    // Only the conflicting chord moved: the group action keeps upstream's two
    // media keys (displayed, never bound), and the Active Cell's own Play/Pause
    // was never the owner and keeps its Control+Space and click.
    expect(store.effectiveMap()["playback.playPauseAll"]).toEqual([
      "Media Play",
      "Toggle Media Play/Pause",
    ]);
    expect(store.effectiveMap()["playback.playPause"]).toEqual(["Meta+Space", "Click"]);
    expect(memory.port.keymapOverrides(handle)).toEqual({
      "playback.rateUp": ["Space"],
      "playback.playPauseAll": ["Media Play", "Toggle Media Play/Pause"],
    });

    // The old owner is still a manifest action: a menu click runs it.
    const { ctx, calls } = dispatchContext();
    const dispatched = dispatchAction("playback.playPause", ctx);
    expect(dispatched.dispatched).toBe(true);
    expect(calls).toEqual(["pause"]);
    expect(store.rows({ query: "play/pause" })[0]?.conflicts).toEqual([]);
  } finally {
    store.dispose();
    memory.port.destroy(handle);
  }
});

test("Keep Both is honest: upstream's dedupe decides who keeps the chord", () => {
  const sharedRules = createKeymapRules({
    // One action that may share its keys, as upstream's "Show Big" does.
    sharesKeys: (actionId) => actionId === "video.zoomIn",
    defaultKeymap: localDefaults,
    hasAction: () => true,
  });
  const { store, memory, handle } = memoryStore({ rules: sharedRules });
  try {
    // Zoom In may share its keys, so both keep `PgUp` (different buckets).
    const coexisting = store.applyAssignment("video.zoomIn", ["PgUp"], "keepBoth");
    expect(coexisting.ok).toBe(true);
    const next = store.applyAssignment("video.zoomOut", ["PgUp"], "keepBoth");
    expect(next.ok).toBe(true);
    expect(store.effectiveMap()["video.zoomIn"]).toEqual(["PgUp"]);
    expect(store.effectiveMap()["video.zoomOut"]).toEqual(["PgUp"]);
    expect(next.lostChords).toBe(undefined);
  } finally {
    store.dispose();
    memory.port.destroy(handle);
  }

  // Without a sharing action, the same chord has one owner and dedupe says so.
  const plain = memoryStore({});
  try {
    plain.store.applyAssignment("playback.rateUp", ["Ctrl+P"], "reassign");
    const result = plain.store.applyAssignment("playback.rateDown", ["Ctrl+P"], "keepBoth");
    expect(result.ok).toBe(true);
    // Both are non-default owners; the first in defaults order keeps it.
    expect(result.lostChords).toEqual([
      { chord: "Ctrl+P", ownerActionId: "playback.rateUp" },
    ]);
    expect(plain.store.effectiveMap()["playback.rateDown"]).toEqual([]);
    expect(plain.store.effectiveMap()["playback.rateUp"]).toEqual(["Ctrl+P"]);
  } finally {
    plain.store.dispose();
    plain.memory.port.destroy(plain.handle);
  }
});

test("unbinding every key persists an empty list and survives a reload", () => {
  const { store, memory, handle } = memoryStore({});
  try {
    const result = store.applyAssignment("playback.playPause", [], "auto");
    expect(result.ok).toBe(true);
    expect(memory.port.keymapOverrides(handle)).toEqual({ "playback.playPause": [] });
    expect(store.effectiveMap()["playback.playPause"]).toEqual([]);

    // A second store on the same stored map sees it unbound.
    const reopened = createKeymapStore({ port: memory.port, handle });
    reopened.load();
    try {
      expect(reopened.effectiveMap()["playback.playPause"]).toEqual([]);
      expect(reopened.rows({ query: "play/pause" })[0]?.bindings).toEqual([]);
    } finally {
      reopened.dispose();
    }

    // Reset puts the default back and drops the entry.
    expect(store.resetAction("playback.playPause").ok).toBe(true);
    expect(memory.port.keymapOverrides(handle)).toEqual({});
    expect(store.effectiveMap()["playback.playPause"]).toEqual(["Meta+Space", "Click"]);
  } finally {
    store.dispose();
    memory.port.destroy(handle);
  }
});

test("Reset All Shortcuts keeps gestures; Reset All Gestures keeps shortcuts", () => {
  const { store, memory, handle } = memoryStore({});
  try {
    store.applyAssignment("playback.rateUp", ["Ctrl+Shift+M"], "auto");
    store.applyAssignment("gesture:pan", ["Ctrl+Drag", "Alt+Drag"], "auto");
    store.applyAssignment(REOPEN_CLOSED_VIDEO_ID, ["Ctrl+Shift+Y"], "auto");
    // Non-default "Ctrl+Drag" on Pan wins over Zoom Select's default, so
    // upstream's dedupe also records Zoom Select as cleared.
    expect(memory.port.keymapOverrides(handle)).toEqual({
      "gesture:pan": ["Ctrl+Drag", "Alt+Drag"],
      "gesture:zoom_select": [],
      "playback.rateUp": ["Ctrl+Shift+M"],
      "shortcuts.reopenClosedVideo": ["Ctrl+Shift+Y"],
    });

    expect(store.resetAllShortcuts().ok).toBe(true);
    expect(memory.port.keymapOverrides(handle)).toEqual({
      "gesture:pan": ["Ctrl+Drag", "Alt+Drag"],
      "gesture:zoom_select": [],
    });
    expect(store.effectiveMap()["playback.rateUp"]).toEqual(["C"]);
    expect(store.effectiveMap()[REOPEN_CLOSED_VIDEO_ID]).toEqual(["Ctrl+Shift+T"]);

    store.applyAssignment("playback.rateUp", ["Ctrl+Shift+M"], "auto");
    expect(store.resetAllGestures().ok).toBe(true);
    expect(memory.port.keymapOverrides(handle)).toEqual({ "playback.rateUp": ["Ctrl+Shift+M"] });
    expect(store.effectiveMap()["gesture:pan"]).toEqual(["Middle-Drag"]);

    expect(store.resetEverything().ok).toBe(true);
    expect(memory.port.keymapOverrides(handle)).toEqual({});
    expect(store.effectiveMap()).toEqual(localDefaults());
  } finally {
    store.dispose();
    memory.port.destroy(handle);
  }
});

test("the recorder suspends the live binding for its whole depth", () => {
  const binding = spyBindingPort();
  const { store, memory, handle } = memoryStore({ binding, autoApplyBindings: true });
  try {
    expect(store.isBound()).toBe(true);
    const unbindsBefore = binding.unbinds;

    store.beginRecording();
    expect(store.isRecording()).toBe(true);
    expect(store.isBound()).toBe(false);
    expect(binding.unbinds).toBe(unbindsBefore + 1);

    // Nested recorders keep it suspended and do not double-unbind.
    store.beginRecording();
    expect(store.recordingDepth()).toBe(2);
    expect(binding.unbinds).toBe(unbindsBefore + 1);

    store.endRecording();
    expect(store.isRecording()).toBe(true);
    expect(store.isBound()).toBe(false);

    store.endRecording();
    expect(store.isRecording()).toBe(false);
    expect(binding.isBound()).toBe(true); // resumed with the current map

    // Idempotent: a double close of the dialog rebinds nothing twice.
    store.endRecording();
    expect(store.recordingDepth()).toBe(0);
  } finally {
    store.dispose();
    memory.port.destroy(handle);
  }
});

test("Export writes the documented v1 document, Import restores it", () => {
  const { store, memory, handle } = memoryStore({});
  try {
    store.applyAssignment("playback.rateUp", ["Ctrl+Shift+M"], "auto");
    store.applyAssignment("gesture:drop_switch", ["Hold Alt"], "auto");

    const text = store.exportText();
    expect(text.endsWith("\n")).toBe(true);
    const document = JSON.parse(text) as Record<string, unknown>;
    expect(Object.keys(document)).toEqual(["format", "version", "player/keymap"]);
    expect(document.format).toBe("nativeplayer-keymap");
    expect(document.version).toBe(1);
    expect(document["player/keymap"]).toEqual({
      "playback.rateUp": ["Ctrl+Shift+M"],
      "gesture:drop_switch": ["Hold Alt"],
    });
    // Two-space indentation, deterministic.
    expect(text.includes('\n  "format": "nativeplayer-keymap"')).toBe(true);

    // Round-trip: wipe, import, and the effective table is back.
    store.resetEverything();
    expect(store.effectiveMap()).toEqual(localDefaults());
    const imported = store.importText(text);
    expect(imported.ok).toBe(true);
    expect(store.overrides()).toEqual({
      "playback.rateUp": ["Ctrl+Shift+M"],
      "gesture:drop_switch": ["Hold Alt"],
    });
    expect(store.effectiveMap()["playback.rateUp"]).toEqual(["Ctrl+Shift+M"]);
    expect(memory.port.keymapOverrides(handle)).toEqual(store.overrides());
  } finally {
    store.dispose();
    memory.port.destroy(handle);
  }
});

test("a bare upstream KeymapOverrides object imports, and bad input writes nothing", () => {
  const { store, memory, handle } = memoryStore({});
  try {
    const bare = store.importOverrides({ "Play / Pause": ["Ctrl+Alt+P"] });
    expect(bare.ok).toBe(true);
    expect(store.overrides()).toEqual({ "playback.playPause": ["Ctrl+Alt+P"] });

    // Unknown keys are reported, not silently accepted; the rest applies.
    const partial = store.importOverrides({
      "no-such-action": ["Ctrl+Q"],
      "video.zoomReset": ["Ctrl+Shift+Z"],
    });
    expect(partial.ok).toBe(true);
    expect(partial.unknownKeys).toEqual(["no-such-action"]);
    expect(store.overrides()).toEqual({ "video.zoomReset": ["Ctrl+Shift+Z"] });

    const writes = memory.state.writes.length;
    expect(store.importText("{ not json").ok).toBe(false);
    expect(store.importText('{"format":"other","version":1}').ok).toBe(false);
    expect(store.importText('{"format":"nativeplayer-keymap","version":2}').ok).toBe(false);
    expect(store.importText('{"format":"nativeplayer-keymap","version":1}').ok).toBe(false);
    expect(store.importOverrides([]).ok).toBe(false);
    expect(store.importOverrides("x").ok).toBe(false);
    expect(memory.state.writes.length).toBe(writes);
    expect(store.overrides()).toEqual({ "video.zoomReset": ["Ctrl+Shift+Z"] });
  } finally {
    store.dispose();
    memory.port.destroy(handle);
  }
});

test("a refused write leaves the store and the settings unchanged", () => {
  const memory = createMemorySettingsPort();
  const handle = memory.port.create("/memory/keymap");
  // A port that refuses the keymap, as Rust's `Kind::Keymap` guard does.
  const refusing = {
    ...memory.port,
    set: () => ({ ok: false, error: "player/keymap must map an action id to an array of keystrokes" }),
  };
  const store = createKeymapStore({ port: refusing, handle });
  try {
    store.load();
    const result = store.applyAssignment("playback.rateUp", ["Ctrl+Shift+M"], "auto");
    expect(result.ok).toBe(false);
    expect(result.reason).toBe("write-failed");
    expect(result.error).toContain("player/keymap");
    // Nothing changed in memory: the override was not adopted.
    expect(store.overrides()).toEqual({});
    expect(store.effectiveMap()).toEqual(localDefaults());
  } finally {
    store.dispose();
    memory.port.destroy(handle);
  }
});

test("the mouse binding panel shows and re-points a wheel chord", () => {
  const { store, memory, handle } = memoryStore({});
  try {
    // The local defaults carry upstream's wheel chords for the zoom actions.
    const wheel = store.mouseBindings().filter((row) => row.chord === "Ctrl+Wheel-Up");
    expect(wheel).toEqual([
      { chord: "Ctrl+Wheel-Up", ownerId: "video.zoomIn", ownerTitle: "Zoom In" },
    ]);
    expect(store.mouseOwner("Ctrl+Wheel-Up")).toBe("video.zoomIn");

    // Moving it to Seek Forward (Short) removes it from the old owner.
    const moved = store.assignMouseBinding("playback.seekForwardShort", "Ctrl+Wheel-Up", "reassign");
    expect(moved.ok).toBe(true);
    expect(moved.reassignedFrom).toEqual(["video.zoomIn"]);
    expect(store.mouseOwner("Ctrl+Wheel-Up")).toBe("playback.seekForwardShort");
    expect(store.effectiveMap()["video.zoomIn"]).toEqual(["+"]);

    // `Wheel-Up` (no modifier) is unbound locally, so the panel still offers it.
    const unbound = store.assignMouseBinding("audio.volumeUp", "Wheel-Up", "auto");
    expect(unbound.ok).toBe(true);
    expect(store.mouseOwner("Wheel-Up")).toBe("audio.volumeUp");
    expect(memory.port.keymapOverrides(handle)["audio.volumeUp"]).toEqual(["Wheel-Up"]);
  } finally {
    store.dispose();
    memory.port.destroy(handle);
  }
});

test("the extra Reopen Closed Video entry binds and unbinds cleanly", () => {
  const binding = spyBindingPort();
  let reopened = 0;
  const { store, memory, handle } = memoryStore({
    binding,
    autoApplyBindings: true,
    reopenClosedVideo: () => {
      reopened += 1;
    },
  });
  try {
    const row = store.rows({ query: "reopen closed" })[0];
    expect(row?.id).toBe(REOPEN_CLOSED_VIDEO_ID);
    expect(row?.bindings).toEqual(["Ctrl+Shift+T"]);
    expect(binding.binds[0]?.keys).toContain("Ctrl+Shift+T");

    const changed = store.applyAssignment(REOPEN_CLOSED_VIDEO_ID, ["Ctrl+Shift+Y"], "auto");
    expect(changed.ok).toBe(true);
    expect(store.effectiveMap()[REOPEN_CLOSED_VIDEO_ID]).toEqual(["Ctrl+Shift+Y"]);
    expect(binding.binds[binding.binds.length - 1]?.keys).toContain("Ctrl+Shift+Y");

    store.dispose();
    expect(binding.isBound()).toBe(false);
    expect(reopened).toBe(0);
  } finally {
    memory.port.destroy(handle);
  }
});

test("the store persists through the real Rust SettingsStore on a temp dir", () => {
  // A unique directory under /tmp: never the user's own settings. NSH exposes
  // no filesystem call to remove it, so the file (a few hundred bytes) is left
  // for the OS to clean; every handle is closed in `finally`.
  const dataDir = `/tmp/np-i27-keymap-${Date.now()}-${Math.trunc(Math.random() * 1e6)}`;
  const port = rustSettingsPort();
  const handle = port.create(dataDir);
  try {
    const { ctx } = dispatchContext();
    const store = createKeymapStore({ port, handle, dispatchContext: () => ctx });
    store.load();
    expect(store.effectiveMap()).toEqual(localDefaults());

    const applied = store.applyAssignment("playback.playPause", ["p"], "reassign");
    expect(applied.ok).toBe(true);
    expect(applied.overrides).toEqual({ "playback.playPause": ["P"] });
    store.dispose();

    // Rust's own reader sees the persisted sparse map.
    expect(port.keymapOverrides(handle)).toEqual({ "playback.playPause": ["P"] });

    // A "restart": a second store on the same directory sees the same bindings.
    const reopened = createKeymapStore({ port, handle });
    reopened.load();
    try {
      expect(reopened.effectiveMap()["playback.playPause"]).toEqual(["P"]);
      expect(reopened.overrides()).toEqual({ "playback.playPause": ["P"] });
      // Reset All writes a clean `{}` and Rust reads it back as empty.
      expect(reopened.resetEverything().ok).toBe(true);
      expect(port.keymapOverrides(handle)).toEqual({});
    } finally {
      reopened.dispose();
    }

    // Rust's `Kind::Keymap` guard refuses a malformed value and keeps the file.
    expect(port.set(handle, "player/keymap", { "playback.playPause": "p" }).ok).toBe(false);
    expect(port.set(handle, "player/keymap", { "playback.playPause": [1] }).ok).toBe(false);
    expect(port.set(handle, "player/keymap", []).ok).toBe(false);
    expect(port.keymapOverrides(handle)).toEqual({});
    // And a valid one, including `gesture:*` keys and empty lists, is accepted.
    const valid = {
      "playback.playPause": ["p", "Space"],
      "gesture:pan": [],
    };
    expect(port.set(handle, "player/keymap", valid).ok).toBe(true);
    expect(port.keymapOverrides(handle)).toEqual(valid);
    // The module's own guard agrees with the port's (same Rust code path).
    expect(JSON.parse(SettingsStore.keymapOverrides(handle)).ok).toBe(true);
  } finally {
    port.destroy(handle);
  }
});

test("the local overrides round-trip through Rust unchanged", () => {
  const dataDir = `/tmp/np-i27-keymap-roundtrip-${Date.now()}-${Math.trunc(Math.random() * 1e6)}`;
  const port = rustSettingsPort();
  const handle = port.create(dataDir);
  try {
    const overrides: SparseOverrides = {
      "playback.playPause": [],
      "gesture:drop_switch": ["Hold Alt"],
      "video.zoomIn": ["+", "Ctrl+Wheel-Up"],
      "shortcuts.reopenClosedVideo": ["Ctrl+Shift+Y"],
    };
    expect(port.set(handle, "player/keymap", overrides).ok).toBe(true);
    expect(port.keymapOverrides(handle)).toEqual(overrides);
  } finally {
    port.destroy(handle);
  }
});

test("the oracle's upstream defaults agree with what Reset restores", () => {
  // The brief's snapshot: every action whose upstream default is non-empty,
  // and which is not a documented deviation, holds upstream's exact list —
  // including the extra chords `EXTRA_DEFAULT_BINDINGS` carries.
  const upstream = KEYMAP_GESTURES_ORACLE.constants.default_keymap_upstream_full;
  // Derived from the registry's single deviation table so it can never drift.
  const deviations = new Set<string>(Object.keys(KEYMAP_DEVIATIONS));
  const defaults = localDefaults();
  let compared = 0;
  let deviationCount = 0;
  let extras = 0;

  for (const entry of shortcutCatalog()) {
    if (entry.kind !== "action") continue;
    const wanted = entry.upstreamKey === undefined ? undefined : upstream[entry.upstreamKey];
    if (wanted === undefined || wanted.length === 0) continue;
    if (deviations.has(entry.id)) {
      deviationCount += 1;
      continue;
    }
    expect(`${entry.id}=${JSON.stringify(defaults[entry.id])}`).toBe(
      `${entry.id}=${JSON.stringify(wanted)}`,
    );
    if (entry.id in EXTRA_DEFAULT_BINDINGS) extras += 1;
    compared += 1;
  }

  expect(compared).toBe(25);
  expect(deviationCount).toBe(6); // the seven deviations, minus About's empty upstream default
  expect(extras).toBe(6); // the seven extras, minus Play/Pause (a deviation)

  // The gestures are upstream's exactly.
  for (const id of ["gesture:drop_switch", "gesture:pan", "gesture:zoom_select"]) {
    expect(upstream[id]).toEqual(defaults[id]);
  }
});
