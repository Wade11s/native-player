// The `gpuView` identity entry (P1.4, issue #10): the real `GridSurface` with
// real libmpv sources drawn by the real `nativeplayer/video` renderer, so
// `GridGpuView.test.tsx` can prove that a layout swap moves the views without
// restarting playback.
//
// The test presses buttons and reads text; the app (never the test file) calls
// the native modules, which is what `nsh test --target` allows. Every source
// plays with `ao=null` (`silent: true`), so a run is inaudible.
//
// The report line carries, per source, its `time-pos`, frames rendered and
// error; and, per cell, the `gpuView`'s `sourceId`, so the test can see the
// same view keep the same source across a position swap.

import { gpuView, mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { Button } from "../../ui";
import { GridSurface } from "./GridSurface";
import {
  applyGridAction,
  ensureGrid,
  gridActions,
  gridView,
  setGridVideos,
} from "./gridStore";
import { PlayerEngine, VideoGrid } from "player-core";

/** The renderer `player-core` registers (`lib.rs`). */
const VideoView = gpuView<
  { sourceId: string; cells: { id: string; x: number; y: number; w: number; h: number }[]; visible: boolean },
  {}
>("nativeplayer/video", { props: ["sourceId", "cells", "visible"] });

/** The layout's video ids, in the order they are opened. */
const VIDEOS = ["A", "B", "C"];

/** Each layout video's source id, once the sources are open. */
const sourceIds = signal<Record<string, string>>({});
/** What this machine can play, read once: the test's skip reason. */
const engine = VideoGrid.engine();
/** The generated test clips (`scripts/make_test_media.sh`). */
const clips = VideoGrid.testMedia();
/** The app's own status marker the test waits for / skips on. */
const status = signal(
  `engine=${engine.available ? "on" : "off"} clips=${clips.length}`,
);
/** The last report the test parses (`REPORT {...}`). */
const report = signal("");
/** How many reports were taken: the test waits for it to change, so it never
 * reads a report text from before its press. */
const reportSeq = signal(0);
/** The engine session the volume/mute check reads (one is enough: layout
 * actions never touch any session). */
let sessionId = "";

ensureGrid();
setGridVideos(VIDEOS);
applyGridAction({ type: "setContainerSize", width: 1200, height: 700 });

function openAll(): void {
  status.set(`engine=${engine.available ? "on" : "off"} clips=${clips.length}`);
  if (!engine.available || clips.length === 0) return;

  try {
    VideoGrid.closeAll();
    PlayerEngine.closeAll();
    const opened: Record<string, string> = {};
    for (let index = 0; index < VIDEOS.length; index += 1) {
      opened[VIDEOS[index]] = VideoGrid.openSource(clips[index % clips.length], true);
    }
    sourceIds.set(opened);

    // One paused engine session with a known volume and mute: the layout
    // must never change them (it does not talk to the engine at all).
    sessionId = PlayerEngine.createSessionPaused(clips[0], null);
    PlayerEngine.setVolumePercent(sessionId, 37);
    PlayerEngine.setMuted(sessionId, true);

    applyGridAction({ type: "setVideos", videoIds: VIDEOS });
    status.set(`running sources=${Object.keys(opened).length}`);
  } catch (error) {
    status.set(`error ${String(error)}`);
    VideoGrid.closeAll();
    PlayerEngine.closeAll();
  }
}

/** Swap two cells' positions through the layout, not the views. */
function swap(): void {
  applyGridAction({
    type: "dropTile",
    srcId: "A",
    dstId: "B",
    zone: "center",
    isReplace: false,
  });
  status.set(`swapped ${gridView()?.order.join("") ?? ""}`);
}

function makeReport(): void {
  const metrics = VideoGrid.metrics();
  const roster = PlayerEngine.snapshot();
  const sources = metrics.map((source) => ({
    id: source.id,
    timePosMs: source.timePosMs,
    frames: source.framesRendered,
    skipped: source.framesSkipped,
    visible: source.visible,
    error: source.error,
  }));
  const session = roster.find((entry) => entry.id === sessionId);
  const cells = (gridView()?.cells ?? []).map((cell) => ({
    slotKey: cell.slotKey,
    videoId: cell.videoId,
    x: cell.rect.x,
    y: cell.rect.y,
    w: cell.rect.w,
    h: cell.rect.h,
  }));
  reportSeq.set(reportSeq() + 1);
  report.set(
    `REPORT ${JSON.stringify({
      status: status(),
      sources: sources.length,
      streams: sources,
      cells,
      sourcesById: sourceIds(),
      volumePercent: session?.volumePercent ?? null,
      muted: session?.muted ?? null,
      order: gridView()?.order ?? [],
    })}`,
  );
}

function closeAll(): void {
  VideoGrid.closeAll();
  PlayerEngine.closeAll();
  sourceIds.set({});
  status.set(`closed sources=${VideoGrid.metrics().length}`);
  makeReport();
}

function GpuGridApp() {
  return (
    <Window id="main">
      <View class="flex-1 bg-background">
        <View class="flex-row flex-wrap items-center gap-1 border-b border-border p-2">
          <Button size="sm" testID="start" accessibilityLabel="Open sources" onPress={() => openAll()}>
            <Text>Start</Text>
          </Button>
          <Button size="sm" variant="outline" testID="swap" accessibilityLabel="Swap two cells" onPress={() => swap()}>
            <Text>Swap</Text>
          </Button>
          <Button size="sm" variant="outline" testID="report" accessibilityLabel="Report" onPress={() => makeReport()}>
            <Text>Report</Text>
          </Button>
          <Button size="sm" variant="outline" testID="close-all" accessibilityLabel="Close all sources" onPress={() => closeAll()}>
            <Text>Close all</Text>
          </Button>
        </View>
        <View class="p-2">
          <Text testID="gpu-status" class="text-xs text-foreground">
            {status()}
          </Text>
          <Text testID="gpu-report-seq" class="text-xs text-muted-foreground">
            {`report-seq:${reportSeq()}`}
          </Text>
          <Text testID="gpu-report" class="text-xs text-muted-foreground">
            {report()}
          </Text>
        </View>
        <View class="flex-1">
          <GridSurface
            testID="grid-surface"
            renderCell={(cell) => (
              <VideoView
                testID={`gpu-${cell.videoId ?? cell.slotKey}`}
                sourceId={
                  cell.videoId === null ? "" : (sourceIds()[cell.videoId] ?? "")
                }
                cells={[]}
                visible={true}
                class="w-full h-full"
              />
            )}
          />
        </View>
      </View>
    </Window>
  );
}

mount(GpuGridApp);
