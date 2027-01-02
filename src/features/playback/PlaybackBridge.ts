// The playback canvas's port (`src/features/playback/`, issue #79).
//
// One interface, two implementations:
//
// - `RustPlaybackBridge` — the real thing: `player-core`'s `VideoGrid`, whose
//   sources a `gpuView("nativeplayer/video")` draws. Every method is a thin,
//   non-blocking call into the module (the Rust side sends `command_async`
//   only, and reads cached atomics for status).
// - `InMemoryPlaybackBridge` — a pure TypeScript simulation for pure-headless
//   tests and for a launch that asked for no native playback at all. It never
//   imports `player-core` and never reads a file.
//
// Everything outside this folder talks to `PlaybackBridge`, so a test host
// swaps the implementation without a native module in sight.

/** One source's status, exactly as the Rust `SourceStatus` reports it. */
export interface SourceStatusWire {
  /** The source id a cell's `gpuView` binds with. */
  id: string;
  /** The file being played. */
  path: string;
  /** The video's own width in pixels, `0` before the file loaded. */
  sourceWidth: number;
  /** The video's own height in pixels. */
  sourceHeight: number;
  /** mpv's `time-pos` in milliseconds. */
  timePosMs: number;
  /** The file's duration in milliseconds, `0` until mpv reports one. */
  durationMs: number;
  /** Whether the source is paused. */
  paused: boolean;
  /** Whether the source is muted. */
  muted: boolean;
  /** mpv's `volume` in percent. */
  volumePercent: number;
  /** mpv's `speed`. */
  rate: number;
  /** Whether the file has loaded. */
  loaded: boolean;
  /** Whether playback reached the end of the file. */
  eof: boolean;
  /** Frames the render worker rendered and published. */
  framesRendered: number;
  /** Selected audio track id (`null` when disabled or unknown). */
  audioTrack?: number | null;
  /** Selected subtitle track id (`null` when disabled or unknown). */
  subtitleTrack?: number | null;
  /** Active hardware decoder (`hwdec-current`), empty if unknown. */
  hwdecCurrent?: string;
  /** The first structured error, empty when healthy. */
  error: string;
}

/** The options one source opens with. */
export interface PlaybackOpenOptions {
  /** `ao=null` + `mute=yes`: required for every automated run. */
  silent?: boolean;
  /** `hwdec`: the decode policy (`no` for the software baseline). */
  hwdec?: string;
  /** `hwdec-extra-frames`: the decoder's lookahead pool. */
  hwdecExtraFrames?: string;
  /** `loop-file`: `inf`/`no`/`force`/`yes` or a repeat count. */
  loopFile?: string;
  /** The initial volume in percent. */
  volumePercent?: number;
  /** The initial mute flag. */
  muted?: boolean;
  /** `volume-max`: the cap the volume may reach. */
  volumeMaxPercent?: number;
}

/** The one capability question the canvas has to ask a bridge. */
export interface PlaybackBridge {
  /**
   * Whether a `gpuView("nativeplayer/video")` may be mounted for a cell.
   *
   * `true` only for the real bridge: a pure-headless run renders a plain
   * surface instead, so no native view is created at all.
   */
  readonly nativeViews: boolean;

  /** The generated local test clips (`testdata/clip-*.mp4`), sorted; `[]` when
   * none were generated or the bridge is the in-memory one. */
  testMedia(): string[];

  /** Open a local file; returns its source id. Throws when it cannot. */
  openSource(path: string, options: PlaybackOpenOptions): string;
  /** Close one source; `false` when it was not open. */
  closeSource(id: string): boolean;
  /** Close every source this bridge owns. */
  closeAll(): void;
  /** Every open source's status, in open order. Never blocks. */
  statuses(): SourceStatusWire[];

