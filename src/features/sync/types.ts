// The sync feature's types and its pure formatting (P2.4, issue #19).
//
// These mirror `player-core`'s `Sync` bridge exactly (`ext/player-core/src/sync/
// model.rs`): the JSON field names are the Rust serde names, so the bridge's
// parser and the controller see one vocabulary.
//
// `offsetText` and `formatSeekStep` are ports of upstream's own formatting
// (`gridplayer/utils/time_txt.py:149-159`, `utils/step_sizes.py:34-62`); they
// are here so a headless test can prove the exact strings the dialog shows
// without the native module, and the bridge is the authority in production
// (`Sync.offsetText`).

/** How seeks are synced: the `.gpls` values, verbatim. */
export type SeekSyncModeName = "disabled" | "percent" | "timecode";

/** The three seek steps, in seconds (the `.gpls` fields). */
export interface SeekSteps {
  /** `playlist/seek_step_short`, default 5 s. */
  shortS: number;
  /** `playlist/seek_step_medium`, default 15 s. */
  mediumS: number;
  /** `playlist/seek_step_long`, default 30 s. */
  longS: number;
}

/** A seek step's slot. */
export type SeekSlotName = "short" | "medium" | "long";

/** The synchronization settings a playlist carries. */
export interface SyncConfig {
  seekSyncMode: SeekSyncModeName;
  viewSync: boolean;
  pauseSync: boolean;
  rateSync: boolean;
  seekSteps: SeekSteps;
}

/** The picture fields upstream syncs (`video_parameters.py:309`). */
export interface ViewPatch {
  zoom?: number | null;
  anchor?: string | null;
  x?: number | null;
  y?: number | null;
  shift?: string | null;
  zoomAt?: boolean | null;
}

/** The hold a cell is in, if any. */
export type SyncHoldName = "WAITING" | "ENDED";

/** One cell of the coordinator's state. */
export interface SyncCellState {
  cell: string;
  sessionId: string;
  syncOffsetMs: number;
  offsetTxt: string;
  hold: SyncHoldName | null;
  isHeld: boolean;
  isPausedAfter: boolean;
  isPaused: boolean;
  isInitialized: boolean;
  durationMs: number;
  positionMs: number;
  rate: number;
}

/** The coordinator's whole state. */
export interface SyncState {
  config: SyncConfig;
  lastToken: number;
  cells: SyncCellState[];
  hasOffsets: boolean;
  isLinedUpOnPlay: boolean;
}

/** A cell the shell registers. */
export interface CellDescriptor {
  cell: string;
  sessionId?: string | null;
  durationMs: number;
  positionMs: number;
  isPaused: boolean;
  rate: number;
  syncOffsetMs: number;
  isInitialized: boolean;
  isSeekable: boolean;
  isLive: boolean;
  isHidden: boolean;
  /** Whether it is a still picture (`is_still`, `video_block.py:467-471`). */
  isStill?: boolean;
  /**
   * Whether Play/Pause may change it (upstream `is_pausable`,
   * `video_block.py:1563-1570`): a still that stays, not yet paused, is not.
   */
  isPausable?: boolean;
  /**
   * Whether it has video tracks (`bool(video_tracks)`, `video_block.py:1095`):
   * an audio-only cell's frame step pauses nobody. Defaults to `true`.
   */
  hasVideo?: boolean;
  msPerFrame: number;
  uri: string;
  loopStartMs?: number | null;
  loopEndMs?: number | null;
}

/** One engine report. */
export interface CellObservation {
  cell: string;
  positionMs: number;
  durationMs?: number | null;
  isPaused?: boolean | null;
  rate?: number | null;
  isInitialized?: boolean | null;
  isSeekable?: boolean | null;
  isLive?: boolean | null;
  msPerFrame?: number | null;
}

/** A command the shell applies to a session. */
export type SyncCommand =
  | { kind: "play"; cell: string }
  | { kind: "pause"; cell: string }
  | { kind: "setRate"; cell: string; rate: number }
  | { kind: "seek"; cell: string; positionMs: number }
  | { kind: "seekPercent"; cell: string; fraction: number }
  | { kind: "view"; cell: string; patch: ViewPatch };

/** A note for a cell's status line or its offset tag. */
export type SyncNote =
  | { kind: "info"; cell: string; text: string }
  | { kind: "offsetNote"; cell: string; text: string };

