// Pure-headless unit tests of the playback canvas's controller (issue #79).
//
// The controller runs against the **real** Rust `GridEngine` (its default
// layout port: `GridEngine.defaults/create/apply/snapshot/destroy` are
// synchronous and need no libmpv, exactly as `src/features/grid/gridStore.ts`
// proves) and the in-memory `PlaybackBridge`. That is the whole point: the cell
// mapping, the transport routing, the list stepping and the Single Mode zoom
// are tested for real, with no mpv core, no window and no file.
//
// The chain that opens sources is one macrotask per cell (`setTimeout(…, 0)`),
// so every test settles it with `settle()` and disposes the controller.

import { expect, test } from "nsh/test";

import { actionStateSnapshot } from "../../runtime/activeCellStore";
import type { PlaylistOpenResult } from "../settings/types";
import { InMemoryPlaybackBridge } from "./InMemoryPlaybackBridge";
import { createPlaybackController, naturalCompare } from "./PlaybackController";
import type { PlaybackController } from "./PlaybackController";

const settle = (ms = 40) => new Promise((resolve) => setTimeout(resolve, ms));

function make(options: {
  silent?: boolean;
  testMedia?: string[];
  volumeMaxPercent?: number;
  /** The shell now passes `video_defaults/muted` here (issue #87). */
  muted?: boolean;
  /** The live initial-mute policy the shell passes (issue #87 review M1). */
  defaultMuted?: () => boolean;
} = {}): { bridge: InMemoryPlaybackBridge; controller: PlaybackController } {
  const bridge = new InMemoryPlaybackBridge(
    options.testMedia === undefined ? {} : { testMedia: options.testMedia },
  );
  const controller = createPlaybackController({
    bridge,
    config: {
      silent: options.silent ?? true,
      volumePercent: 100,
      volumeMaxPercent: options.volumeMaxPercent ?? 150,
      ...(options.muted !== undefined ? { muted: options.muted } : {}),
      ...(options.defaultMuted !== undefined ? { defaultMuted: options.defaultMuted } : {}),
    },
  });
  return { bridge, controller };
}

test("an intake plan's placements become cells: one per file, one per list", async () => {
  const { bridge, controller } = make();
  try {
    // Two list entries share a group; one plain file is its own cell; one
    // streaming URL must never reach the bridge.
    controller.applyIntakePlan({
      placements: [
        { uri: "/tmp/np-canvas/a.mp4", is_list: true, list_index: 0, group_index: 0 },
        { uri: "/tmp/np-canvas/b.mp4", is_list: true, list_index: 1, group_index: 0 },
        { uri: "/tmp/np-canvas/c.mp4" },
        { uri: "https://example.com/live.m3u8" },
      ],
    });
    await settle();

    const view = controller.view();
    expect(view.cells.length).toBe(2);
    expect(view.cells[0].cellId).toBe("c1");
    expect(view.cells[0].isList).toBe(true);
    expect(view.cells[0].listLength).toBe(2);
    expect(view.cells[0].listIndex).toBe(0);
    expect(view.cells[1].cellId).toBe("c2");
    expect(view.cells[1].isList).toBe(false);

    // The bridge opened both local files, in placement order, silently, and
    // never the streaming URL.
    const opens = bridge.log.filter((entry) => entry.startsWith("open:"));
    expect(opens.length).toBe(2);
    expect(opens[0]).toContain("/tmp/np-canvas/a.mp4");
    expect(opens[1]).toContain("/tmp/np-canvas/c.mp4");
    expect(bridge.log.some((entry) => entry.includes("example.com"))).toBe(false);
    expect(opens.every((entry) => entry.includes("silent=true"))).toBe(true);

    // The active-cell store mirrors the slots: both have a video, c1 is active.
    const state = actionStateSnapshot();
    expect(state.order).toEqual(["c1", "c2"]);
    expect(state.activeCellId).toBe("c1");
    expect(state.cells["c1"]?.hasVideo).toBe(true);
    expect(state.cells["c2"]?.hasVideo).toBe(true);

    // The machine-readable line the visual test reads.
    expect(view.engineStatus).toBe("sources=2 loaded=2 frames=yes playing=2");
    expect(view.summaryText).toBe("2 videos playing");
  } finally {
    controller.dispose();
  }
});

test("a cancelled or malformed intake plan is a no-op, and a target cell is replaced in place", async () => {
  const { bridge, controller } = make();
  try {
    for (const nothing of [null, undefined, {}, { placements: [] }, "cancelled", { items: [] }]) {
      controller.applyIntakePlan(nothing);
    }
    expect(controller.view().cells.length).toBe(0);
    expect(bridge.log.length).toBe(0);

    controller.applyIntakePlan({ placements: [{ uri: "/tmp/np-canvas/one.mp4" }] });
    await settle();
    const first = controller.view().cells[0].sourceId;
    expect(controller.view().cells.length).toBe(1);

    // A placement naming an existing cell replaces that cell's source rather
    // than adding a second cell (upstream's `replaces_target`).
    controller.applyIntakePlan({
      placements: [
        {
          uri: "/tmp/np-canvas/two.mp4",
          cell_id: "c1",
          replaces_target: true,
        },
      ],
    });
    await settle();
    const view = controller.view();
    expect(view.cells.length).toBe(1);
    expect(view.cells[0].cellId).toBe("c1");
    expect(view.cells[0].uri).toBe("/tmp/np-canvas/two.mp4");
    expect(view.cells[0].sourceId).not.toBe(first);
    expect(bridge.log.some((entry) => entry === `close:${first}`)).toBe(true);
  } finally {
    controller.dispose();
  }
});

