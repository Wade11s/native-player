// The spike's video session: lazy prerequisites, source open/close and the
// render-path sampler (issue #5; review M1 and H2).
//
// Review M1: the earlier version called `VideoGrid.engine()` (which loads
// libmpv through `dlopen`) and `VideoGrid.testMedia()` (which scans
// `testdata/` synchronously) at *module scope*, so every idle UI test loaded
// libmpv. Both now live in `ensureVideoPlan()`, which only an explicit video
// action calls; an untouched spike reports `videoPlan=unprobed` and never
// touches libmpv or the filesystem.
//
// Review H2: `SourceRegistry` is process-wide in `player-core`
// (`ext/player-core/src/render/registry.rs`), so a test's failure cleanup must
// not depend on pressing a UI button that a native menu or dialog may cover.
// `closeAllSpikeVideos()` calls the native module directly and reports what is
// left (`VideoGrid.metrics().length`), which is what the native test checks in
// its `finally` block.
//
// NSH 0.10.1 has no worker/thread-offload primitive for JS (`.nsh/types/nsh/`
// declares none: only `setTimeout`/`queueMicrotask`, and `process.run` needs a
// `capabilities.process.execute` grant `nsh.json` does not have). `openSource`
// and `closeAll` are therefore still synchronous calls on the JS thread, but
// they are now confined to explicit video actions, and every call is timed so
// the measured cost is recorded in `docs/spike/p0.4-input-and-overlay.md`
// instead of being hidden.

import { signal } from "nsh";
import { VideoGrid } from "player-core";

/** Whether the video prerequisites were looked at, and what they are. */
export type VideoPlanState = "unprobed" | "ready" | "unavailable";

/** The video prerequisites of this machine, as the spike reports them. */
export interface VideoPlan {
  state: VideoPlanState;
  /** `"on"` when libmpv loaded, `"off"` when it did not. */
  engine: "on" | "off";
  /** How many generated test clips `VideoGrid.testMedia()` found. */
  clips: number;
  /** libmpv's client API version (`"2.6"`), empty when it did not load. */
  clientApi: string;
  /** `"unprobed"`, `"ok"`, `"engine-off"` or `"clips-0"` (the tests read this). */
  reason: string;
  /** How long the probe took (libmpv `dlopen` + the clip scan), in ms. */
  probeMs: number;
}

const UNPROBED: VideoPlan = {
  state: "unprobed",
  engine: "off",
  clips: 0,
  clientApi: "",
  reason: "unprobed",
  probeMs: 0,
};

/** The prerequisite state (never touched until `ensureVideoPlan()` runs). */
export const videoPlan = signal<VideoPlan>(UNPROBED);

/** The clips the plan found (empty before the probe). */
const planClips = signal<string[]>([]);

/** The measured cost of the last `openSource`/`closeAll` call, in ms (M1). */
const timings = signal({ openMs: 0, closeMs: 0 });
export const videoTimings = timings;

/** Probes libmpv and the generated clips once; later calls read the result.
 * This is the only place that loads libmpv or scans `testdata/`. */
export function ensureVideoPlan(): VideoPlan {
  const current = videoPlan();
  if (current.state !== "unprobed") return current;
  const started = performance.now();
  const engine = VideoGrid.engine();
  const clips = VideoGrid.testMedia();
  const probeMs = Math.round(performance.now() - started);
  const reason = !engine.available ? "engine-off" : clips.length === 0 ? "clips-0" : "ok";
  const next: VideoPlan = {
    state: reason === "ok" ? "ready" : "unavailable",
    engine: engine.available ? "on" : "off",
    clips: clips.length,
    clientApi: engine.clientApi,
    reason,
    probeMs,
  };
  planClips.set(clips);
  videoPlan.set(next);
  return next;
}

/** The clips the probe found (the tests read the first one as a real path). */
export function spikeClips(): string[] {
  return planClips();
}

/** The diagnostics line the tests parse:
 * `videoPlan=<state> reason=<reason> engine=<on|off> clips=<n> api=<v> probeMs=<n> openMs=<n> closeMs=<n>`. */
export function planLine(): string {
  const plan = videoPlan();
  const measured = timings();
  return (
    `videoPlan=${plan.state} reason=${plan.reason} engine=${plan.engine} clips=${plan.clips}` +
    ` api=${plan.clientApi === "" ? "-" : plan.clientApi} probeMs=${plan.probeMs}` +
    ` openMs=${measured.openMs} closeMs=${measured.closeMs}`
  );
}

/** The render-path sample the tests read: frames published, `time-pos`,
 * errors and how many sources loaded. */
