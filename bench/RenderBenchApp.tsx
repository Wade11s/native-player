// The P0.3 benchmark harness: 1, 4, 9 or 16 local 1080p30 clips played by
// libmpv's software renderer into `gpuView` (wgpu) surfaces, in both mounting
// modes the issue asks us to compare.
//
// This file is NOT a `*.test.tsx`: the default `nsh test` / CI run must never
// decode video or touch the GPU. `scripts/bench_render.sh` drives it off
// screen with `nsh test bench/RenderBenchApp.tsx --target macos --headless`
// and reads the `RESULT {...}` line this screen prints; the numbers go into
// `docs/spike/p0.3-render-benchmark.md`.
//
// Modes:
// - `per-cell`   — one `gpuView` per cell, each with its own sourceId.
// - `shared`     — one `gpuView` for the whole grid, one quad per cell at the
//                  cell's sub-rectangle (`cells` prop).
//
// Every source plays with `ao=null` (silent) and `loop-file=inf`, so a run can
// last minutes without audio through the speakers.

import { computed, gpuView, mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { VideoGrid } from "player-core";
import { Button } from "../src/ui";

/** A cell of the shared grid: the source and its `0..1` rectangle. */
type VideoCell = { id: string; x: number; y: number; w: number; h: number };

/** The renderer registered by `player-core` (`nativeplayer/video`). */
const VideoView = gpuView<
  { sourceId: string; cells: VideoCell[]; visible: boolean },
  {}
>("nativeplayer/video", { props: ["sourceId", "cells", "visible"] });

/** The measured window and warm-up, from `scripts/bench_render.sh`
 * (`NATIVEPLAYER_BENCH_DURATION_MS` / `..._WARMUP_MS`). */
const plan = VideoGrid.benchPlan();
/** The cell counts the issue's table asks for. */
const COUNTS = [1, 4, 9, 16];

type BenchMode = "per-cell" | "shared";

const engine = VideoGrid.engine();
const clips = signal<string[]>(VideoGrid.testMedia());

const ids = signal<string[]>([]);
const mode = signal<BenchMode>("per-cell");
/** Whether the cells are "on screen": `false` puts every source on the
 * hidden-cell path (`skip_rendering`, no wakes, SPEC §8.5). */
const visible = signal(true);
const status = signal("IDLE");
/** When the current session opened its sources (`usage().wallMs`), for the
 * long soak's cumulative report. */
let sessionStart = 0;
let sessionMode: BenchMode = "per-cell";

/** Rows of source ids, as the square grid the cell count implies. */
const rows = computed<string[][]>(() => {
  const list = ids();
  const side = Math.max(1, Math.round(Math.sqrt(list.length)));
  const result: string[][] = [];
  for (let row = 0; row < side && row * side < list.length; row += 1) {
    result.push(list.slice(row * side, row * side + side));
  }
  return result;
});

/** The shared grid's cells, in the same row-major order. */
const sharedCells = computed<VideoCell[]>(() => {
  const list = ids();
  const side = Math.max(1, Math.round(Math.sqrt(list.length)));
  return list.map((id, index) => ({
    id,
    x: (index % side) / side,
    y: Math.floor(index / side) / side,
    w: 1 / side,
    h: 1 / side,
  }));
});

let timers: ReturnType<typeof setTimeout>[] = [];

function clearTimers() {
  for (const timer of timers) clearTimeout(timer);
  timers = [];
}

/** One source's share of a measured window. */
type StreamSample = {
  id: string;
  fps: number;
  rate: number;
  frames: number;
  advancedMs: number;
  error: string;
};

/** The measured window, as the script and the report read it. */
function summarize(
  measuredMode: BenchMode,
  count: number,
  started: { wallMs: number; cpuMs: number },
  before: ReturnType<typeof VideoGrid.metrics>,
  ended: { wallMs: number; cpuMs: number },
  after: ReturnType<typeof VideoGrid.metrics>,
): unknown {
  const wallMs = Math.max(1, ended.wallMs - started.wallMs);
  const cpuMs = Math.max(0, ended.cpuMs - started.cpuMs);
  const streams: StreamSample[] = after.map((source) => {
    const earlier = before.find((candidate) => candidate.id === source.id);
    const frames = source.framesRendered - (earlier?.framesRendered ?? 0);
    const advancedMs = source.timePosMs - (earlier?.timePosMs ?? 0);
    return {
      id: source.id,
      fps: Math.round((frames * 1000 * 100) / wallMs) / 100,
      rate: Math.round((advancedMs / wallMs) * 1000) / 1000,
      frames,
      advancedMs,
      error: source.error,
    };
  });
  const sum = (values: number[]) => values.reduce((total, value) => total + value, 0);
  const first = after[0];
  return {
    mode: measuredMode,
    count,
    streams: after.length,
    wallMs,
    cpuMs,
    cpuPercent: Math.round((cpuMs * 1000) / wallMs) / 10,
    totalFps: Math.round(sum(streams.map((stream) => stream.fps)) * 100) / 100,
    minFps: Math.min(...streams.map((stream) => stream.fps)),
    meanRate: Math.round((sum(streams.map((stream) => stream.rate)) / Math.max(1, streams.length)) * 1000) / 1000,
    targetPx: first ? [first.width, first.height] : [0, 0],
    sourcePx: first ? [first.sourceWidth, first.sourceHeight] : [0, 0],
    errors: streams.filter((stream) => stream.error !== "").map((stream) => `${stream.id}: ${stream.error}`),
    perStream: streams,
  };
}

/** Open `count` clips, play them in `nextMode`, measure, and print the result. */
function run(nextMode: BenchMode, count: number) {
  clearTimers();
  status.set(`OPENING ${nextMode} ${count}`);
  let opened: string[] = [];
  try {
    VideoGrid.closeAll();
    ids.set([]);
    const available = clips();
    if (available.length === 0) {
      status.set("NO_CLIPS");
      return;
    }
    opened = [];
    for (let index = 0; index < count; index += 1) {
      opened.push(VideoGrid.openSource(available[index % available.length], true));
    }
  } catch (error) {
    ids.set([]);
    status.set(`ERROR ${String(error)}`);
    return;
  }
  mode.set(nextMode);
  sessionMode = nextMode;
  sessionStart = VideoGrid.usage().wallMs;
  ids.set(opened);
  timers.push(
    setTimeout(() => {
      status.set(`RUNNING ${nextMode} ${count}`);
      const started = VideoGrid.usage();
      const before = VideoGrid.metrics();
      timers.push(
        setTimeout(() => {
          const ended = VideoGrid.usage();
          const after = VideoGrid.metrics();
          status.set(`RESULT ${JSON.stringify(summarize(nextMode, count, started, before, ended, after))}`);
        }, plan.durationMs),
      );
    }, plan.warmupMs),
  );
}

/** How the session has done since it opened its sources: the long soak's
 * check that every stream kept playing (`bench/soak.test.tsx`). */
function report() {
  const metrics = VideoGrid.metrics();
  const elapsedMs = Math.max(1, VideoGrid.usage().wallMs - sessionStart);
  status.set(
    `SOAK ${JSON.stringify({
      mode: sessionMode,
      count: metrics.length,
      elapsedMs,
      streams: metrics.map((source) => ({
        id: source.id,
        frames: source.framesRendered,
        skipped: source.framesSkipped,
        fps: Math.round((source.framesRendered * 1000 * 100) / elapsedMs) / 100,
        timePosMs: source.timePosMs,
        visible: source.visible,
        error: source.error,
      })),
      errors: metrics.filter((source) => source.error !== "").map((source) => source.error),
    })}`,
  );
}

/** Close every cell and open a new one in its place, 20 times (the leak and
 * crash check the issue asks for). */
function stress() {
  clearTimers();
  VideoGrid.closeAll();
  ids.set([]);
  mode.set("per-cell");
  const available = clips();
  if (available.length === 0) {
    status.set("NO_CLIPS");
    return;
  }
  let cycle = 0;
  let current = "";
  const step = () => {
    if (cycle >= 20) {
      const metrics = VideoGrid.metrics();
      const frames = metrics.reduce((total, source) => total + source.framesRendered, 0);
      status.set(
        `STRESS done 20 cycles, ${metrics.length} source(s) open, ${frames} frames rendered`,
      );
      return;
    }
    cycle += 1;
    if (current !== "") VideoGrid.closeSource(current);
    try {
      current = VideoGrid.openSource(available[cycle % available.length], true);
    } catch (error) {
      status.set(`STRESS ERROR ${String(error)}`);
      return;
    }
    ids.set([current]);
    status.set(`STRESS ${cycle}/20`);
    timers.push(setTimeout(step, 150));
  };
  step();
}

/** The grid: one `gpuView` per cell, or one for the whole grid. */
function Grid() {
  return (
    <View class="relative flex-1 bg-video-bg">
      <If when={mode() === "shared"} else={PerCellGrid()}>
        {() => SharedGrid()}
      </If>
    </View>
  );
}

function PerCellGrid() {
  return (
    <View class="flex-1 flex-col gap-px p-px">
      <Each of={rows()} key={(row) => row.join("/")}>
        {(row) => (
          <View class="flex-1 flex-row gap-px">
            <Each of={row()} key={(id) => id}>
              {(id, index) => (
                <VideoView
                  sourceId={id()}
                  cells={[]}
                  visible={visible()}
                  class="relative flex-1 overflow-hidden rounded-sm bg-black"
                >
                  <Text class="absolute top-px left-px rounded-sm bg-overlay-surface px-1 text-xs text-overlay-text">
                    {`${index() + 1}: ${id()}`}
                  </Text>
                </VideoView>
              )}
            </Each>
          </View>
        )}
      </Each>
    </View>
  );
}

function SharedGrid() {
  return (
    <View class="relative flex-1">
      <VideoView sourceId="" cells={sharedCells()} visible={visible()} class="flex-1" />
      <View class="absolute top-2 right-2 rounded-sm bg-overlay-surface px-2 py-1">
        <Text testID="bench-cells" class="text-xs text-overlay-text">
          {`shared grid: ${ids().length} cell(s)`}
        </Text>
      </View>
    </View>
  );
}

function RunButton(props: { nextMode: BenchMode; count: number; label: string }) {
  return (
    <Button
      variant="outline"
      size="sm"
      testID={`run-${props.nextMode}-${props.count}`}
      accessibilityLabel={props.label}
      onPress={() => run(props.nextMode, props.count)}
    >
      <Text>{props.label}</Text>
    </Button>
  );
}

function Bench() {
  return (
    <View class="flex-1 flex-col bg-video-bg">
      <View class="gap-1 p-2">
        <View class="flex-row flex-wrap items-center gap-1">
          <Each of={["per-cell", "shared"] as BenchMode[]} key={(value) => value}>
            {(value) => (
              <View class="flex-row gap-1">
                <Each of={COUNTS} key={(count) => String(count)}>
                  {(count) => (
                    <RunButton
                      nextMode={value()}
                      count={count()}
                      label={`${value()} ${count()}`}
                    />
                  )}
                </Each>
              </View>
            )}
          </Each>
          <Button
            variant="destructive"
            size="sm"
            testID="stop"
            accessibilityLabel="Stop"
            onPress={() => {
              clearTimers();
              VideoGrid.closeAll();
              ids.set([]);
              status.set("IDLE");
            }}
          >
            <Text>Stop</Text>
          </Button>
          <Button
            variant="secondary"
            size="sm"
            testID="hide"
            accessibilityLabel="Toggle cell visibility"
            onPress={() => visible.set(!visible())}
          >
            <Text>Hide/Show</Text>
          </Button>
          <Button
            variant="secondary"
            size="sm"
            testID="report"
            accessibilityLabel="Soak report"
            onPress={report}
          >
            <Text>Report</Text>
          </Button>
          <Button
            variant="secondary"
            size="sm"
            testID="stress"
            accessibilityLabel="Reopen 20 times"
            onPress={stress}
          >
            <Text>Reopen 20×</Text>
          </Button>
        </View>
        <Text testID="bench-engine" class="text-xs text-muted-foreground">
          {`engine: ${engine.available ? engine.version : engine.error} · client ${engine.clientApi} · ${engine.softwareFormat} · zimg ${engine.hasZimg}`}
        </Text>
        <Text testID="bench-clips" class="text-xs text-muted-foreground">
          {`clips: ${clips().length}`}
        </Text>
        <Text testID="bench-soak" class="text-xs text-muted-foreground">
          {`soak:${plan.soak ? "on" : "off"}`}
        </Text>
      </View>
      <Grid />
      <View class="p-2">
        <Text testID="bench-status" class="text-xs text-foreground">
          {status()}
        </Text>
      </View>
    </View>
  );
}

mount(() => (
  <Window id="main">
    <View class="flex-1 bg-video-bg">
      <Bench />
    </View>
  </Window>
));