test("transport intents route to the cell's source and drive the shared store", async () => {
  const { bridge, controller } = make();
  try {
    controller.openLocalPaths(["/tmp/np-canvas/a.mp4", "/tmp/np-canvas/b.mp4"]);
    await settle();
    const engine = controller.actionEngine;
    const source = controller.view().cells[0].sourceId;

    engine.pause?.("c1");
    expect(controller.view().cells[0].paused).toBe(true);
    expect(bridge.log).toContain(`pause:${source}`);
    expect(actionStateSnapshot().cells["c1"]?.playback).toBe("paused");

    engine.play?.("c1");
    expect(controller.view().cells[0].paused).toBe(false);
    engine.togglePause?.("c1");
    expect(controller.view().cells[0].paused).toBe(true);
    engine.togglePause?.("c1");

    engine.seekRelative?.("c1", -500);
    expect(bridge.log).toContain(`seekRelative:${source}:-500:fast`);

    engine.setVolumePercent?.("c1", 40);
    expect(controller.view().cells[0].volumePercent).toBe(40);
    expect(bridge.log).toContain(`setVolumePercent:${source}:40`);

    engine.setMuted?.("c1", true);
    expect(controller.view().cells[0].muted).toBe(true);
    engine.toggleMute?.("c1");
    expect(controller.view().cells[0].muted).toBe(false);

    engine.setRate?.("c1", 1.5);
    expect(controller.view().cells[0].rate).toBe(1.5);
    expect(bridge.log).toContain(`setRate:${source}:1.5`);

    engine.setLoopRange?.("c1", 1_000, 2_000);
    expect(bridge.log).toContain(`setLoopRange:${source}:1000:2000`);
    expect(actionStateSnapshot().cells["c1"]?.loopStartMs).toBe(1_000);
    engine.clearLoop?.("c1");
    expect(bridge.log).toContain(`clearLoop:${source}`);
    expect(actionStateSnapshot().cells["c1"]?.loopStartMs).toBeNull();

    engine.selectTrack?.("c1", "audio", 2);
    expect(bridge.log).toContain(`selectTrack:${source}:audio:2`);

    // The A-B loop is an exact seek sent by the Rust worker: nothing in the
    // shell ever names libmpv's own `ab-loop-*` (ADR 0002).
    expect(bridge.log.some((entry) => entry.includes("ab-loop"))).toBe(false);

    // An id that is not a cell is a no-op, never a throw.
    engine.play?.("cell-not-in-canvas");
    expect(controller.view().cells.length).toBe(2);
  } finally {
    controller.dispose();
  }
});

test("a cell's list steps and wraps, keeping the cell's position", async () => {
  const { bridge, controller } = make();
  try {
    controller.applyIntakePlan({
      placements: [
        { uri: "/tmp/np-canvas/one.mp4", is_list: true, list_index: 0, group_index: 0 },
        { uri: "/tmp/np-canvas/two.mp4", is_list: true, list_index: 1, group_index: 0 },
      ],
    });
    await settle();
    const cellId = controller.view().cells[0].cellId;
    const firstSource = controller.view().cells[0].sourceId;
    expect(controller.view().cells[0].isList).toBe(true);

    controller.nextFile(cellId);
    await settle();
    expect(controller.view().cells[0].uri).toBe("/tmp/np-canvas/two.mp4");
    expect(controller.view().cells[0].listIndex).toBe(1);
    expect(controller.view().cells[0].sourceId).not.toBe(firstSource);

    // Wrapping forward goes back to the first entry, still in the same cell.
    controller.nextFile(cellId);
    await settle();
    expect(controller.view().cells[0].uri).toBe("/tmp/np-canvas/one.mp4");
    expect(controller.view().cells[0].listIndex).toBe(0);
    expect(controller.view().cells.length).toBe(1);

    controller.previousFile(cellId);
    await settle();
    expect(controller.view().cells[0].uri).toBe("/tmp/np-canvas/two.mp4");

    // The replaced source was closed each time.
    expect(bridge.log.filter((entry) => entry.startsWith("close:")).length).toBeGreaterThan(1);
  } finally {
    controller.dispose();
  }
});

