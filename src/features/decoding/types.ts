// The Decoding feature's wire types (P2.8, issue #23).
//
// Everything here mirrors a JSON answer from `player-core`'s `Decoding` nshm
// (`ext/player-core/src/hwdec/bridge.rs`) or from the Reload All planner
// (`ext/player-core/src/hwdec/reload.rs`). Nothing in this file computes a
// policy: the decoder a mode asks for, the classification of `hwdec-current`
// and the ordered Reload All steps are Rust's, so the panel and the player can
// never disagree about them.

/** The two user-facing choices (`player/decode_mode`). */
export type DecodeModeName = "auto" | "software";

/** The global setting key the mode is persisted under. */
export const DECODE_MODE_KEY = "player/decode_mode";

/** Every mode, in the order the panel shows them. */
export const DECODE_MODES: DecodeModeName[] = ["auto", "software"];

/** The panel's labels for a mode (upstream's "Hardware & software decoding" /
 * "Decode on the CPU", in this app's wording). */
export const DECODE_MODE_LABELS: Record<DecodeModeName, string> = {
  auto: "Auto",
  software: "Software",
};

/** The panel's one-line description of a mode. */
export const DECODE_MODE_DESCRIPTIONS: Record<DecodeModeName, string> = {
  auto: "Hardware & software decoding (VideoToolbox)",
  software: "Decode on the CPU",
};

/** `Decoding.policy(mode)` (`hwdec` is what the software renderer is asked
 * for: `videotoolbox-copy` or `no`, never `videotoolbox`). */
export interface DecodePolicy {
  mode: DecodeModeName;
  hwdec: string;
  software_render: boolean;
  hwdec_extra_frames: string;
  vd_lavc_threads: string;
  max_concurrent_4k_copy_back: number;
  grace_ms: number;
  rate_window_ms: number;
  min_playback_rate: number;
}

/** Which decoder is actually running (`hwdec-current`, classified). */
export type DecodePathName = "software" | "hardware_on_gpu" | "hardware_copy_back" | "other";

/** `Decoding.classifyHwdec(requested, current)`. */
export interface DecoderReport {
  requested: string;
  current: string;
  path: DecodePathName;
  /** The decoder's own name when `path` is `"other"`. */
  decoder: string;
  hardware_decode: boolean;
  frames_on_gpu: boolean;
  /** The one non-blocking notice, empty when the request was honored. */
  notice: string;
}

/** `Decoding.sessionOpenOptions(mode)` / `mergeSessionOpenOptions(...)`: the
 * per-file options a **newly created** session is opened with (`hwdec` and the
 * `hwdec-extra-frames=0` pool cap). */
export interface SessionOpenOptions {
  mode: DecodeModeName;
  hwdec: string;
  hwdec_extra_frames: string;
  /** Exactly what `PlayerEngine.create_session(uri, optionsJson)` takes: a JSON
   * **object** of option strings (`{"hwdec":"…","hwdec-extra-frames":"0"}`). */
  options_json: string;
}

/** `Decoding.applyToNewFile(...)`: the mode a newly opened cell gets. */
export interface NewFileMode {
  requested: DecodeModeName;
  mode: DecodeModeName;
  hwdec: string;
  is_uhd: boolean;
  /** Whether the 4K copy-back budget downgraded the cell. */
  budget_applied: boolean;
}

/** One cell as Reload All reads it (Rust `SessionControlSnapshot`). */
export interface SessionSnapshotWire {
  id: string;
  position_ms: number;
  duration_ms: number;
  playback: "playing" | "paused" | "stopped";
  volume_percent: number;
  volume_max_percent: number;
  muted: boolean;
  rate: number;
  loop_start_ms: number | null;
  loop_end_ms: number | null;
  aspect_override: string | null;
}

