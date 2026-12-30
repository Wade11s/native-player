// The real playback bridge (issue #79): `player-core`'s `VideoGrid`, the pool
// whose sources a `gpuView("nativeplayer/video")` draws.
//
// Why `VideoGrid` and not `PlayerEngine`: the GPU renderer draws frames from
// `SourceRegistry` keyed by `sourceId`, and `PlayerEngine`'s sessions have
// their own event thread and no software render context (ADR `0030`).
//
// Every method is a single `player-core` call. The Rust side is what keeps the
// JS thread safe: transport goes through `command_async`, status reads cached
// atomics, and closing runs the SPEC §7.3 teardown off this thread.

import { VideoGrid } from "player-core";

import {
  type PlaybackBridge,
  type PlaybackOpenOptions,
  type SourceStatusWire,
  copyStatus,
  toLocalPath,
} from "./PlaybackBridge";

/** The appendicies' cap the shell opens a cell with (`video_defaults/volume_max`). */
const DEFAULT_VOLUME_MAX_PERCENT = 200;

/** The bridge over the real module. Nothing here loads libmpv at
 * construction: `VideoGrid` opens a handle only when a source is opened. */
export class RustPlaybackBridge implements PlaybackBridge {
  readonly nativeViews = true;

  testMedia(): string[] {
    return VideoGrid.testMedia();
  }

  openSource(path: string, options: PlaybackOpenOptions): string {
    const local = toLocalPath(path);
    if (local === null) {
      throw new Error("streaming URLs are not supported (local files only)");
    }
    return VideoGrid.openSourceWithOptions(local, serializeOptions(options));
  }

  closeSource(id: string): boolean {
    return VideoGrid.closeSource(id);
  }

  closeAll(): void {
    VideoGrid.closeAll();
  }

  statuses(): SourceStatusWire[] {
    return VideoGrid.statuses().map(toWire);
  }

  play(id: string): void {
    VideoGrid.play(id);
  }

  pause(id: string): void {
    VideoGrid.pause(id);
  }

  togglePause(id: string): void {
    VideoGrid.togglePause(id);
  }

  stop(id: string): void {
    VideoGrid.stopSource(id);
  }

  seekAbsolute(id: string, positionMs: number, exact: boolean): void {
    VideoGrid.seekAbsolute(id, Math.round(positionMs), exact);
  }

  seekRelative(id: string, deltaMs: number, exact: boolean): void {
    VideoGrid.seekRelative(id, Math.round(deltaMs), exact);
  }

  setVolumePercent(id: string, percent: number): void {
    VideoGrid.setVolumePercent(id, Math.round(percent));
  }

  setMuted(id: string, muted: boolean): void {
    VideoGrid.setMuted(id, muted);
  }

  toggleMute(id: string): void {
    VideoGrid.toggleMute(id);
  }

  setRate(id: string, rate: number): void {
    VideoGrid.setRate(id, rate);
  }

  setLoopRange(id: string, startMs: number | null, endMs: number | null): void {
    VideoGrid.setLoopRange(id, startMs, endMs);
  }

  clearLoop(id: string): void {
    VideoGrid.clearLoop(id);
  }

  setEndAction(id: string, action: string): void {
    // `loop-file` is the one end action a canvas source expresses as an mpv
    // property: `inf` repeats the file, `no` lets it stop at the end. The list
    // navigation actions (`next_file`, …) are not auto-run by the canvas yet
    // (ADR 0030 §7), so they all mean "do not loop".
    VideoGrid.setSourceProperty(id, "loop-file", action === "loop_file" ? "inf" : "no");
  }

  selectTrack(id: string, kind: "audio" | "subtitle", trackId: number | null): void {
    VideoGrid.selectTrack(id, kind, trackId);
  }

  setProperty(id: string, name: string, value: string): void {
    VideoGrid.setSourceProperty(id, name, value);
  }

  command(id: string, argsJson: string): void {
    VideoGrid.runSourceCommand(id, argsJson);
  }
}

/** The Rust `SourceStatus` as the wire shape the rest of the TSX uses. */
function toWire(status: {
  id: string;
  path: string;
  sourceWidth: number;
  sourceHeight: number;
  timePosMs: number;
  durationMs: number;
  paused: boolean;
  muted: boolean;
  volumePercent: number;
  rate: number;
  loaded: boolean;
  eof: boolean;
  framesRendered: number;
  audioTrack?: number | null;
  subtitleTrack?: number | null;
  hwdecCurrent?: string;
  error: string;
}): SourceStatusWire {
  return copyStatus({
    id: status.id,
    path: status.path,
    sourceWidth: status.sourceWidth,
    sourceHeight: status.sourceHeight,
    timePosMs: status.timePosMs,
    durationMs: status.durationMs,
    paused: status.paused,
    muted: status.muted,
    volumePercent: status.volumePercent,
    rate: status.rate,
    loaded: status.loaded,
    eof: status.eof,
    framesRendered: status.framesRendered,
    audioTrack: status.audioTrack ?? null,
    subtitleTrack: status.subtitleTrack ?? null,
    hwdecCurrent: status.hwdecCurrent ?? "",
    error: status.error,
  });
}

/** The option JSON the Rust parser reads, or `null` for the defaults. */
export function serializeOptions(options: PlaybackOpenOptions): string | null {
  const payload: Record<string, unknown> = {};
  if (options.silent !== undefined) payload.silent = options.silent;
  if (options.hwdec !== undefined) payload.hwdec = options.hwdec;
  if (options.hwdecExtraFrames !== undefined) payload.hwdecExtraFrames = options.hwdecExtraFrames;
  if (options.loopFile !== undefined) payload.loopFile = options.loopFile;
  if (options.volumePercent !== undefined) {
    payload.volumePercent = options.volumePercent;
  }
  if (options.muted !== undefined) payload.muted = options.muted;
  payload.volumeMaxPercent = options.volumeMaxPercent ?? DEFAULT_VOLUME_MAX_PERCENT;
  return JSON.stringify(payload);
}