test("Single Mode zooms through the private layout and closing returns the bridge clean", async () => {
  const { bridge, controller } = make();
  try {
    controller.openLocalPaths(["/tmp/np-canvas/a.mp4", "/tmp/np-canvas/b.mp4"]);
    await settle();
    controller.setContainerSize(1280, 720);
    expect(controller.view().grid?.cells.length).toBe(2);
    // The cells have real rectangles from the Rust layout, inside the canvas.
    for (const cell of controller.view().grid?.cells ?? []) {
      expect(cell.rect.w).toBeGreaterThan(0);
      expect(cell.rect.h).toBeGreaterThan(0);
      expect(cell.rect.x).toBeGreaterThanOrEqual(0);
      expect(cell.rect.y).toBeGreaterThanOrEqual(0);
    }

    controller.toggleSingleModeForCell("c1");
    const grid = controller.view().grid;
    expect(grid?.singleMode.active).toBe(true);
    expect(grid?.singleMode.videoId).toBe("c1");
    // The menus read the same state.
    expect(actionStateSnapshot().singleMode.active).toBe(true);
    expect(actionStateSnapshot().singleMode.videoId).toBe("c1");

    controller.toggleSingleModeForCell("c1");
    expect(controller.view().grid?.singleMode.active).toBe(false);

    const source = controller.view().cells[0].sourceId;
    controller.closeCell("c1");
    expect(bridge.log).toContain(`close:${source}`);
    expect(controller.view().cells.length).toBe(1);
    expect(actionStateSnapshot().order).toEqual(["c2"]);

    controller.closeAll();
    expect(controller.view().cells.length).toBe(0);
    expect(controller.view().engineStatus).toBe("");
    expect(controller.view().summaryText).toContain("Ready");
    expect(actionStateSnapshot().order).toEqual([]);
    expect(actionStateSnapshot().activeCellId).toBeNull();
    // Both sources were closed, and closeAll (the bridge's own) was never
    // needed: the controller closes exactly the sources it opened.
    expect(bridge.log.filter((entry) => entry.startsWith("close:")).length).toBe(2);
    expect(bridge.log.includes("closeAll")).toBe(false);
  } finally {
    controller.dispose();
  }
});

test("the end action and the volume cap stay truthful, and rotation reaches the allowlisted property", async () => {
  const { bridge, controller } = make({ volumeMaxPercent: 150 });
  try {
    controller.openLocalPaths(["/tmp/np-canvas/a.mp4"]);
    await settle();
    const cellId = controller.view().cells[0].cellId;
    const source = controller.view().cells[0].sourceId;

    // A fresh cell really opened with `loop-file=inf`, and the store says so
    // before any menu item was touched (the Loop File checkmark is truthful).
    expect(actionStateSnapshot().cells[cellId]?.endAction).toBe("loop_file");
    expect(bridge.log.find((entry) => entry.startsWith("open:")) ?? "").toContain(
      "loopFile=inf",
    );

    // Choosing another end action reaches the live source as `loop-file=no`
    // and updates the mirrored state.
    controller.actionEngine.setEndAction?.(cellId, "pause");
    expect(bridge.log).toContain(`setEndAction:${source}:pause`);
    expect(actionStateSnapshot().cells[cellId]?.endAction).toBe("pause");
    controller.actionEngine.setEndAction?.(cellId, "loop_file");
    expect(bridge.log).toContain(`setEndAction:${source}:loop_file`);

    // The per-cell cap is what the Maximum Volume menu shows, and what a
    // volume set is clamped to.
    expect(actionStateSnapshot().cells[cellId]?.volumeMaxPercent).toBe(150);
    controller.actionEngine.setVolumeMax?.(cellId, 200);
    expect(actionStateSnapshot().cells[cellId]?.volumeMaxPercent).toBe(200);
    controller.actionEngine.setVolumePercent?.(cellId, 180);
    expect(controller.view().cells[0].volumePercent).toBe(180);
    controller.actionEngine.setVolumeMax?.(cellId, 100);
    expect(actionStateSnapshot().cells[cellId]?.volumeMaxPercent).toBe(100);
    // Lowering the cap brings the volume down with it.
    expect(controller.view().cells[0].volumePercent).toBe(100);

    // The picture properties the controller sends are the mpv names the Rust
    // allowlist carries (a wrong spelling would be a silent refusal).
    controller.setPicture(cellId, { transform: "rotate_90" });
    expect(bridge.log).toContain(`setProperty:${source}:video-rotate=90`);
    controller.setPicture(cellId, { aspectRatio: "16:9" });
    expect(bridge.log).toContain(`setProperty:${source}:video-aspect-override=16:9`);
    controller.setPicture(cellId, { scale: 2 });
    expect(bridge.log).toContain(`setProperty:${source}:video-zoom=1`);
    controller.setPicture(cellId, { aspectRatio: null });
    expect(bridge.log).toContain(`setProperty:${source}:video-aspect-override=no`);
    expect(actionStateSnapshot().cells[cellId]?.transform).toBe("rotate_90");
  } finally {
    controller.dispose();
  }
});

