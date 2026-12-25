// The playback engine's TSX store (P1.1, issue #7): the **only** place the
// app talks to `player-core`'s `PlayerEngine`.
//
// Two rules from SPEC §5.3 and `mixed.md` shape this module:
//
// 1. Accessors are fetched **once**. `PlayerEngine.roster()` and
//    `.progress()` each create a Rust effect that lives until TSX releases
//    the accessor, so calling them from a component body would leak one
//    effect per render. `engineAccessors()` memoises the promise; every
//    caller shares the same two accessors for the app's life (and across a
//    TSX hot update the Rust state and the sessions survive).
//
// 2. TSX never writes Rust-owned state. Playback, position, volume, rate,
//    tracks and the roster all belong to the engine; this store only sends
//    typed commands and reads the two accessors in JSX bindings.
//
// The engine publishes asynchronously (≤ 5 Hz per playing session): the
// accessors change one JS turn after Rust wrote them, so a binding reading
// `roster().sessions` re-runs by itself — no polling in TSX.
import { type Accessor } from "nsh";
import {
  type EngineRosterView,
  PlayerEngine,
  type SessionProgressView,
  type SessionSummary,
} from "player-core";

/** The two read-only views of the engine, acquired once for the app. */
export interface EngineAccessors {
  /** The sessions: id, file, status, transport state, volume, rate, tracks. */
  readonly roster: Accessor<EngineRosterView>;
  /** Only the throttled positions, so one playing cell does not re-render the rest. */
  readonly progress: Accessor<SessionProgressView[]>;
}

let cached: Promise<EngineAccessors> | undefined;

/**
 * The engine's two accessors, fetched once.
 *
 * Call it at module scope or in a one-time init task — never inside a
 * component body: every call to `PlayerEngine.roster()` makes a Rust effect.
 */
export function engineAccessors(): Promise<EngineAccessors> {
  cached ??= (async () => {
    const roster = await PlayerEngine.roster();
    const progress = await PlayerEngine.progress();
    return { roster, progress };
  })();
  return cached;
}

/**
 * One session's summary from the roster, or `undefined` once it closed.
 *
 * A cell looks itself up by the id it was given when it was added; the roster
 * is the single source of truth for whether that session still exists.
 */
export function findSession(
  roster: EngineRosterView,
  id: string,
): SessionSummary | undefined {
  return roster.sessions.find((session) => session.id === id);
}

/**
 * One session's position from the progress channel, or `undefined` before the
 * first publish of a brand-new session.
 */
export function findProgress(
  progress: readonly SessionProgressView[],
  id: string,
): SessionProgressView | undefined {
  return progress.find((entry) => entry.id === id);
}

/**
 * Every engine command the UI may call, typed and in one place.
 *
 * Rust validates too (and throws a friendly `Error`): a cap that is not
 * 100/150/200, an unknown end action and a closed session are all refused
 * there, never silently ignored here.
 */
export const engineCommands = {
  /** Open `uri` (a local path) and start playing; resolves with the new id. */
  createSession(uri: string, optionsJson?: string): string {
    return PlayerEngine.createSession(uri, optionsJson ?? null);
  },
  /** Open `uri` paused: the first frame decodes, nothing plays. */
  createSessionPaused(uri: string, optionsJson?: string): string {
    return PlayerEngine.createSessionPaused(uri, optionsJson ?? null);
  },
  /** Close one session; the cell's id is no longer in the roster afterwards. */
  closeSession(id: string): void {
    PlayerEngine.closeSession(id);
  },
  /** Close every session. */
  closeAll(): void {
    PlayerEngine.closeAll();
  },
  play(id: string): void {
    PlayerEngine.play(id);
  },
  pause(id: string): void {
    PlayerEngine.pause(id);
  },
  togglePause(id: string): void {
    PlayerEngine.togglePause(id);
  },
  stop(id: string): void {
    PlayerEngine.stop(id);
  },
  seekAbsolute(id: string, positionMs: number, exact = true): void {
    PlayerEngine.seekAbsolute(id, Math.max(0, Math.round(positionMs)), exact);
  },
  seekRelative(id: string, deltaMs: number, exact = false): void {
    PlayerEngine.seekRelative(id, Math.round(deltaMs), exact);
  },
  reload(id: string): void {
    PlayerEngine.reload(id);
  },
  setVolumePercent(id: string, percent: number): void {
    PlayerEngine.setVolumePercent(id, percent);
  },
  setVolumeMultiplier(id: string, multiplier: number): void {
    PlayerEngine.setVolumeMultiplier(id, multiplier);
  },
  setVolumeMax(id: string, percent: number): void {
    PlayerEngine.setVolumeMax(id, percent);
  },
  setMuted(id: string, muted: boolean): void {
    PlayerEngine.setMuted(id, muted);
  },
  toggleMute(id: string): void {
    PlayerEngine.toggleMute(id);
  },
  setRate(id: string, rate: number): void {
    PlayerEngine.setRate(id, rate);
  },
  setLoopRange(id: string, startMs: number | null, endMs: number | null): void {
    PlayerEngine.setLoopRange(id, startMs, endMs);
  },
  clearLoop(id: string): void {
    PlayerEngine.clearLoop(id);
  },
  setEndAction(id: string, action: string): void {
    PlayerEngine.setEndAction(id, action);
  },
  selectTrack(id: string, kind: "audio" | "subtitle", trackId: number | null): void {
    PlayerEngine.selectTrack(id, kind, trackId);
  },
  /** The quit hook: returns at once (NSH's quit budget is 200 ms). */
  shutdown(): void {
    PlayerEngine.shutdownNonblocking();
  },
} as const;

let pumping = false;

/**
 * Keep the two accessors live: each `pump()` call awaits the engine's next
 * change and applies it to the signals (Rust side), then the TSX bindings
 * reading them re-run.
 *
 * One loop per app — the shell calls it once from its root. Returns a stop
 * function (a hot update or a test teardown uses it).
 */
export function startEnginePump(): () => void {
  if (pumping) {
    return () => {};
  }
  pumping = true;
  let running = true;
  void (async () => {
    while (running) {
      try {
        await PlayerEngine.pump();
      } catch (error) {
        // The engine went away (app teardown): stop instead of spinning.
        running = false;
        console.error("engine pump stopped:", error);
      }
    }
    pumping = false;
  })();
  return () => {
    running = false;
  };
}

/** Whether the pump loop is running (a test and the shell read it). */
export function isEnginePumpRunning(): boolean {
  return pumping;
}
