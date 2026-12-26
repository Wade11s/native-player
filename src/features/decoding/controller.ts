// The Decode Controller (P2.8, issue #23): the one TSX owner of the mode the
// panel shows, the Reload All run's state and the decoder notice.
//
// Three rules, and each of them exists because of a failure mode:
//
// 1. **The mode is read from the settings store, never guessed.** A stored
//    value that is missing or invalid resolves to `auto` through the Rust
//    policy (`Decoding.decodeMode`), so a hand-edited `settings.json` shows the
//    mode the engine will actually use.
// 2. **A mode change is persisted first, then planned.** New cells get it
//    immediately (`applyToNewFile`, with the 4K copy-back budget); the cells
//    already playing keep their decoder until `reloadAll()` runs, which is what
//    the "Reload All" button is for (upstream's behaviour).
// 3. **Nothing here blocks or opens a modal.** `reloadAll()` plans in Rust,
//    hands the plan to the session driver, and turns whatever came back —
//    including a cell still loading — into one status line and, at most, one
//    note. A refusal becomes `reloadState: "error"` with the message, never a
//    thrown exception from a press handler.
//
// No signal is created per render, no timer is used, and libmpv is never
// touched: the driver is a port (a real one over `PlayerSession` in the shell,
// a simulated player in tests).

import { type Accessor, signal } from "nsh";

import {
  DECODE_MODE_KEY,
  type DecodeModeName,
  type DecodePolicy,
  type DecodeSessionDriver,
  type DecodeSettingsPort,
  type DecodeState,
  type DecodingBridge,
  type DecoderReport,
  type PendingRestoreWire,
  type ReloadPlanWire,
} from "./types";

/** What the shell gives a controller. */
export interface DecodeControllerDeps {
  /** The planner (`player-core`'s `Decoding`, or a recording stand-in). */
  bridge: DecodingBridge;
  /** Where `player/decode_mode` lives (`SettingsStore` in the shell). */
  settings: DecodeSettingsPort;
  /** The live cells Reload All drives. */
  sessions: DecodeSessionDriver;
  /** Shell-owned properties restored after every reload (the sync offset hook
   * until #19 merges); empty in the shipped shell. */
  extraRestore?: [string, string][];
}

/** The controller's surface for components and tests. */
export interface DecodeController {
  /** What the panel draws. */
  state: Accessor<DecodeState>;
  /** The requested decoder's value for the current mode (`videotoolbox-copy`
   * or `no`). */
  hwdec: Accessor<string>;
  /** The policy behind the current mode (read once per mode change). */
  policy: Accessor<DecodePolicy | null>;
  /** Persist a new mode and apply it to newly opened files. */
  setMode(mode: DecodeModeName): void;
  /** Reload every cell, preserving its state (the panel's button). */
  reloadAll(): void;
  /** Retry the cells a previous run left loading (the shell's pump calls this
   * while a reload is in flight; the panel never blocks on it). */
  resumeReloads(): void;
  /** Record mpv's `hwdec-current` for the active cell: the decoder row and the
   * one non-blocking notice come from the Rust classification. */
  reportDecoder(current: string): DecoderReport | null;
  /** The decoder value a new cell of this height gets right now. */
  decoderForNewFile(height: number, active4k: number): string;
  /** The `options_json` a **new** cell is created with for `mode` (defaults to
   * the current mode): pass it straight to `PlayerEngine.createSession` so the
   * cell opens with the pool cap already on its handle. Empty on a refusal. */
  sessionOpenOptions(mode?: DecodeModeName): string;
}

/** The state before anything is played. */
export const INITIAL_DECODE_STATE: DecodeState = {
  mode: "auto",
  reloadState: "idle",
  summary: "",
  notice: "",
  decoder: "",
  hardwareDecode: false,
  budgetApplied: false,
};