  play(id: string): void;
  pause(id: string): void;
  togglePause(id: string): void;
  /** Stop, keeping the file loaded. */
  stop(id: string): void;
  seekAbsolute(id: string, positionMs: number, exact: boolean): void;
  seekRelative(id: string, deltaMs: number, exact: boolean): void;
  setVolumePercent(id: string, percent: number): void;
  setMuted(id: string, muted: boolean): void;
  toggleMute(id: string): void;
  setRate(id: string, rate: number): void;
  /**
   * Store the A-B loop range, in milliseconds (`null` on either side clears
   * it). The jump is an exact seek from the source's own Rust worker —
   * libmpv's `ab-loop-*` is never set and no JS timer drives it (ADR `0002`).
   */
  setLoopRange(id: string, startMs: number | null, endMs: number | null): void;
  clearLoop(id: string): void;
  setEndAction(id: string, action: string): void;
  selectTrack(id: string, kind: "audio" | "subtitle", trackId: number | null): void;

  /** Write one picture property from the Rust allowlist. */
  setProperty(id: string, name: string, value: string): void;
  /** Run the one allowed command (`["sub-add", path]`). */
  command(id: string, argsJson: string): void;
}

/** Any URI scheme prefix (`https://`, `rtmp://`, `file://`, …). */
const SCHEME = /^([a-zA-Z][a-zA-Z0-9+.-]*):\/\//;

/**
 * Whether a URI is playable local media: either a plain filesystem path or a
 * `file://` URL. Every other scheme (streaming, network, `data:`) is refused —
 * SPEC §10.5 keeps streaming out of this app's scope, so a URL never reaches
 * libmpv.
 */
export function isLocalPlaybackPath(uri: string): boolean {
  const text = uri.trim();
  if (text === "") return false;
  const scheme = SCHEME.exec(text);
  return scheme === null || scheme[1].toLowerCase() === "file";
}

/**
 * The filesystem path a URI names, or `null` for a non-local one.
 *
 * `file:///tmp/a%20b.mp4` becomes `/tmp/a b.mp4`; a plain path is returned
 * trimmed and unchanged. libmpv is handed a path, never a URL.
 */
export function toLocalPath(uri: string): string | null {
  const text = uri.trim();
  if (!isLocalPlaybackPath(text)) return null;
  const scheme = SCHEME.exec(text);
  if (scheme === null) return text;
  let rest = text.slice(scheme[0].length);
  try {
    rest = decodeURIComponent(rest);
  } catch {
    // A malformed escape is kept as it came: the file check will refuse it.
  }
  if (/^\/[A-Za-z]:\//.test(rest)) return rest.slice(1);
  if (rest.startsWith("/")) return rest;
  // `file://host/path` is not local playback either.
  return rest.length > 0 && !rest.includes("/") ? rest : `/${rest}`;
}

/** A cell's title from its URI: the last path component, decoded. */
export function titleFromUri(uri: string): string {
  const path = toLocalPath(uri) ?? uri;
  const parts = path.split(/[\\/]/);
  const name = parts[parts.length - 1] ?? path;
  return name === "" ? path : name;
}

/** A finite number, or `null` (external `.gpls` fields are untrusted). */
export function finiteNumber(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

/** A finite number clamped to `min..max`, or `null`. */
export function clampedNumber(value: unknown, min: number, max: number): number | null {
  const number = finiteNumber(value);
  return number === null ? null : Math.min(Math.max(number, min), max);
}

/** One status, copied so a caller can never mutate a bridge's own record. */
export function copyStatus(status: SourceStatusWire): SourceStatusWire {
  return { ...status };
}

/** The two statuses' comparable fields, so a poll can skip an unchanged cell. */
export function sameStatus(left: SourceStatusWire, right: SourceStatusWire): boolean {
  return (
    left.id === right.id &&
    left.loaded === right.loaded &&
    left.eof === right.eof &&
    left.paused === right.paused &&
    left.muted === right.muted &&
    left.timePosMs === right.timePosMs &&
    left.durationMs === right.durationMs &&
    left.volumePercent === right.volumePercent &&
    left.rate === right.rate &&
    left.sourceWidth === right.sourceWidth &&
    left.sourceHeight === right.sourceHeight &&
    left.framesRendered === right.framesRendered &&
    left.audioTrack === right.audioTrack &&
    left.subtitleTrack === right.subtitleTrack &&
    left.hwdecCurrent === right.hwdecCurrent &&
    left.error === right.error
  );
}
