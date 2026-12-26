// The in-memory media session port: a fake `MediaSessionPort` for the preview
// and for every test (issue #22).
//
// It models what the **shell** needs from the port, not the Now Playing rules
// themselves (those are Rust's, and `cargo test` covers them exhaustively):
// handles are independent, a destroyed handle is gone, and the effects a call
// produces come from a script the test sets. Every call is recorded, so a test
// can assert the exact sequence and the leak count.
//
// Test support only: the app never imports this module.

import {
  MEDIA_KEYS,
  type MediaKey,
  type MediaSessionCommandResult,
  type MediaSessionCreateConfig,
  type MediaSessionCreated,
  type MediaSessionEffect,
  type MediaSessionPollResult,
  type MediaSessionPort,
  type MediaSessionResult,
  type MediaSessionSnapshot,
} from "./types";

/** One recorded call, with its arguments. */
export interface RecordedCall {
  /** The port method. */
  method: string;
  /** The handle it was for, when it had one. */
  handle?: string;
  /** Its other arguments, as given. */
  args?: readonly unknown[];
}

/** An idle snapshot: no session, nothing shown. */
export function idleSnapshot(): MediaSessionSnapshot {
  return {
    sessionActive: false,
    timerActive: false,
    timerIntervalMs: 1000,
    enabledKeys: [],
    nowPlayingInfo: null,
    playbackState: null,
    targets: 0,
    unusedCommandsEnabled: 0,
    mediaState: null,
    config: {
      positionScrubbingEnabled: true,
      includeProgressMetadata: true,
    },
  };
}

/** A snapshot of an active session showing `title`, with all six keys. */
export function activeSnapshot(title: string): MediaSessionSnapshot {
  return {
    ...idleSnapshot(),
    sessionActive: true,
    timerActive: true,
    enabledKeys: [...MEDIA_KEYS],
    nowPlayingInfo: {
      title,
      mediaType: 2,
      durationSeconds: 60,
      elapsedSeconds: 1,
      playbackRate: 1,
    },
    playbackState: 1,
    targets: 6,
    mediaState: { status: "PLAYING", title, keys: [...MEDIA_KEYS] },
  };
}

/** The fake port's own state, for a test to drive and to read. */
export interface MemoryMediaSessionPort extends MediaSessionPort {
  /** Every call, in order. */
  calls: RecordedCall[];
  /** The snapshot the next call answers (a test sets it with `setSnapshot`). */
  state: MediaSessionSnapshot;
  /** The effects the next push answers with (the test sets them). */
  nextEffects: MediaSessionEffect[];
  /** The statuses the next `poll` answers with. */
  nextStatuses: number[];
  /** The status the next `handleCommand` answers with. */
  nextStatus: number;
  /** Overwrite the answered snapshot (kept after the call). */
  setSnapshot(snapshot: MediaSessionSnapshot): void;
  /** The open handles, in creation order. */
  handles(): string[];
  /** The last context a handle was given. */
  contextOf(handle: string): Record<string, unknown> | undefined;
  /** The last enabled value a handle was given. */
  enabledOf(handle: string): boolean | undefined;
}

/** Create an empty fake port (`idleSnapshot` until a test sets one). */
export function createMemoryMediaSessionPort(
  initial: MediaSessionSnapshot = activeSnapshot("Stage Clip"),
): MemoryMediaSessionPort {
  const calls: RecordedCall[] = [];
  const open = new Map<
    string,
    { enabled: boolean; context: Record<string, unknown> }
  >();
  let nextHandle = 1;

  const port: MemoryMediaSessionPort = {
    calls,
    state: initial,
    nextEffects: [],
    nextStatuses: [],
    nextStatus: 0,

    setSnapshot(snapshot) {
      port.state = snapshot;
    },

    handles() {
      return [...open.keys()];
    },

    contextOf(handle) {
      return open.get(handle)?.context;
    },

    enabledOf(handle) {
      return open.get(handle)?.enabled;
    },

    create(config: MediaSessionCreateConfig): MediaSessionCreated {
      calls.push({ method: "create", args: [config] });
      const handle = `memory-media-session-${nextHandle}`;
      nextHandle += 1;
      open.set(handle, {
        enabled: config.mediaKeysBackground ?? true,
        context: (config.context ?? {}) as Record<string, unknown>,
      });
      return { handle, snapshot: port.state, effects: [...port.nextEffects] };
    },

    createNative(config: MediaSessionCreateConfig): MediaSessionCreated {
      // The same in-memory session, recorded under the constructor the shell
      // actually asked for (the real one would bind the Now Playing center).
      const created = port.create(config);
      calls[calls.length - 1] = { method: "createNative", args: [config] };
      return created;
    },

    setContext(handle, context) {
      calls.push({ method: "setContext", handle, args: [context] });
      const entry = open.get(handle);
      if (entry === undefined) {
        throw new Error(`no media session handle ${handle}`);
      }
      entry.context = context as Record<string, unknown>;
      return port.state;
    },

    refresh(handle): MediaSessionResult {
      calls.push({ method: "refresh", handle });
      if (!open.has(handle)) {
        throw new Error(`no media session handle ${handle}`);
      }
      return { snapshot: port.state, effects: [...port.nextEffects] };
    },

    setEnabled(handle, enabled): MediaSessionResult {
      calls.push({ method: "setEnabled", handle, args: [enabled] });
      const entry = open.get(handle);
      if (entry === undefined) {
        throw new Error(`no media session handle ${handle}`);
      }
      entry.enabled = enabled;
      port.state = enabled
        ? { ...port.state, sessionActive: true, timerActive: true, targets: 6 }
        : {
            ...port.state,
            sessionActive: false,
            timerActive: false,
            targets: 0,
            enabledKeys: [],
            nowPlayingInfo: null,
            playbackState: null,
            mediaState: null,
          };
      return { snapshot: port.state, effects: [...port.nextEffects] };
    },

    handleCommand(handle, command, positionTimeSeconds): MediaSessionCommandResult {
      calls.push({ method: "handleCommand", handle, args: [command, positionTimeSeconds] });
      if (!open.has(handle)) {
        throw new Error(`no media session handle ${handle}`);
      }
      return {
        snapshot: port.state,
        effects: [...port.nextEffects],
        status: port.nextStatus,
      };
    },

    poll(handle): MediaSessionPollResult {
      calls.push({ method: "poll", handle });
      if (!open.has(handle)) {
        throw new Error(`no media session handle ${handle}`);
      }
      return {
        snapshot: port.state,
        effects: [...port.nextEffects],
        statuses: [...port.nextStatuses],
      };
    },

    raiseWindow(handle): MediaSessionResult {
      calls.push({ method: "raiseWindow", handle });
      if (!open.has(handle)) {
        throw new Error(`no media session handle ${handle}`);
      }
      return { snapshot: port.state, effects: [...port.nextEffects] };
    },

    snapshot(handle) {
      calls.push({ method: "snapshot", handle });
      if (!open.has(handle)) {
        throw new Error(`no media session handle ${handle}`);
      }
      return port.state;
    },

    destroy(handle) {
      calls.push({ method: "destroy", handle });
      return open.delete(handle);
    },

    count() {
      return open.size;
    },
  };

  return port;
}

/** A media-key list for assertions, sorted the way the snapshot sorts. */
export function sortedKeys(keys: readonly MediaKey[]): MediaKey[] {
  return [...keys].sort();
}