/** Create a controller. */
export function createDecodeController(deps: DecodeControllerDeps): DecodeController {
  const stored = deps.settings.get(DECODE_MODE_KEY);
  let startMode: DecodeModeName = "auto";
  let startError = "";
  try {
    startMode = deps.bridge.decodeMode(stored ?? "");
  } catch (error) {
    startError = messageOf(error);
  }

  const state = signal<DecodeState>({
    ...INITIAL_DECODE_STATE,
    mode: startMode,
    summary: startError,
    reloadState: startError === "" ? "idle" : "error",
  });
  const hwdec = signal<string>("");
  const policy = signal<DecodePolicy | null>(null);
  const extraRestore = deps.extraRestore ?? [];
  let pendingRestores: PendingRestoreWire[] = [];

  const applyPolicy = (mode: DecodeModeName): void => {
    try {
      const next = deps.bridge.policy(mode);
      policy.set(next);
      hwdec.set(next.hwdec);
    } catch (error) {
      policy.set(null);
      hwdec.set("");
      state.set({ ...state(), reloadState: "error", summary: messageOf(error) });
    }
  };
  applyPolicy(startMode);

  const persist = (mode: DecodeModeName): boolean => {
    try {
      return deps.settings.set(DECODE_MODE_KEY, JSON.stringify(mode));
    } catch (error) {
      state.set({ ...state(), reloadState: "error", summary: messageOf(error) });
      return false;
    }
  };

  const setMode = (mode: DecodeModeName): void => {
    let validated: DecodeModeName;
    try {
      validated = deps.bridge.validateDecodeMode(mode);
    } catch (error) {
      state.set({ ...state(), reloadState: "error", summary: messageOf(error) });
      return;
    }
    if (!persist(validated)) {
      return;
    }
    let budgetApplied = false;
    try {
      // A 4K cell the copy-back budget refuses falls back to software even
      // under `auto`: that is the policy's own answer, not the panel's.
      const answer = deps.bridge.applyToNewFile(validated, 0, 0);
      budgetApplied = answer.budget_applied;
    } catch {
      budgetApplied = false;
    }
    applyPolicy(validated);
    state.set({
      ...state(),
      mode: validated,
      reloadState: "idle",
      summary: `${decodeModeLabel(validated)} decode for newly opened files`,
      budgetApplied,
    });
  };

  const reloadAll = (): void => {
    state.set({ ...state(), reloadState: "reloading", summary: "Reloading every cell…" });
    let plan: ReloadPlanWire;
    try {
      const cells = deps.sessions.snapshots();
      const answer = deps.bridge.planReloadAll(cells, state().mode, extraRestore);
      plan = answer.plan;
    } catch (error) {
      state.set({ ...state(), reloadState: "error", summary: messageOf(error) });
      return;
    }
    if (plan.cells.length === 0) {
      pendingRestores = [];
      state.set({
        ...state(),
        reloadState: "done",
        summary: "No cells to reload",
      });
      return;
    }
    pendingRestores = [];
    runPlan(plan, plan.cells.length);
  };

  const runPlan = (plan: ReloadPlanWire, total: number): void => {
    try {
      const run = deps.sessions.applyReloadPlan(plan);
      pendingRestores = run.pending;
      const restored = run.cells.filter((cell) => cell.ok).length;
      const failed = run.cells.length - restored;
      if (pendingRestores.length > 0) {
        state.set({
          ...state(),
          reloadState: "reloading",
          summary: `Reloaded ${restored} of ${total} cells; ${pendingRestores.length} still loading`,
        });
        return;
      }
      const summary =
        failed === 0
          ? `Reloaded ${restored} cell${restored === 1 ? "" : "s"}`
          : `Reloaded ${restored} of ${total} cells; ${failed} failed`;
      state.set({
        ...state(),
        reloadState: failed > 0 ? "error" : "done",
        summary,
      });
    } catch (error) {
      pendingRestores = [];
      state.set({ ...state(), reloadState: "error", summary: messageOf(error) });
    }
  };

  const resumeReloads = (): void => {
    if (pendingRestores.length === 0) {
      return;
    }
    const plan: ReloadPlanWire = {
      cells: pendingRestores.map((pending) => ({
        id: pending.id,
        decode_mode: state().mode,
        position_ms: 0,
        steps: pending.steps,
      })),
      extra_restore: [],
    };
    runPlan(plan, pendingRestores.length);
  };

  const reportDecoder = (current: string): DecoderReport | null => {
    let report: DecoderReport;
    try {
      report = deps.bridge.classifyHwdec(hwdec() || "no", current);
    } catch (error) {
      state.set({ ...state(), notice: messageOf(error) });
      return null;
    }
    state.set({
      ...state(),
      decoder: report.path === "other" && report.decoder !== "" ? report.decoder : report.current,
      hardwareDecode: report.hardware_decode,
      notice: report.notice,
    });
    return report;
  };

  const decoderForNewFile = (height: number, active4k: number): string => {
    try {
      return deps.bridge.applyToNewFile(state().mode, height, active4k).hwdec;
    } catch {
      return hwdec();
    }
  };

  const sessionOpenOptions = (mode?: DecodeModeName): string => {
    try {
      return deps.bridge.sessionOpenOptions(mode ?? state().mode).options_json;
    } catch (error) {
      state.set({ ...state(), reloadState: "error", summary: messageOf(error) });
      return "";
    }
  };

  return {
    state,
    hwdec,
    policy,
    setMode,
    reloadAll,
    resumeReloads,
    reportDecoder,
    decoderForNewFile,
    sessionOpenOptions,
  };
}

/** A mode's panel label, for the status line (the component's own labels go
 * through its `translate` prop). */
function decodeModeLabel(mode: DecodeModeName): string {
  return mode === "auto" ? "Auto" : "Software";
}

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