test("an end action chosen before a cell opened is what its source opens with", async () => {
  // The intent may arrive while the cell is still queued (the menu acts on a
  // cell the batch has not reached yet): it must not reach a source with an
  // empty id (L2), and the open itself must carry the choice.
  const { bridge, controller } = make();
  try {
    controller.openLocalPaths(["/tmp/np-canvas/a.mp4"]);
    // The open chain has not run yet: no source exists.
    expect(controller.view().cells[0].sourceId).toBe("");
    controller.actionEngine.setEndAction?.("c1", "pause");
    expect(bridge.log.filter((entry) => entry.startsWith("setEndAction:")).length).toBe(0);
    await settle();
    expect(controller.view().cells[0].sourceId).not.toBe("");
    expect(actionStateSnapshot().cells["c1"]?.endAction).toBe("pause");
    // The source itself opened with `loop-file=no`, not merely the state.
    expect(bridge.log.find((entry) => entry.startsWith("open:")) ?? "").toContain(
      "loopFile=no",
    );

    // A `.gpls` entry's own `end_action` is carried into its cell too.
    const playlist = playlistResult("/tmp/np-canvas", ["/tmp/np-canvas/b.mp4"]);
    playlist.videos = [{ uri: "/tmp/np-canvas/b.mp4", end_action: "next_file" }];
    controller.loadPlaylist(playlist);
    await settle();
    const opened = controller.view().cells[0];
    expect(opened.uri).toBe("/tmp/np-canvas/b.mp4");
    expect(actionStateSnapshot().cells[opened.cellId]?.endAction).toBe("next_file");
    const openEntry = bridge.log.findLast((entry) => entry.startsWith("open:")) ?? "";
    expect(openEntry).toContain("loopFile=no");
  } finally {
    controller.dispose();
  }
});

test("seeking records a saveable position by URI, and dispose releases everything", async () => {
  const { bridge, controller } = make();
  try {
    controller.openLocalPaths(["/tmp/np-canvas/a.mp4"]);
    await settle();
    controller.actionEngine.seekRelative?.("c1", 4_000);
    expect(controller.positionByUri()).toEqual({ "/tmp/np-canvas/a.mp4": 5_000 });

    const source = controller.view().cells[0].sourceId;
    controller.dispose();
    expect(bridge.log).toContain(`close:${source}`);
    expect(controller.view().cells.length).toBe(0);
    // A second controller starts from nothing: no shared handle, no shared
    // cells (each owns a private `GridEngine` handle).
    const second = make();
    try {
      expect(second.controller.view().cells.length).toBe(0);
      expect(second.controller.view().grid).toBeNull();
      second.controller.openLocalPaths(["/tmp/np-canvas/z.mp4"]);
      await settle();
      expect(second.controller.view().cells.length).toBe(1);
      expect(second.bridge.log.some((entry) => entry.startsWith("close:"))).toBe(false);
    } finally {
      second.controller.dispose();
    }
  } finally {
    controller.dispose();
  }
});

test("a playlist opens its local videos, skips remote entries and adopts its grid state", async () => {
  // A **fresh** controller: the playlist is the first thing it ever does, so
  // no cell (and therefore no layout handle) exists when the grid state
  // arrives. `auto_cols` is deliberately not the layout default (`auto_rows`):
  // a state that is dropped would be visible here (H1).
  const { bridge, controller } = make();
  try {
    controller.loadPlaylist(playlistResult("/tmp/np-canvas", [
      "/tmp/np-canvas/clip-1.mp4",
      "/tmp/np-canvas/clip-2.mp4",
      "https://example.com/skip.m3u8",
      "/tmp/np-canvas/clip-3.mp4",
    ], { mode: "auto_cols" }));
    await settle(80);

    const view = controller.view();
    expect(view.cells.length).toBe(3);
    // Placeholder paths: the in-memory bridge opens any local path, which is
    // exactly what makes the remote skip provable here.
    const opens = bridge.log.filter((entry) => entry.startsWith("open:"));
    expect(opens.length).toBe(3);
    expect(opens.some((entry) => entry.includes("example.com"))).toBe(false);
    expect(view.cells[0].title).toBe("clip-1.mp4");

    // The `.gpls` grid state was adopted by the private layout, even though the
    // layout only existed after the first cell opened.
    expect(view.grid).not.toBeNull();
    expect(view.grid?.mode).toBe("auto_cols");
    expect(view.grid?.resolvedMode).toBe("auto_cols");

    // A refused open (a path the real bridge would throw for) becomes a cell
    // error, never a crash of the shell.
    expect(view.cells.every((cell) => cell.error === null)).toBe(true);
  } finally {
    controller.dispose();
  }
});

