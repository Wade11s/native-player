// The Now Playing controller (P2.7, issue #22): the one TSX owner of the
// session's handle, its snapshot and the effects it asks the shell to run.
//
// Why a controller and not a component: the session outlives any screen (the
// media keys must work while the window is in the tray), and its handle must be
// destroyed exactly once. Both are process-lifetime concerns, so the shell
// creates one controller at app scope and disposes it on quit; a component only
// reads its signals.
//
// The rules it encodes, all of them from ADR 0018:
//
// - **The context is reported, not pushed.** `setContext` stores the cells and
//   the active cell; only `refresh` tells the system. A position report arriving
//   thirty times a second therefore costs a Rust call, not a Now Playing write.
// - **The 1 Hz pump is the shell's.** `snapshot().timerActive` gates a shell
//   timer that calls `refresh()` once a second; Rust dedupes equal states, so a
//   paused video writes nothing while a playing one advances its elapsed time.
// - **System work never touches the player.** The port answers with effects
//   (`triggerAction`, `seekAbsolute`, …) and the controller hands each to its
//   `applyEffect`, in order. A native callback is drained by `tick()`, which the
//   shell runs between engine frames — never inside an Objective-C block.
// - **A refusal never escapes an event handler.** Every port call is guarded;
//   a throw becomes `notice` (a Toast in the shell) and the last good snapshot
//   stays on screen.
// - **The toggle persists.** `setEnabled` writes through the port, which owns
//   this feature's own `<dataDir>/media-session.json` (not `settings.json`).
//
// No signal is created per render and no timer is created here: the components
// read `snapshot()` in JSX, so only their own binding re-runs.

import { type Accessor, signal } from "nsh";

import {
  REFRESH_MS,
  type MediaSessionCommandResult,
  type MediaSessionContextInput,
  type MediaSessionCreateConfig,
  type MediaSessionEffect,
  type MediaSessionPort,
  type MediaSessionResult,
  type MediaSessionSnapshot,
} from "./types";

/** What the shell must give a controller. */
export interface MediaSessionControllerDeps {
  /** The bridge port (Rust in production, in memory in tests). */
  port: MediaSessionPort;
  /** The session's configuration and initial context. */
  config?: MediaSessionCreateConfig;
  /**
   * Where the effects go: the shell maps `triggerAction` to
   * `dispatchAction(actionId, actionContext)`, `seekAbsolute` to
   * `engineCommands.seekAbsolute(cellId, positionMs)`, `forgetMinimizePause` to
   * `PlayerEngine.forgetMinimizePause()` and `activateWindow` to the window's
   * `show`/`activate`.
   */
  applyEffect?: (effect: MediaSessionEffect) => void;
  /** Create through the native constructor (production). Defaults to false. */
  native?: boolean;
}

/** The controller's surface for components, the shell and the tests. */
export interface MediaSessionController {
  /** The session's snapshot, `null` only if creation failed. */
  snapshot: Accessor<MediaSessionSnapshot | null>;
  /** Whether the user's setting is on (the toggle's value). */
  isEnabled: Accessor<boolean>;
  /** The last refused call's message, for a Toast; `null` when all is well. */
  notice: Accessor<string | null>;
  /** The handle, `null` after `dispose()` or a failed creation. */
  handle: () => string | null;
  /** Replace the player facts (cells, active cell, keymap, away state). */
  setContext: (context: MediaSessionContextInput) => void;
  /** Turn the session on or off, persisting the choice through the port. */
  setEnabled: (enabled: boolean) => void;
  /** Push the state if it changed; applies the effects it produced. */
  refresh: () => MediaSessionResult | null;
  /** Drain the system's pending commands; answers how many were handled. */
  tick: () => number;
  /** Handle one remote command (a key press or a scrubber move). */
  handleCommand: (command: string, positionTimeSeconds?: number | null) => number | null;
  /** Ask the window to come back. */
  raiseWindow: () => void;
  /** Clear the notice (a Toast was shown). */
  clearNotice: () => void;
  /** Release the handle exactly once. */
  dispose: () => void;
  /** How often the shell should call `refresh` while `timerActive`. */
  refreshIntervalMs: number;
}

/**
 * Create the session controller, or a controller with no handle when creation
 * is refused (the shell keeps running: no media keys is not a crash).
 */
export function createMediaSessionController(
  deps: MediaSessionControllerDeps,
): MediaSessionController {
  const snapshot = signal<MediaSessionSnapshot | null>(null);
  const isEnabled = signal(false);
  const notice = signal<string | null>(null);

  let handle: string | null = null;
  let disposed = false;

  const apply = (effects: readonly MediaSessionEffect[]): void => {
    for (const effect of effects) {
      deps.applyEffect?.(effect);
    }
  };

  const adopt = (result: MediaSessionResult): void => {
    snapshot.set(result.snapshot);
    isEnabled.set(result.snapshot.sessionActive);
    apply(result.effects);
  };

  const guarded = <T>(run: () => T): T | null => {
    try {
      return run();
    } catch (error) {
      notice.set(error instanceof Error ? error.message : String(error));
      return null;
    }
  };

  guarded(() => {
    const config: MediaSessionCreateConfig = deps.config ?? {};
    const created = deps.native
      ? (deps.port.createNative?.(config) ?? deps.port.create(config))
      : deps.port.create(config);
    handle = created.handle;
    adopt(created);
    return created;
  });

  return {
    snapshot,
    isEnabled,
    notice,
    refreshIntervalMs: REFRESH_MS,

    handle() {
      return handle;
    },

    setContext(context) {
      if (handle === null || disposed) return;
      const current = handle;
      guarded(() => {
        const next = deps.port.setContext(current, context);
        snapshot.set(next);
        isEnabled.set(next.sessionActive);
      });
    },

    setEnabled(enabled) {
      const current = handle;
      if (current === null || disposed) {
        isEnabled.set(enabled);
        return;
      }
      guarded(() => {
        adopt(deps.port.setEnabled(current, enabled));
      });
    },

    refresh() {
      const current = handle;
      if (current === null || disposed) return null;
      return guarded(() => {
        const result = deps.port.refresh(current);
        adopt(result);
        return result;
      });
    },

    tick() {
      const current = handle;
      if (current === null || disposed) return 0;
      const result = guarded(() => {
        const polled = deps.port.poll(current);
        adopt(polled);
        return polled.statuses.length;
      });
      return result ?? 0;
    },

    handleCommand(command, positionTimeSeconds = null) {
      const current = handle;
      if (current === null || disposed) return null;
      const result = guarded((): MediaSessionCommandResult => {
        const answered = deps.port.handleCommand(current, command, positionTimeSeconds);
        adopt(answered);
        return answered;
      });
      return result?.status ?? null;
    },

    raiseWindow() {
      const current = handle;
      if (current === null || disposed) return;
      guarded(() => {
        adopt(deps.port.raiseWindow(current));
      });
    },

    clearNotice() {
      notice.set(null);
    },

    dispose() {
      if (disposed) return;
      disposed = true;
      const current = handle;
      handle = null;
      if (current === null) return;
      guarded(() => {
        deps.port.destroy(current);
      });
    },
  };
}
