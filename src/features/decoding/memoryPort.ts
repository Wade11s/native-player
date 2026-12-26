// The in-memory settings store and session driver for the Decoding feature
// (P2.8, issue #23).
//
// Two fakes, both narrow:
//
// - [`MemoryDecodeSettings`] is `SettingsStore`'s `get`/`set` for one key; it
//   records the exact JSON text written, which is how a test proves the panel
//   persisted `"software"` rather than a bare word.
// - [`MemorySessionDriver`] is the **player**, not the policy: it owns a few
//   simulated cells and executes the plan's steps exactly the way
//   `PlayerSession` does — `reload()` resets the position and the file must be
//   read again before a seek lands, the volume/rate/loop are re-sent to the
//   fresh stream, and a seek lands within a frame. Every call is recorded.
//
// Nothing here decides which decoder a mode asks for or how a cell is
// restored: those are `player-core`'s, and the preview passes the real
// `Decoding` module as the planner.

import type {
  CellReloadResultWire,
  PendingRestoreWire,
  DecodeSettingsPort,
  DecodeSessionDriver,
  ReloadPlanWire,
  ReloadRunWire,
  ReloadStepWire,
  SessionSnapshotWire,
} from "./types";

/** A `SettingsStore` stand in for one data directory's worth of settings. */
export class MemoryDecodeSettings implements DecodeSettingsPort {
  /** The stored JSON text by key. */
  readonly stored = new Map<string, string>();
  /** Every `set` in order, as `key=valueJson`. */
  readonly writes: string[] = [];

  constructor(initial?: Record<string, string>) {
    for (const [key, value] of Object.entries(initial ?? {})) {
      this.stored.set(key, value);
    }
  }

  get(key: string): string | null {
    return this.stored.get(key) ?? null;
  }

  set(key: string, valueJson: string): boolean {
    this.stored.set(key, valueJson);
    this.writes.push(`${key}=${valueJson}`);
    return true;
  }
}

/** A cell the driver plays. */
export interface FakeCell extends SessionSnapshotWire {
  /** The decoder option last set (`hwdec`). */
  hwdec: string;
  /** Whether the file finished reading after the last reload. */
  ready: boolean;
  /** Every step this cell was put through, in order, for the tests. */
  log: string[];
}

/** The simulated player: `PlayerSession`'s observable behaviour, no libmpv. */
export class MemorySessionDriver implements DecodeSessionDriver {
  readonly cells: FakeCell[];
  /** How long every seek lands off its target, in milliseconds. */
  seekDriftMs: number;

  constructor(snapshots: SessionSnapshotWire[], seekDriftMs = 0) {
    this.cells = snapshots.map((snapshot) => ({
      ...snapshot,
      hwdec: "",
      ready: false,
      log: [],
    }));
    this.seekDriftMs = seekDriftMs;
  }

  snapshots(): SessionSnapshotWire[] {
    return this.cells.map((cell) => ({
      id: cell.id,
      position_ms: cell.position_ms,
      duration_ms: cell.duration_ms,
      playback: cell.playback,
      volume_percent: cell.volume_percent,
      volume_max_percent: cell.volume_max_percent,
      muted: cell.muted,
      rate: cell.rate,
      loop_start_ms: cell.loop_start_ms,
      loop_end_ms: cell.loop_end_ms,
      aspect_override: cell.aspect_override,
    }));
  }

  applyReloadPlan(plan: ReloadPlanWire): ReloadRunWire {
    const results: CellReloadResultWire[] = [];
    const pending: PendingRestoreWire[] = [];
    for (const planned of plan.cells) {
      const cell = this.cells.find((candidate) => candidate.id === planned.id);
      if (cell === undefined) {
        results.push({
          id: planned.id,
          ok: false,
          position_ms: planned.position_ms,
          error: `no session ${planned.id}`,
        });
        continue;
      }
      let failed: string | null = null;
      let remaining: ReloadStepWire[] | null = null;
      for (let index = 0; index < planned.steps.length; index += 1) {
        const outcome = this.applyStep(cell, planned.steps[index]);
        if (outcome === "not-ready") {
          remaining = planned.steps.slice(index);
          break;
        }
        if (outcome !== null) {
          failed = outcome;
          break;
        }
      }
      if (remaining !== null) {
        pending.push({ id: cell.id, steps: remaining });
      } else if (failed !== null) {
        results.push({
          id: cell.id,
          ok: false,
          position_ms: planned.position_ms,
          error: failed,
        });
      } else {
        results.push({
          id: cell.id,
          ok: true,
          position_ms: cell.position_ms,
          error: null,
        });
      }
    }
    return { cells: results, pending };
  }

  /** Finish the files a previous run left loading (the shell's own retry). */
  finishLoading(): void {
    for (const cell of this.cells) {
      cell.ready = true;
      cell.log.push("ready");
    }
  }

  private applyStep(cell: FakeCell, step: ReloadStepWire): string | null | "not-ready" {
    switch (step.kind) {
      case "set_decode_mode":
        cell.hwdec = step.mode === "auto" ? "videotoolbox-copy" : "no";
        cell.log.push(`hwdec ${cell.hwdec}`);
        return null;
      case "reload":
        // The session's own reset: position and duration go to zero and the
        // file has to be read again before anything can be restored.
        cell.position_ms = 0;
        cell.duration_ms = 0;
        cell.ready = false;
        cell.log.push("reload");
        return null;
      case "restore_position":
        if (!cell.ready) {
          return "not-ready";
        }
        cell.position_ms = Math.max(0, step.position_ms + this.seekDriftMs);
        cell.log.push(`seek ${step.position_ms}`);
        return null;
      case "restore_playback":
        cell.playback = step.playback;
        cell.log.push(step.playback === "playing" ? "play" : "pause");
        return null;
      case "restore_volume":
        cell.volume_percent = step.percent;
        cell.log.push(`volume ${step.percent}`);
        return null;
      case "restore_volume_max":
        cell.volume_max_percent = step.percent;
        cell.log.push(`volume-max ${step.percent}`);
        return null;
      case "restore_muted":
        cell.muted = step.muted;
        cell.log.push(`muted ${step.muted}`);
        return null;
      case "restore_rate":
        cell.rate = step.rate;
        cell.log.push(`rate ${step.rate}`);
        return null;
      case "restore_loop":
        cell.loop_start_ms = step.start_ms;
        cell.loop_end_ms = step.end_ms;
        cell.log.push(`loop ${step.start_ms} ${step.end_ms}`);
        return null;
      case "restore_property":
        cell.log.push(`${step.name}=${step.value}`);
        return null;
      default: {
        const unknown: never = step;
        return `unknown reload step: ${JSON.stringify(unknown)}`;
      }
    }
  }
}