test("a cell's overlay callbacks run the same commands the menus do", async () => {
  const { bridge, controller } = make();
  try {
    controller.applyIntakePlan({
      placements: [
        { uri: "/tmp/np-canvas/one.mp4", is_list: true, list_index: 0, group_index: 0 },
        { uri: "/tmp/np-canvas/two.mp4", is_list: true, list_index: 1, group_index: 0 },
        // Single Mode needs a grid of at least two videos (upstream's rule).
        { uri: "/tmp/np-canvas/three.mp4" },
      ],
    });
    await settle();
    const source = controller.view().cells[0].sourceId;
    const actions = controller.overlayActions("c1");

    actions.onPlayPause();
    expect(bridge.log).toContain(`togglePause:${source}`);

    actions.onVolume(35);
    expect(bridge.log).toContain(`setVolumePercent:${source}:35`);

    actions.onMuteToggle();
    expect(bridge.log).toContain(`toggleMute:${source}`);

    actions.onSeek(2_500);
    expect(bridge.log).toContain(`seekAbsolute:${source}:2500:exact`);

    actions.onSeekRelative(1_000);
    expect(bridge.log).toContain(`seekRelative:${source}:1000:fast`);

    actions.onNext();
    await settle();
    expect(controller.view().cells[0].uri).toBe("/tmp/np-canvas/two.mp4");
    actions.onPrevious();
    await settle();
    expect(controller.view().cells[0].uri).toBe("/tmp/np-canvas/one.mp4");

    // A double click enters Single Mode for this cell.
    actions.onSingleMode();
    expect(controller.view().grid?.singleMode.videoId).toBe("c1");
    actions.onSingleMode();
    expect(controller.view().grid?.singleMode.active).toBe(false);

    // Close is a real close, and the cell's overlay state says so.
    expect(controller.overlayState("c1").mode).toBe("video");
    expect(controller.overlayState("c1").isActive).toBe(true);
    expect(controller.overlayState("c1").listPlace).toBe("1/2");
    actions.onClose();
    expect(controller.view().cells.length).toBe(1);
    expect(controller.overlayState("c1").mode).toBe("stopped");
  } finally {
    controller.dispose();
  }
});

test("the startup auto-open enumerates no clip when it was asked for none", async () => {
  // `testMedia()` is the one call that touches mpv's clip discovery. With zero
  // clips asked for, an idle mount must never reach it (the lazy rule).
  const bridge = new InMemoryPlaybackBridge({
    testMedia: ["/tmp/np-canvas/clip-10.mp4", "/tmp/np-canvas/clip-2.mp4"],
  });
  let asked = 0;
  const readClips = bridge.testMedia.bind(bridge);
  bridge.testMedia = () => {
    asked += 1;
    return readClips();
  };
  const counted = createPlaybackController({ bridge, config: { silent: true } });
  try {
    counted.runStartupAutoOpen({ testClips: 0, playlistPath: null, openPlaylist: () => {} });
    expect(asked).toBe(0);
    expect(counted.view().cells.length).toBe(0);

    // With clips asked for, the numeric suffix orders them (clip-2 first).
    counted.runStartupAutoOpen({ testClips: 1, playlistPath: null, openPlaylist: () => {} });
    expect(asked).toBe(1);
    await settle();
    expect(counted.view().cells.length).toBe(1);
    expect(counted.view().cells[0].uri).toBe("/tmp/np-canvas/clip-2.mp4");
    expect(naturalCompare("/x/clip-2.mp4", "/x/clip-10.mp4")).toBeLessThan(0);
    expect(naturalCompare("/x/clip-3.mp4", "/x/clip-1.mp4")).toBeGreaterThan(0);

    // A second call is inert: the startup ran once.
    counted.runStartupAutoOpen({ testClips: 4, playlistPath: null, openPlaylist: () => {} });
    expect(asked).toBe(1);
  } finally {
    counted.dispose();
  }
});

/** A playlist open result with the given URIs (the shape Rust answers). */
function playlistResult(
  baseDir: string,
  uris: readonly string[],
  gridState: Record<string, unknown> = { mode: "auto_rows" },
): PlaylistOpenResult {
  return {
    ok: true,
    path: `${baseDir}/fixture.gpls`,
    baseDir,
    overrides: {},
    videos: uris.map((uri) => ({ uri })),
    preserved: [],
    gridState,
    bookmarks: [],
    lists: [],
    windowState: null,
    snapshots: null,
    saveFlags: { position: false, state: true, window: false, pathsRelative: false },
    report: {
      loadedCount: uris.length,
      skippedNonLocal: [],
      skippedMissingLocal: [],
      skippedInvalid: 0,
      skippedLists: [],
      notice: null,
    },
    skippedRemoteCount: 1,
  };
}

// -- issue #87: default mute and the canvas's global mute toggle ------------

test("a cell opens muted when the shell asks for the default mute, and a playlist entry's own muted=false still wins", async () => {
  const { bridge, controller } = make({ muted: true });
  try {
    controller.openLocalPaths(["/tmp/np-canvas/a.mp4", "/tmp/np-canvas/b.mp4"]);
    await settle();

    // Both cells carry the default, and both sources were opened with it: the
    // Rust side turns that into `mute=yes` (never `ao=null` in production).
    const view = controller.view();
    expect(view.cells.length).toBe(2);
    expect(view.cells[0].muted).toBe(true);
    expect(view.cells[1].muted).toBe(true);
    expect(bridge.log.filter((entry) => entry.startsWith("open:")).length).toBe(2);

    // A `.gpls` entry that names its own `muted` is not overridden by the
    // default: the file's explicit value is the one the cell opens with.
    controller.closeAll();
    const playlist = playlistResult("/tmp/np-canvas", ["/tmp/np-canvas/c.mp4", "/tmp/np-canvas/d.mp4"]);
    playlist.videos = [{ uri: "/tmp/np-canvas/c.mp4", muted: false }, { uri: "/tmp/np-canvas/d.mp4" }];
    controller.loadPlaylist(playlist);
    await settle();
    const after = controller.view();
    expect(after.cells.length).toBe(2);
    expect(after.cells[0].muted).toBe(false);
    expect(after.cells[1].muted).toBe(true);
  } finally {
    controller.dispose();
  }
});

