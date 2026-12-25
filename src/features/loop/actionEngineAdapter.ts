// The action registry's loop/seek adapter (P2.1, issue #16).
//
// `src/runtime/actionTypes.ts`'s `ActionEngine` is how a menu item or a seek key
// reaches a cell. Its `seekRelative` has no aim and its `setLoopRange` takes
// both sides at once, which is not how upstream's setters work. This adapter
// fills those three methods:
//
// - **`seekRelative`** goes through the precision-aware planner
//   (`LoopSeek.seekShift`) with upstream's `SeekAim.HAND`, the aim its
//   `_MANUAL_SEEK_AIMS` gives a seek key, so under `exact_marks`/`fast` a
//   keyboard seek lands on a key frame and under `exact` (the default) on the
//   frame. It also goes **round the loop's segment** when the shift crosses its
//   end, which the bare engine method cannot do.
// - **`setLoopRange`** applies both sides in an order upstream's one-at-a-time
//   setters accept: the end is cleared first, then the start, then the end. An
//   invalid pair (`start >= end`) is ignored, as upstream ignores the invalid
//   side, rather than being swapped into something the user did not ask for.
// - **`clearLoop`** resets both sides.
//
// Composition (ADR `0002`): the shell spreads this object over its own engine
// adapter, so the three methods below win and every other action keeps its
// engine path:
//
// ```tsx
// const engine = { ...engineActionAdapter, ...createLoopSeekActionEngine({ port }) };
// <ActionRoot ctx={{ ...ctx, engine }}>…</ActionRoot>
// ```
//
// The adapter routes by the `id` each method receives, so one instance serves
// every cell. It imports only the *types* of `ActionEngine` (no runtime
// coupling to `src/runtime/`), so the composition cannot create a cycle.

import type { ActionEngine } from "../../runtime/actionTypes";

import { seekAimForCommand } from "./types";
import type { LoopSeekPort } from "./types";

/** What the adapter needs. */
export interface LoopSeekActionDeps {
  /** The bridge port (Rust in production, in memory in tests). */
  port: LoopSeekPort;
  /** The aim a manual seek gets; upstream's `seek_step` is `HAND`. */
  seekAim?: "HAND" | "MARK" | "EXACT";
}

/** The part of `ActionEngine` this adapter owns. */
export type LoopSeekActionEngine = Pick<
  ActionEngine,
  "seekRelative" | "setLoopRange" | "clearLoop"
>;

/**
 * Create the loop/seek action adapter.
 *
 * Every call names the cell it is for, so one adapter serves the grid; a
 * refusal from the bridge throws (the action runner catches it and shows the
 * message).
 */
export function createLoopSeekActionEngine(deps: LoopSeekActionDeps): LoopSeekActionEngine {
  const aim = deps.seekAim ?? seekAimForCommand("seek_step") ?? "HAND";

  return {
    seekRelative(id: string, deltaMs: number): void {
      deps.port.seekShift(id, Math.round(deltaMs), aim);
    },

    setLoopRange(id: string, startMs: number | null, endMs: number | null): void {
      const start = startMs === null ? null : Math.round(startMs);
      const end = endMs === null ? null : Math.round(endMs);

      // Upstream ignores a side that contradicts the other; asking for both at
      // once is only meaningful when they form a real segment. Ignoring leaves
      // the loop the user had, which is the honest answer — swapping A and B
      // would silently change what they asked for.
      if (start !== null && end !== null && start >= end) return;

      // Clear the end first, so setting the start cannot be refused by the end
      // it is replacing (upstream's `set_start_time` ignores `start >= end`).
      deps.port.setLoopEndTime(id, null);
      deps.port.setLoopStartTime(id, start);
      deps.port.setLoopEndTime(id, end);
    },

    clearLoop(id: string): void {
      deps.port.resetLoop(id);
    },
  };
}