/** What an action made. */
export interface SyncOutcome {
  commands: SyncCommand[];
  playlistWrites: [string, unknown][];
  notes: SyncNote[];
  token: number | null;
  /**
   * The cell the viewer acted on, when the action named one: its own command is
   * the viewer's (`CommandOrigin::Direct`), never the broadcast's.
   */
  source?: string | null;
  suppressed: boolean;
}

/** What the viewer (or the shell on their behalf) asked for. */
export type SyncAction =
  | { kind: "userPause"; cell: string; paused: boolean }
  | { kind: "userSeek"; cell: string; positionMs: number }
  | { kind: "userScrub"; cell: string; positionMs: number }
  | { kind: "userSeekPercent"; cell: string; fraction: number }
  | { kind: "userSeekStep"; cell: string; slot: SeekSlotName; direction: number }
  | { kind: "userRate"; cell: string; rate: number }
  | { kind: "userView"; cell: string; patch: ViewPatch }
  | { kind: "userViewOnce"; cell: string; patch: ViewPatch }
  // "Seek Others (Percent)" (`params/actions.py:1479`): every cell, the leader
  // included, at the same share of its own duration. `fraction` absent/null
  // means the cell's own share (`self.position`).
  | { kind: "userSeekOthersPercent"; cell: string; fraction?: number | null }
  // "Seek Others (Timecode)" (`params/actions.py:1486`): the others to this
  // cell's moment, each by its offset where seeks go by the time, raw where they
  // do not. The leader is not moved. `positionMs` absent/null means the cell's
  // own moment.
  | { kind: "userSeekOthersTimecode"; cell: string; positionMs?: number | null }
  | { kind: "setSeekSyncMode"; mode: SeekSyncModeName }
  | { kind: "setPauseSync"; enabled: boolean }
  | { kind: "setRateSync"; enabled: boolean }
  | { kind: "setViewSync"; enabled: boolean }
  | { kind: "setSeekSteps"; steps: SeekSteps }
  | { kind: "setOffset"; cell: string; offsetMs: number }
  | { kind: "shiftOffset"; cell: string; stepMs: number }
  | { kind: "shiftOffsetFrames"; cell: string; frames: number }
  | { kind: "resetOffset"; cell: string }
  | { kind: "resetAllOffsets" }
  | { kind: "lineUpHere" }
  | { kind: "frameStep"; cell: string }
  | {
      kind: "fileChanged";
      cell: string;
      uri: string;
      sameFile: boolean;
      durationMs?: number | null;
      rate?: number | null;
      syncOffsetMs?: number | null;
    }
  | { kind: "applyLoadedPlaylist"; config: SyncConfig; offsetsMs: [string, number][] };

/** The three steps' defaults (`settings.py:221-223`). */
export const DEFAULT_SEEK_STEPS: SeekSteps = {
  shortS: 5,
  mediumS: 15,
  longS: 30,
};

/** The default configuration: every sync off. */
export const DEFAULT_SYNC_CONFIG: SyncConfig = {
  seekSyncMode: "disabled",
  viewSync: false,
  pauseSync: false,
  rateSync: false,
  seekSteps: DEFAULT_SEEK_STEPS,
};

/** Every mode, in upstream's declaration order. */
export const SEEK_SYNC_MODES: SeekSyncModeName[] = ["disabled", "percent", "timecode"];

/** The largest offset, in milliseconds (`MAX_OFFSET_MS`). */
export const MAX_OFFSET_MS = 86_399_999;

/**
 * An offset as the cell's bar writes it: `0:00`, `+0:03`, `-1:00`,
 * `+0:00.100` — signed, milliseconds only where there are some (upstream
 * `offset_txt`, `utils/time_txt.py:149-159`).
 */
export function offsetText(offsetMs: number): string {
  if (!Number.isFinite(offsetMs)) return "0:00";
  const whole = Math.round(offsetMs);
  if (whole === 0) return "0:00";

  const sign = whole > 0 ? "+" : "-";
  const absolute = Math.abs(whole);
  return sign + timestampText(absolute, absolute % 1000 !== 0);
}