test("the canvas's global mute toggle mutes every cell, and unmutes them all once every cell is muted", async () => {
  const { bridge, controller } = make({ muted: true });
  try {
    controller.openLocalPaths(["/tmp/np-canvas/a.mp4", "/tmp/np-canvas/b.mp4"]);
    await settle();
    const sources = controller.view().cells.map((cell) => cell.sourceId);
    expect(controller.view().cells.every((cell) => cell.muted)).toBe(true);

    // Every cell is muted → the group toggle unmutes all of them, on the
    // bridge as well as in the view.
    controller.toggleAllMuted();
    expect(controller.view().cells.map((cell) => cell.muted)).toEqual([false, false]);
    for (const source of sources) expect(bridge.log).toContain(`setMuted:${source}:false`);
    expect(actionStateSnapshot().cells["c1"]?.muted).toBe(false);
    expect(actionStateSnapshot().cells["c2"]?.muted).toBe(false);

    // One unmuted cell is enough for the toggle to mute the whole group.
    controller.actionEngine.setMuted?.("c2", true);
    expect(controller.view().cells.map((cell) => cell.muted)).toEqual([false, true]);
    controller.toggleAllMuted();
    expect(controller.view().cells.map((cell) => cell.muted)).toEqual([true, true]);
    for (const source of sources) expect(bridge.log).toContain(`setMuted:${source}:true`);

    // With no cell open the toggle is a no-op, never a stray bridge command.
    controller.closeAll();
    const before = bridge.log.length;
    controller.toggleAllMuted();
    expect(bridge.log.length).toBe(before);
  } finally {
    controller.dispose();
  }
});

test("the default mute is asked for every new cell, so a Settings change applies to the next open", async () => {
  // The shell's live policy: `video_defaults/muted` flipped in Settings between
  // two opens must reach the SECOND cell without recreating the controller
  // (issue #87 review M1).
  let muted = true;
  const { bridge, controller } = make({ muted: false, defaultMuted: () => muted });
  try {
    controller.openLocalPaths(["/tmp/np-canvas/a.mp4"]);
    await settle();

    // The getter wins over the frozen `config.muted` (false here), and the
    // source really opened with that mute (the simulated status mirrors it).
    expect(controller.view().cells[0].muted).toBe(true);

    // Flip the backing setting, then open another file: the new cell asks the
    // getter again, while the already-open cell keeps the state it has.
    muted = false;
    controller.openLocalPaths(["/tmp/np-canvas/b.mp4"]);
    await settle();
    const [first, second] = controller.view().cells;
    expect(first.muted).toBe(true);
    expect(second.muted).toBe(false);
    expect(bridge.log.filter((entry) => entry.startsWith("open:")).length).toBe(2);

    // A `.gpls` entry naming its own `muted` still wins over the live default
    // (the playlist replaces the canvas, so its cell is the only one left).
    muted = true;
    const playlist = playlistResult("/tmp/np-canvas", ["/tmp/np-canvas/c.mp4"]);
    playlist.videos = [{ uri: "/tmp/np-canvas/c.mp4", muted: false }];
    controller.loadPlaylist(playlist);
    await settle();
    expect(controller.view().cells.length).toBe(1);
    expect(controller.view().cells[0].muted).toBe(false);

    // One more plain open still reads the (now true) live policy.
    controller.openLocalPaths(["/tmp/np-canvas/d.mp4"]);
    await settle();
    const after = controller.view().cells;
    expect(after.length).toBe(2);
    expect(after[0].muted).toBe(false);
    expect(after[1].muted).toBe(true);
  } finally {
    controller.dispose();
  }
});

test("a getter that throws falls back to the frozen mute instead of breaking the open", async () => {
  const { controller } = make({
    muted: true,
    defaultMuted: () => {
      throw new Error("the store handle is gone");
    },
  });
  try {
    controller.openLocalPaths(["/tmp/np-canvas/a.mp4"]);
    await settle();
    const cell = controller.view().cells[0];
    expect(cell.muted).toBe(true);
    expect(cell.error).toBeNull();
  } finally {
    controller.dispose();
  }
});

// -- issue #89: the layout exists before the first cell is published --------
//
// The dropped file's first frame used to be a `320×180` box in the canvas's
// top-left corner for ~2.4 s: `syncVideos` early-returned on a missing layout
// handle, so `publish()` emitted `{ cells: [c1], grid: null }` and the canvas
// fell back to its placeholder size until mpv reported the source's shape.
// These two tests are the regression guards (ADR 0035).