/** One Reload All step, exactly as Rust serializes it. */
export type ReloadStepWire =
  | { kind: "set_decode_mode"; mode: DecodeModeName }
  | { kind: "reload" }
  | { kind: "restore_position"; position_ms: number }
  | { kind: "restore_playback"; playback: "playing" | "paused" | "stopped" }
  | { kind: "restore_volume"; percent: number }
  | { kind: "restore_volume_max"; percent: number }
  | { kind: "restore_muted"; muted: boolean }
  | { kind: "restore_rate"; rate: number }
  | { kind: "restore_loop"; start_ms: number | null; end_ms: number | null }
  | { kind: "restore_property"; name: string; value: string };

/** One cell's plan (Rust `CellReloadPlan`). */
export interface CellReloadPlanWire {
  id: string;
  decode_mode: DecodeModeName;
  position_ms: number;
  steps: ReloadStepWire[];
}

/** The whole plan (Rust `ReloadPlan`). */
export interface ReloadPlanWire {
  cells: CellReloadPlanWire[];
  extra_restore: [string, string][];
}

/** One cell's result (Rust `CellReloadOutcome`). */
export interface CellReloadResultWire {
  id: string;
  ok: boolean;
  position_ms: number;
  error: string | null;
}

/** One cell still loading, with the steps it has left (Rust
 * `PendingRestore`). */
export interface PendingRestoreWire {
  id: string;
  steps: ReloadStepWire[];
}

/** The run's result (Rust `ReloadOutcome`): finished cells plus the ones whose
 * file is still loading, each with its remaining steps. */
export interface ReloadRunWire {
  cells: CellReloadResultWire[];
  pending: PendingRestoreWire[];
}

/** The persisted settings the controller reads and writes (`SettingsStore`). */
export interface DecodeSettingsPort {
  /** The stored value's JSON text, or `null` when the key is not stored. */
  get(key: string): string | null;
  /** Persist one value's JSON text; `false` when the store refused it. */
  set(key: string, valueJson: string): boolean;
}

/** The live sessions Reload All drives — `PlayerSession` in production, a
 * simulated player in tests. Never a policy: only the plan's steps. */
export interface DecodeSessionDriver {
  /** Each open cell's state, as a snapshot. */
  snapshots(): SessionSnapshotWire[];
  /** Run one plan and report what finished. */
  applyReloadPlan(plan: ReloadPlanWire): ReloadRunWire;
}

/** The bridge the controller plans and classifies with (`Decoding` in
 * production, the real module in tests too: every member is pure). */
export interface DecodingBridge {
  settingKey(): string;
  decodeMode(valueJson: string): DecodeModeName;
  validateDecodeMode(mode: string): DecodeModeName;
  policy(mode: DecodeModeName): DecodePolicy;
  classifyHwdec(requested: string, current: string): DecoderReport;
  applyToNewFile(mode: DecodeModeName, height: number, active4k: number): NewFileMode;
  /** The `options_json` a new session is created with (pool cap included). */
  sessionOpenOptions(mode: DecodeModeName): SessionOpenOptions;
  /** The same options merged into a caller's own per-file options JSON. */
  mergeSessionOpenOptions(mode: DecodeModeName, existingJson: string): SessionOpenOptions;
  planReloadAll(
    sessions: SessionSnapshotWire[],
    mode: DecodeModeName,
    extra: [string, string][],
  ): { mode: DecodeModeName; hwdec: string; plan: ReloadPlanWire; cell_count: number };
}

/** What the panel draws. */
export interface DecodeState {
  mode: DecodeModeName;
  /** The Reload All button's state. */
  reloadState: "idle" | "reloading" | "done" | "error";
  /** The one-line status under the button (never a modal). */
  summary: string;
  /** The non-blocking notice from a decoder report, empty when there is none. */
  notice: string;
  /** `hwdec-current`'s classified decoder, empty before the first report. */
  decoder: string;
  /** Whether VideoToolbox is decoding (either mode). */
  hardwareDecode: boolean;
  /** Whether a 4K copy-back budget downgraded anything in the last run. */
  budgetApplied: boolean;
}