/** Upstream `timestamp_txt` with no length: `m:ss` or `h:mm:ss`, precise. */
function timestampText(timeMs: number, isPrecise: boolean): string {
  const totalSeconds = Math.floor(timeMs / 1000);
  const hours = Math.floor(totalSeconds / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const seconds = totalSeconds % 60;
  const clock =
    hours > 0
      ? `${hours}:${String(minutes).padStart(2, "0")}:${String(seconds).padStart(2, "0")}`
      : `${minutes}:${String(seconds).padStart(2, "0")}`;
  return isPrecise ? `${clock}.${String(timeMs % 1000).padStart(3, "0")}` : clock;
}

/**
 * A moment as a status line writes it: `0:02`, `1:02`, `1:02:03`, `1d 02:03:04`
 * — Rust `get_time_txt` (`control.rs`, upstream `utils/time_txt.py:8-30`), the
 * formatting authority, byte for byte.
 */
export function timeText(ms: number): string {
  const totalSeconds = Math.max(0, Math.floor(Math.round(ms) / 1000));
  const days = Math.floor(totalSeconds / 86_400);
  const rest = totalSeconds % 86_400;
  const hours = Math.floor(rest / 3600);
  const minutes = Math.floor((rest % 3600) / 60);
  const seconds = rest % 60;
  const clock =
    hours > 0
      ? `${String(hours).padStart(2, "0")}:${String(minutes).padStart(2, "0")}:${String(seconds).padStart(2, "0")}`
      : minutes > 0
        ? `${String(minutes).padStart(2, "0")}:${String(seconds).padStart(2, "0")}`
        : `0:${String(seconds).padStart(2, "0")}`;
  return days > 0 ? `${days}d ${clock}` : clock;
}

/**
 * A moment to the millisecond: `0:07.020`. The Sync Offset dialog's frame
 * comparison uses this, because two frames of a 50 fps film are 20 ms apart
 * and whole seconds cannot show the alignment.
 */
export function timeTextPrecise(ms: number): string {
  const whole = Math.max(0, Math.round(ms));
  const totalSeconds = Math.floor(whole / 1000);
  const hours = Math.floor(totalSeconds / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const seconds = totalSeconds % 60;
  const clock =
    hours > 0
      ? `${hours}:${String(minutes).padStart(2, "0")}:${String(seconds).padStart(2, "0")}`
      : `${minutes}:${String(seconds).padStart(2, "0")}`;
  return `${clock}.${String(whole % 1000).padStart(3, "0")}`;
}

/**
 * A seek step as the menu names it: `5s`, `1.5s`, `1m 30s`, `1h`, and
 * `250ms` below a second (`step_sizes.py:46-62`).
 */
export function formatSeekStep(stepMs: number): string {
  if (stepMs > 0 && stepMs < 1000) return `${stepMs}ms`;

  let rest = stepMs;
  const hours = Math.floor(rest / (3600 * 1000));
  rest %= 3600 * 1000;
  const minutes = Math.floor(rest / (60 * 1000));
  rest %= 60 * 1000;
  const seconds = Math.floor(rest / 1000);
  const millis = rest % 1000;

  const parts: string[] = [];
  if (hours) parts.push(`${hours}h`);
  if (minutes) parts.push(`${minutes}m`);
  if (seconds || millis || parts.length === 0) {
    const secondsText = `${seconds}.${String(millis).padStart(3, "0")}`
      .replace(/0+$/, "")
      .replace(/\.$/, "");
    parts.push(`${secondsText}s`);
  }
  return parts.join(" ");
}

/** Seconds to milliseconds, half to even (`step_sizes.py:40`). */
export function seekStepMs(seconds: number): number {
  const value = seconds * 1000;
  if (!Number.isFinite(value)) return 0;
  // `Math.round` is half up; Python's is half to even. The two differ only on
  // an exact .5, which a settings value in seconds can produce.
  const floor = Math.floor(value);
  const diff = value - floor;
  if (diff > 0.5) return floor + 1;
  if (diff < 0.5) return floor;
  return floor % 2 === 0 ? floor : floor + 1;
}

/** One step's distance from a configuration. */
export function stepMsFor(config: SyncConfig, slot: SeekSlotName): number {
  const seconds =
    slot === "short"
      ? config.seekSteps.shortS
      : slot === "medium"
        ? config.seekSteps.mediumS
        : config.seekSteps.longS;
  return seekStepMs(seconds);
}

/** Clamp an offset the way `set_offset` does. */
export function clampOffset(offsetMs: number): number {
  if (!Number.isFinite(offsetMs)) return 0;
  return Math.min(MAX_OFFSET_MS, Math.max(-MAX_OFFSET_MS, Math.round(offsetMs)));
}

/** The cell's shared moment: its time less its offset. */
export function sharedTimeOf(cell: SyncCellState): number {
  return cell.positionMs - cell.syncOffsetMs;
}