/** The one cell's rectangle, as the Rust layout really answered it. */
function cellRectOf(
  controller: PlaybackController,
  cellId: string,
): { x: number; y: number; w: number; h: number } | undefined {
  return controller.view().grid?.cells.find((cell) => cell.videoId === cellId)?.rect;
}

test("the first cell publishes the full canvas rectangle before any status arrives", async () => {
  const { controller } = make();
  try {
    // The canvas measured itself, THEN the file arrived: the ordinary order a
    // drop follows (`onLayout` first, `applyIntakePlan` second).
    const canvasWidth = 1440;
    const canvasHeight = 891;
    controller.setContainerSize(canvasWidth, canvasHeight);

    controller.openLocalPaths(["/tmp/np-canvas/dropped.mp4"]);
    // NO `settle()`: this is the very state the first frame draws from, before
    // the open chain runs and before any status/shape could arrive.
    const first = controller.view();
    expect(first.cells.length).toBe(1);
    expect(first.grid).not.toBeNull();
    expect(first.containerWidth).toBe(canvasWidth);
    expect(first.containerHeight).toBe(canvasHeight);
    expect(first.grid?.width).toBe(canvasWidth);
    expect(first.grid?.height).toBe(canvasHeight);
    const rect = cellRectOf(controller, "c1");
    expect(rect).toEqual({ x: 0, y: 0, w: canvasWidth, h: canvasHeight });
    // The placeholder this issue removed, asserted explicitly so a regression
    // names itself.
    expect(rect).not.toEqual({ x: 0, y: 0, w: 320, h: 180 });

    // Two files in one drop: both rects are real and stacked by the default
    // `auto_rows` layout, still before any status arrives.
    controller.openLocalPaths(["/tmp/np-canvas/second.mp4"]);
    const both = controller.view();
    expect(both.cells.length).toBe(2);
    expect(both.grid?.cells.map((cell) => cell.videoId)).toEqual(["c1", "c2"]);
    const lower = cellRectOf(controller, "c2");
    expect(lower?.x).toBe(0);
    expect(lower?.w).toBe(canvasWidth);
    expect(lower?.y).toBeGreaterThan(0);
    // The two rows together are exactly the canvas: nothing is a placeholder.
    expect((lower?.y ?? 0) + (lower?.h ?? 0)).toBe(canvasHeight);
    await settle();
  } finally {
    controller.dispose();
  }
});

test("an intake plan's and a playlist's first cell both publish a real grid synchronously", async () => {
  const { controller } = make();
  try {
    controller.setContainerSize(1440, 891);

    controller.applyIntakePlan({ placements: [{ uri: "/tmp/np-canvas/intake.mp4" }] });
    const intake = controller.view();
    expect(intake.cells.length).toBe(1);
    expect(intake.grid).not.toBeNull();
    expect(cellRectOf(controller, "c1")).toEqual({ x: 0, y: 0, w: 1440, h: 891 });
    await settle();

    // A playlist replaces the cells and adopts its own grid state, and its
    // first cell is laid out just as early. (The ids keep counting across the
    // replaced document: `c1` was the intake plan's cell.)
    controller.loadPlaylist(
      playlistResult("/tmp/np-canvas", ["/tmp/np-canvas/one.mp4", "/tmp/np-canvas/two.mp4"]),
    );
    const playlist = controller.view();
    expect(playlist.cells.map((cell) => cell.cellId)).toEqual(["c2", "c3"]);
    expect(playlist.grid).not.toBeNull();
    const top = cellRectOf(controller, "c2");
    const bottom = cellRectOf(controller, "c3");
    expect(top?.x).toBe(0);
    expect(top?.y).toBe(0);
    expect(top?.w).toBe(1440);
    expect(bottom?.w).toBe(1440);
    expect(bottom?.y).toBeGreaterThan(0);
    expect((bottom?.y ?? 0) + (bottom?.h ?? 0)).toBe(891);
    await settle();
  } finally {
    controller.dispose();
  }
});

test("a container resize republishes the cell rectangles even when nothing else changed", async () => {
  const { controller } = make();
  try {
    controller.setContainerSize(1440, 891);
    controller.openLocalPaths(["/tmp/np-canvas/a.mp4"]);
    await settle();

    // The subscribers' view: `cellStyle`'s `bindProp` only re-runs when the
    // published signal emits, and the signature used to end with the cell
    // COUNT — so a geometry-only change (count still 1, every playback value
    // identical) never reached the canvas and the cell kept its old rectangle
    // until something else changed (issue #89).
    let publishes = 0;
    const stop = controller.onUpdate(() => {
      publishes += 1;
    });
    expect(cellRectOf(controller, "c1")).toEqual({ x: 0, y: 0, w: 1440, h: 891 });

    controller.setContainerSize(720, 405);
    expect(controller.view().cells.length).toBe(1);
    expect(cellRectOf(controller, "c1")).toEqual({ x: 0, y: 0, w: 720, h: 405 });
    expect(controller.view().containerWidth).toBe(720);
    expect(controller.view().containerHeight).toBe(405);
    expect(publishes).toBeGreaterThan(0);
    stop();
  } finally {
    controller.dispose();
  }
});

