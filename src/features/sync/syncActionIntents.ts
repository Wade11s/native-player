// The sync actions as `#13`'s registry sees them (P2.4, issue #19).
//
// Upstream's action ids are the contract (`params/actions.py`), and this file
// only maps them to a `SyncController` call so the shell can register them
// without editing `src/runtime/`:
//
// | upstream action            | func                                   |
// |----------------------------|----------------------------------------|
// | `Offset +1 Frame`          | `sync.shift_offset_frames(1)`           |
// | `Offset -1 Frame`          | `sync.shift_offset_frames(-1)`          |
// | `Offset +0.1 s`            | `sync.shift_offset(100)`                |
// | `Offset -0.1 s`            | `sync.shift_offset(-100)`               |
// | `Offset +1 s`              | `sync.shift_offset(1000)`               |
// | `Offset -1 s`              | `sync.shift_offset(-1000)`              |
// | `Offset Reset`             | `sync.reset_offset()`                   |
// | `Clear Offsets`            | `clear_offsets()`                       |
// | `Line Up Here`             | `line_up_offsets()`                     |
// | `Seek Sync (Disabled|Percent|Timecode)` | `set_seek_sync_mode`       |
// | `Sync Play / Pause`        | `toggle_pause_sync()`                   |
// | `Sync Speed`               | `toggle_rate_sync()`                    |
// | `Sync Zoom and Position`   | `toggle_view_sync()`                    |
//
// `Seek Others (Percent)` and `Seek Others (Timecode)` are the "once" actions:
// they broadcast the active cell's current moment to the others whatever the
// mode says (`sync_others_percent` / `sync_others_time`, `video_block.py:1112-
// 1120`), which this controller exposes as `viewOnce`-like one-shot calls:
// `seekOthersPercent` / `seekOthersTimecode`.

import type { SyncController } from "./syncController";
import type { SeekSyncModeName, SyncAction } from "./types";

/** One registered intent: what the action does with a cell. */
export interface SyncActionIntent {
  /** Upstream's action id, verbatim. */
  id: string;
  /** The sync action it maps to (`null` for a pure controller call). */
  action: SyncAction | null;
  /** The shifts a step action makes, in milliseconds. */
  stepMs?: number;
  /** The frames a frame step makes. */
  frames?: number;
  /** The mode a choice sets. */
  mode?: SeekSyncModeName;
  /** What the controller call is, for the shell's adapter. */
  run: (controller: SyncController, cell: string) => void;
}

/** The intents, keyed by upstream id. */
export function createSyncActionIntents(): SyncActionIntent[] {
  const shift = (id: string, stepMs: number): SyncActionIntent => ({
    id,
    action: null,
    stepMs,
    run: (controller, cell) => controller.shiftOffset(cell, stepMs),
  });
  const frames = (id: string, count: number): SyncActionIntent => ({
    id,
    action: null,
    frames: count,
    run: (controller, cell) => controller.shiftOffsetFrames(cell, count),
  });
  const mode = (id: string, value: SeekSyncModeName): SyncActionIntent => ({
    id,
    action: { kind: "setSeekSyncMode", mode: value },
    mode: value,
    run: (controller) => controller.setMode(value),
  });

  return [
    frames("Offset +1 Frame", 1),
    frames("Offset -1 Frame", -1),
    shift("Offset +0.1 s", 100),
    shift("Offset -0.1 s", -100),
    shift("Offset +1 s", 1_000),
    shift("Offset -1 s", -1_000),
    {
      id: "Offset Reset",
      action: null,
      run: (controller, cell) => controller.resetOffset(cell),
    },
    {
      id: "Clear Offsets",
      action: { kind: "resetAllOffsets" },
      run: (controller) => controller.resetAllOffsets(),
    },
    {
      id: "Line Up Here",
      action: { kind: "lineUpHere" },
      run: (controller) => controller.lineUpHere(),
    },
    mode("Seek Sync (Disabled)", "disabled"),
    mode("Seek Sync (Percent)", "percent"),
    mode("Seek Sync (Timecode)", "timecode"),
    {
      id: "Sync Play / Pause",
      action: null,
      run: (controller) => controller.setPauseSync(!controller.state().config.pauseSync),
    },
    {
      id: "Sync Speed",
      action: null,
      run: (controller) => controller.setRateSync(!controller.state().config.rateSync),
    },
    {
      id: "Sync Zoom and Position",
      action: null,
      run: (controller) => controller.setViewSync(!controller.state().config.viewSync),
    },
  ];
}

/** The intents by id, for the registry's lookup. */
export type SyncActionIntents = Map<string, SyncActionIntent>;