export const videoStatus = signal("frames=0 pos=0 errors=0 loaded=0");

/** Sources `VideoGrid` still has registered (process-wide in `player-core`).
 * It is the app's own view of the registry, so a test can assert that cleanup
 * really emptied it — a native module is not callable from the test file under
 * `--target` ("VideoGrid.engine of the native module 'player-core' is not
 * available in the test file under --target", measured on NSH 0.10.1). */
export const registryCount = signal(0);

/** Re-reads the registry size (cheap: one native call). */
function refreshRegistryCount(): void {
  try {
    registryCount.set(VideoGrid.metrics().length);
  } catch {
    registryCount.set(-1);
  }
}

/** Samples the real render path: frames published and `time-pos` advanced
 * prove that video crossed libmpv → `gpuView`. */
export function sampleVideos(): void {
  let frames = 0;
  let timePos = 0;
  let errors: string[] = [];
  let loaded = 0;
  try {
    const metrics = VideoGrid.metrics();
    frames = metrics.reduce((total, source) => total + source.framesRendered, 0);
    timePos = metrics.reduce((total, source) => total + source.timePosMs, 0);
    loaded = metrics.filter((source) => source.loaded).length;
    errors = metrics.filter((source) => source.error !== "").map((source) => source.error);
  } catch (error) {
    errors = [`metrics-error:${String(error)}`];
  }
  videoStatus.set(
    `frames=${frames} pos=${timePos} errors=${errors.length} loaded=${loaded}` +
      (errors.length > 0 ? ` ${errors.join("; ")}` : ""),
  );
  refreshRegistryCount();
}

/** Whether the 500 ms render-path sampler is running (the tests pause it while
 * a native menu is driven: a re-render under an open NSMenu is what closes it
 * on the off-screen host, measured — see `docs/spike/p0.4-input-and-overlay.md`). */
export const samplingActive = signal(false);

/** The sampling timer (one per app): `startSampling`/`stopSampling` own it. */
let sampleTimer: ReturnType<typeof setInterval> | null = null;

export function stopSampling(): void {
  if (sampleTimer !== null) {
    clearInterval(sampleTimer);
    sampleTimer = null;
  }
  samplingActive.set(false);
}

export function startSampling(): void {
  stopSampling();
  sampleTimer = setInterval(sampleVideos, 500);
  samplingActive.set(true);
}

/** What `openSpikeSources` did: the source id per cell, the measured cost and
 * an error message (`""` on success). */
export interface OpenResult {
  ids: Record<string, string>;
  openMs: number;
  error: string;
}

/** Opens one silent source (`ao=null`) per cell id, in order, reusing the
 * clips round-robin. Requires the plan; a machine without libmpv or clips
 * reports why and opens nothing. */
export function openSpikeSources(cellIds: readonly string[]): OpenResult {
  const plan = ensureVideoPlan();
  if (plan.state !== "ready") return { ids: {}, openMs: 0, error: `unavailable:${plan.reason}` };
  const clips = planClips();
  const started = performance.now();
  const ids: Record<string, string> = {};
  try {
    cellIds.forEach((id, index) => {
      ids[id] = VideoGrid.openSource(clips[index % clips.length], true);
    });
  } catch (error) {
    const openMs = Math.round(performance.now() - started);
    timings.set({ ...timings(), openMs });
    return { ids, openMs, error: `open-error:${String(error)}` };
  }
  const openMs = Math.round(performance.now() - started);
  timings.set({ ...timings(), openMs });
  refreshRegistryCount();
  return { ids, openMs, error: "" };
}

/** What `closeAllSpikeVideos` did: the sources still registered afterwards
 * (`0` is what the tests assert), the measured cost and an error message. */
export interface CloseResult {
  remaining: number;
  closeMs: number;
  error: string;
}

/** Stops sampling and closes every source through the native module — no UI
 * button, no menu, no dialog, nothing a modal can cover (review H2). */
export function closeAllSpikeVideos(): CloseResult {
  stopSampling();
  const started = performance.now();
  let error = "";
  try {
    VideoGrid.closeAll();
  } catch (failure) {
    error = String(failure);
  }
  const closeMs = Math.round(performance.now() - started);
  let remaining = -1;
  try {
    remaining = VideoGrid.metrics().length;
    registryCount.set(remaining);
  } catch (failure) {
    error = error === "" ? `metrics-error:${String(failure)}` : `${error}; metrics-error:${String(failure)}`;
  }
  timings.set({ ...timings(), closeMs });
  return { remaining, closeMs, error };
}