test("setPicture forwards viewMode, anchor, flip/transpose, and loadExternalSubtitle runs sub-add", async () => {
  const { bridge, controller } = make();
  try {
    controller.openLocalPaths(["/tmp/np-canvas/a.mp4"]);
    await settle();
    bridge.log.length = 0;

    controller.setPicture("c1", {
      viewMode: "stretch",
      anchor: "top_right",
      transform: "hflip",
    });
    controller.loadExternalSubtitle("c1", "/tmp/np-canvas/a.srt");

    expect(bridge.log.some((entry) => entry.includes("keepaspect=no"))).toBe(true);
    expect(bridge.log.some((entry) => entry.includes("panscan=0"))).toBe(true);
    expect(bridge.log.some((entry) => entry.includes("video-align-x=1"))).toBe(true);
    expect(bridge.log.some((entry) => entry.includes("video-align-y=-1"))).toBe(true);
    expect(bridge.log.some((entry) => entry.includes("vf=hflip"))).toBe(true);
    expect(bridge.log.some((entry) => entry.includes("sub-add"))).toBe(true);
  } finally {
    controller.dispose();
  }
});

test("live defaultVolumePercent and defaultVolumeMaxPercent apply to newly opened cells", async () => {
  let liveVolume = 65;
  let liveMax = 150;
  const bridge = new InMemoryPlaybackBridge();
  const controller = createPlaybackController({
    bridge,
    config: {
      silent: true,
      volumePercent: 100,
      volumeMaxPercent: 100,
      defaultVolumePercent: () => liveVolume,
      defaultVolumeMaxPercent: () => liveMax,
    },
  });
  try {
    controller.openLocalPaths(["/tmp/np-canvas/a.mp4"]);
    await settle();
    expect(controller.view().cells[0]?.volumePercent).toBe(65);

    liveVolume = 180;
    liveMax = 140;
    controller.openLocalPaths(["/tmp/np-canvas/b.mp4"]);
    await settle();
    expect(controller.view().cells[1]?.volumePercent).toBe(140);

    const playlist = playlistResult("/tmp/np-canvas", ["/tmp/np-canvas/c.mp4"]);
    playlist.videos = [{ uri: "/tmp/np-canvas/c.mp4", volume: 40 }];
    controller.loadPlaylist(playlist);
    await settle();
    expect(controller.view().cells[0]?.volumePercent).toBe(40);
  } finally {
    controller.dispose();
  }
});

test("getDecodePolicy is queried live for every cell open", async () => {
  const seenHwdec: Array<string | undefined> = [];
  const bridge = new InMemoryPlaybackBridge();
  const origOpen = bridge.openSource.bind(bridge);
  bridge.openSource = (path, options) => {
    seenHwdec.push(options.hwdec);
    return origOpen(path, options);
  };
  let current = { hwdec: "no", hwdecExtraFrames: "0" };
  const controller = createPlaybackController({
    bridge,
    config: {
      silent: true,
      getDecodePolicy: () => current,
    },
  });
  try {
    controller.openLocalPaths(["/tmp/np-canvas/a.mp4"]);
    await settle();
    current = { hwdec: "videotoolbox-copy", hwdecExtraFrames: "2" };
    controller.openLocalPaths(["/tmp/np-canvas/b.mp4"]);
    await settle();
    expect(seenHwdec).toEqual(["no", "videotoolbox-copy"]);
  } finally {
    controller.dispose();
  }
});

test("EOF rising edge dispatches endAction once without double-firing", async () => {
  const bridge = new InMemoryPlaybackBridge();
  let eofFlag = false;
  const origStatuses = bridge.statuses.bind(bridge);
  bridge.statuses = () => origStatuses().map((s) => ({ ...s, eof: eofFlag }));
  const controller = createPlaybackController({
    bridge,
    config: { silent: true },
  });
  try {
    controller.loadPlaylist({
      ok: true,
      path: "/tmp/np-canvas/eof.gpls",
      baseDir: "/tmp/np-canvas",
      overrides: {},
      gridState: {},
      videos: [
        {
          uri: "/tmp/np-canvas/a.mp4",
          raw: { uri: "/tmp/np-canvas/a.mp4", end_action: "pause" },
          end_action: "pause",
          list: ["/tmp/np-canvas/a.mp4"],
          isList: false,
        },
      ],
      preserved: [],
      bookmarks: [],
      lists: [],
      windowState: null,
      snapshots: null,
      saveFlags: {
        position: false,
        state: false,
        window: false,
        pathsRelative: false,
      },
      report: {
        loadedCount: 1,
        skippedNonLocal: [],
        skippedMissingLocal: [],
        skippedInvalid: 0,
        skippedLists: [],
        notice: null,
      },
      skippedRemoteCount: 0,
    });
    await settle();
    eofFlag = true;
    await settle(600);
    const pauseCalls = bridge.log.filter((entry) => entry.startsWith("pause:")).length;
    expect(pauseCalls).toBe(1);
    await settle(600);
    expect(bridge.log.filter((entry) => entry.startsWith("pause:")).length).toBe(1);
  } finally {
    controller.dispose();
  }
});
