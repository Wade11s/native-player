// The in-memory playback bridge (issue #79): a pure TypeScript simulation of
// `VideoGrid`, for pure-headless tests and for a launch that asked for no
// native playback (`nativePlayback: false`).
//
// It is **not** a `memoryPorts`/`fakes` file in the test-double sense (ADR
// `0028` §2). It is a first-class second implementation of the `PlaybackBridge`
// port: it imports nothing from `player-core`, opens no handle, reads no file,
// and it never throws for a local path. That is what lets `createProductionShellDeps`
// satisfy a launch that must not create mpv sources at all, while
// `createMemoryShellDeps` gives the preview host the same object.
//
// Every call is recorded in `log` so a test can prove what the shell asked for
// (a transport command, a loop range, a close) without any native module.

import {
  type PlaybackBridge,
  type PlaybackOpenOptions,
  type SourceStatusWire,
  copyStatus,
  titleFromUri,
} from "./PlaybackBridge";

/** What an in-memory source simulates: a loaded 2 min 1080p clip at 1 s. */
const SIMULATED_DURATION_MS = 120_000;
const SIMULATED_WIDTH = 1920;
const SIMULATED_HEIGHT = 1080;

export interface InMemoryPlaybackBridgeOptions {
  /** The clips `testMedia()` answers (default: none). */
  testMedia?: string[];
}

/** A playback bridge that keeps everything in maps and arrays. */
export class InMemoryPlaybackBridge implements PlaybackBridge {
  readonly nativeViews = false;
  /** Every call the shell made, in order (`open:<id>:<path>`, `pause:<id>`, …). */
  readonly log: string[] = [];

  private readonly sources = new Map<string, SourceStatusWire>();
  private readonly clips: string[];
  private nextSource = 0;

  constructor(options: InMemoryPlaybackBridgeOptions = {}) {
    this.clips = [...(options.testMedia ?? [])];
  }

  testMedia(): string[] {
    return [...this.clips];
  }

  openSource(path: string, options: PlaybackOpenOptions): string {
    const id = `mem-src-${this.nextSource + 1}`;
    this.nextSource += 1;
    this.log.push(
      `open:${id}:${path}:silent=${String(options.silent === true)}:loopFile=${options.loopFile ?? "none"}`,
    );
    this.sources.set(id, {
      id,
      path,
      sourceWidth: SIMULATED_WIDTH,
      sourceHeight: SIMULATED_HEIGHT,
      timePosMs: 1_000,
      durationMs: SIMULATED_DURATION_MS,
      paused: false,
      muted: options.muted ?? false,
      volumePercent: Math.round(options.volumePercent ?? 100),
      rate: 1,
      loaded: true,
      eof: false,
      framesRendered: 100,
      audioTrack: null,
      subtitleTrack: null,
      hwdecCurrent: "",
      error: "",
    });
    return id;
  }

  closeSource(id: string): boolean {
    this.log.push(`close:${id}`);
    return this.sources.delete(id);
  }

  closeAll(): void {
    this.log.push("closeAll");
    this.sources.clear();
  }

  statuses(): SourceStatusWire[] {
    return [...this.sources.values()].map(copyStatus);
  }

  play(id: string): void {
    this.log.push(`play:${id}`);
    this.update(id, (source) => {
      source.paused = false;
    });
  }

  pause(id: string): void {
    this.log.push(`pause:${id}`);
    this.update(id, (source) => {
      source.paused = true;
    });
  }

  togglePause(id: string): void {
    this.log.push(`togglePause:${id}`);
    this.update(id, (source) => {
      source.paused = !source.paused;
    });
  }

  stop(id: string): void {
    this.log.push(`stop:${id}`);
    this.update(id, (source) => {
      source.paused = true;
      source.timePosMs = 0;
    });
  }

  seekAbsolute(id: string, positionMs: number, exact: boolean): void {
    this.log.push(`seekAbsolute:${id}:${Math.round(positionMs)}:${exact ? "exact" : "fast"}`);
    this.update(id, (source) => {
      source.timePosMs = clamp(0, source.durationMs, Math.round(positionMs));
    });
  }

  seekRelative(id: string, deltaMs: number, exact: boolean): void {
    this.log.push(`seekRelative:${id}:${Math.round(deltaMs)}:${exact ? "exact" : "fast"}`);
    this.update(id, (source) => {
      source.timePosMs = clamp(0, source.durationMs, Math.round(source.timePosMs + deltaMs));
    });
  }

  setVolumePercent(id: string, percent: number): void {
    this.log.push(`setVolumePercent:${id}:${Math.round(percent)}`);
    this.update(id, (source) => {
      source.volumePercent = clamp(0, 200, Math.round(percent));
    });
  }

  setMuted(id: string, muted: boolean): void {
    this.log.push(`setMuted:${id}:${String(muted)}`);
    this.update(id, (source) => {
      source.muted = muted;
    });
  }

  toggleMute(id: string): void {
    this.log.push(`toggleMute:${id}`);
    this.update(id, (source) => {
      source.muted = !source.muted;
    });
  }

  setRate(id: string, rate: number): void {
    this.log.push(`setRate:${id}:${rate}`);
    this.update(id, (source) => {
      source.rate = Math.min(Math.max(rate, 0.2), 12);
    });
  }

  setLoopRange(id: string, startMs: number | null, endMs: number | null): void {
    this.log.push(`setLoopRange:${id}:${startMs ?? "none"}:${endMs ?? "none"}`);
  }

  clearLoop(id: string): void {
    this.log.push(`clearLoop:${id}`);
  }

  setEndAction(id: string, action: string): void {
    this.log.push(`setEndAction:${id}:${action}`);
  }

  selectTrack(id: string, kind: "audio" | "subtitle", trackId: number | null): void {
    this.log.push(`selectTrack:${id}:${kind}:${trackId ?? "none"}`);
  }

  setProperty(id: string, name: string, value: string): void {
    this.log.push(`setProperty:${id}:${name}=${value}`);
  }

  command(id: string, argsJson: string): void {
    this.log.push(`command:${id}:${argsJson}`);
  }

  /** The source's title as the shell would show it (tests only). */
  titleOf(id: string): string | null {
    const source = this.sources.get(id);
    return source === undefined ? null : titleFromUri(source.path);
  }

  private update(id: string, change: (source: SourceStatusWire) => void): void {
    const source = this.sources.get(id);
    if (source === undefined) return;
    change(source);
  }
}

/** `next` clamped to `min..max` (the simulation mirrors mpv's own clamping). */
function clamp(min: number, max: number, next: number): number {
  return Math.min(Math.max(next, min), max);
}
