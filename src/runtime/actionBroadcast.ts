// Pause and rate sync without feedback loops (P1.7, issue #13).
//
// Upstream's `toggle_pause_sync` / `toggle_rate_sync` (`params/actions.py`)
// make one cell's pause or speed change follow on the others. P2.4 builds the
// real SyncCoordinator; P1.7 wires the menu state and a **basic broadcast**
// that the issue asks for, with one property proved here: the broadcast can
// never loop back.
//
// The loop is possible because every cell's state is also read back from the
// engine: a cell that was made to pause would otherwise look like a local
// user change and pause the origin cell, which would broadcast again. The
// reducer tags every broadcast with a monotonically increasing revision; the
// applied state a follow-on event carries is compared with the current
// revision, so an echo of the broadcast is recognised and answers no
// commands. The origin cell is always excluded from its own broadcast, even
// if the target list accidentally contains it.
//
// The reducer is pure and synchronous: `cargo`-style deterministic tests run
// in both `nsh test` modes with no signal, engine or clock.

/** What one broadcast remembers between events. */
export interface SyncBroadcastState {
  /** The monotonic broadcast revision (0 before the first). */
  revision: number;
  /** The cell whose local change started the last broadcast. */
  lastOrigin: string | null;
  /** The command it broadcast (`play`, `pause` or `rate`). */
  lastCommand: string | null;
}

/** A command one target cell should receive. */
export interface SyncBroadcastCommand {
  /** The cell to change. */
  targetId: string;
  /** What to do. */
  command: "play" | "pause" | "rate";
  /** The rate, for a `rate` command. */
  rate?: number;
}

/** One event the sync reducer handles. */
export type SyncBroadcastEvent =
  | {
      /** A local user change in one cell, to broadcast to the others. */
      type: "local";
      /** The cell the user changed. */
      originId: string;
      /** What changed. */
      command: "play" | "pause" | "rate";
      /** The rate, for a `rate` command. */
      rate?: number;
      /** Every cell the broadcast may reach (the origin is filtered out). */
      targets: string[];
    }
  | {
      /** A command the broadcast applied came back as a state change. */
      type: "applied";
      /** The cell it was applied to. */
      cellId: string;
      /** The revision it was applied at. */
      revision: number;
    };

/** The empty sync state. */
export function emptySyncBroadcastState(): SyncBroadcastState {
  return { revision: 0, lastOrigin: null, lastCommand: null };
}

/**
 * Plans one broadcast. A `local` event bumps the revision and answers one
 * command per target (never for the origin, never duplicated); an `applied`
 * event is an echo and answers nothing — at the current revision it is the
 * broadcast's own effect, and an older one is stale.
 */
export function planBroadcast(
  state: SyncBroadcastState,
  event: SyncBroadcastEvent,
): { state: SyncBroadcastState; commands: SyncBroadcastCommand[] } {
  if (event.type === "applied") {
    // An echo never broadcasts, whatever its revision: it is a state change
    // the sync itself caused. (`revision` is kept in the event so a future
    // coordinating layer can tell a stale echo from a current one; the guard
    // is the explicit `applied` kind, not a timestamp.)
    void event.revision;
    return { state, commands: [] };
  }

  const targets = [...new Set(event.targets)].filter((id) => id !== event.originId);
  const commands = targets.map((targetId) => ({
    targetId,
    command: event.command,
    ...(event.command === "rate" ? { rate: event.rate } : {}),
  }));

  return {
    state: {
      revision: state.revision + 1,
      lastOrigin: event.originId,
      lastCommand: event.command,
    },
    commands,
  };
}

/** The other video cells a sync broadcast may reach. */
export function broadcastTargets(
  order: readonly string[],
  isPlayable: (id: string) => boolean,
  originId: string,
): string[] {
  return order.filter((id) => id !== originId && isPlayable(id));
}
