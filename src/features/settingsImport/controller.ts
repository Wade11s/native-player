// The legacy settings import controller (P2.9, issue #24).
//
// One owner of the import's state, over an injected [`LegacyImportPort`]. The
// whole plan — parse, upstream migrations, schema mapping — is computed by Rust
// **before** anything is written; this controller adds the Qt → NSH keymap
// conversion and the user's decisions, then asks the port to apply the plan in
// one atomic write (which also writes `settings.json.pre-import-backup` first
// when there is something to back up).
//
// # The first-launch rule
//
// `start()` offers the import only when **all** of these hold:
//
// 1. `settings.json` does not exist yet (never overwrite an existing
//    configuration silently);
// 2. a legacy GridPlayer file was found;
// 3. `legacy-import.json` does not say the offer was already answered.
//
// "Start Fresh", dismissing the prompt, and a successful import all persist a
// decision, so the prompt is a one-time event (issue #24's acceptance
// criterion). The flag lives outside `settings.json` because it is not a
// setting (ADR `0017`).
//
// The controller never opens a file panel itself: `chooseFile` is injected (the
// shell passes an `NSOpenPanel` wrapper, a test passes a stub), which is also
// why no automated run can show a native panel.

import { signal } from "nsh";

import type { ActionDef } from "../../runtime/actions";
import type { SettingsPatch } from "../settings/types";
import { convertLegacyKeymap } from "./qtKeymap";
import type {
  LegacyImportCandidate,
  LegacyImportPlan,
  LegacyImportPort,
  LegacyImportState,
  LegacyImportSummary,
  LegacyKeymapConversion,
} from "./types";

/** What the controller needs from the app. */
export interface LegacyImportControllerDeps {
  /** The port (Rust in production, memory in tests). */
  port: LegacyImportPort;
  /** The data directory this launch writes to. */
  dataDir: string;
  /**
   * Ask the user for a legacy file. The shell shows a read-only open panel
   * filtered to `.ini`/`.plist`; a test returns a path. Absent: the
   * "Choose…" action is hidden.
   */
  chooseFile?: () => string | null;
  /** Re-apply the imported settings to the live app (refresh the snapshot). */
  applySettings?: (patch: SettingsPatch, overrides: Record<string, string[]>) => void;
  /** Show a Toast/notice (an error, or a short confirmation). */
  onNotice?: (kind: "info" | "error", message: string) => void;
  /** The manifest the keymap conversion matches against (tests shrink it). */
  catalog?: readonly ActionDef[];
}

/** The controller the prompt and the dialog read. */
export interface LegacyImportController {
  /** Everything the dialogs read. Call it in a JSX binding, not a body. */
  state(): LegacyImportState;
  /** The first-launch decision: offer the import, or stay idle. */
  start(): void;
  /** The prompt's "Import Settings": analyze, convert, apply, summarize. */
  promptImport(): boolean;
  /** The prompt's "Start Fresh": remember it and never offer again. */
  startFresh(): boolean;
  /** The prompt's dismiss (Escape/backdrop): remember it and never offer again. */
  dismissPrompt(): boolean;
  /** Settings → General → "Import from GridPlayer…": open on the found file. */
  openManual(): void;
  /** The dialog's "Choose GridPlayer settings file…" (injected panel). */
  chooseFile(): boolean;
  /** The review's "Import Settings": back up, apply, summarize. */
  confirm(): boolean;
  /** Close the dialog (no write). */
  close(): void;
}

/** The state a fresh controller starts from. */
function idleState(): LegacyImportState {
  return {
    phase: "idle",
    candidate: null,
    plan: null,
    conversion: null,
    summary: null,
    error: null,
    errorApplied: false,
    offered: false,
  };
}

/** The summary the done step shows, built from the plan and its conversion. */
export function buildSummary(
  plan: LegacyImportPlan,
  conversion: LegacyKeymapConversion,
  backupPath: string | null,
): LegacyImportSummary {
  const dropped = [
    ...conversion.unknownActions,
    ...conversion.mouseSequences,
    ...conversion.gestures,
    ...conversion.nonStrings,
  ].sort((left, right) => left.action.localeCompare(right.action));

  return {
    sourcePath: plan.sourcePath,
    settingsImported: plan.settingsImported,
    keymapImported: conversion.imported,
    backupPath,
    ignored: plan.ignored,
    ignoredCount: plan.ignoredCount,
    unmapped: plan.unmapped,
    skippedValues: plan.skippedValues,
    warnings: plan.warnings,
    dropped,
    storedUnbound: conversion.storedUnbound,
    unparseable: conversion.unparseable,
    collisions: conversion.collisions,
  };
}

/** Create the controller. One instance per app (the shell creates it once). */
export function createLegacyImportController(
  deps: LegacyImportControllerDeps,
): LegacyImportController {
  const store = signal<LegacyImportState>(idleState());

  const publish = (patch: Partial<LegacyImportState>) => {
    store.set({ ...store(), ...patch });
  };

  const notice = (kind: "info" | "error", message: string) => {
    deps.onNotice?.(kind, message);
  };

  /** Analyze one path, convert its keymap, and move to the review step. */
  const review = (path: string): boolean => {
    const answer = deps.port.analyze(path);

    if (!answer.ok) {
      publish({
        phase: "error",
        error: answer.error,
        errorApplied: false,
        plan: null,
        conversion: null,
        summary: null,
      });
      notice("error", answer.error);
      return false;
    }

    const conversion = convertLegacyKeymap(answer.plan.legacyKeymap, {
      catalog: deps.catalog,
    });

    publish({
      phase: "review",
      candidate: {
        path: answer.plan.sourcePath,
        kind: answer.plan.sourceKind,
        origin: answer.plan.sourceOrigin,
      },
      plan: answer.plan,
      conversion,
      summary: null,
      error: null,
      errorApplied: false,
    });

    return true;
  };

  /** Apply the reviewed plan in one atomic write, then summarize. */
  const applyNow = (): boolean => {
    const state = store();
    if (state.plan === null || state.conversion === null) return false;

    publish({ phase: "applying", error: null, errorApplied: false });

    const result = deps.port.apply(
      deps.dataDir,
      state.plan.settings,
      state.conversion.overrides,
      state.plan.sourcePath,
    );

    if (!result.ok) {
      // `applied` says whether the settings were already replaced (only the
      // one-time record can fail after the write): the error step must not
      // claim "nothing was changed" when they were (review L1).
      publish({ phase: "error", error: result.error, errorApplied: result.applied });
      notice("error", result.error);
      return false;
    }

    const summary = buildSummary(state.plan, state.conversion, result.backupPath);
    deps.applySettings?.(state.plan.settings, state.conversion.overrides);

    publish({ phase: "done", summary, error: null, errorApplied: false, offered: true });
    notice(
      "info",
      `Imported ${summary.settingsImported} settings and ${summary.keymapImported} shortcuts from GridPlayer.`,
    );
    return true;
  };

  /** Persist "Start Fresh"/dismiss and close the prompt for good. */
  const mark = (decision: "start_fresh" | "dismissed"): boolean => {
    const marked = deps.port.markOffered(deps.dataDir, decision, null);

    if (!marked) {
      publish({
        phase: "error",
        error: "The legacy import decision could not be saved.",
        errorApplied: false,
      });
      return false;
    }

    store.set({ ...idleState(), offered: true });
    return true;
  };

  return {
    state: () => store(),

    start() {
      // One decision per launch: a second `start` from a re-render is a no-op.
      if (store().phase !== "idle") return;

      const offered = deps.port.offeredState(deps.dataDir);
      if (offered.offered) {
        publish({ offered: true });
        return;
      }

      if (deps.port.settingsExists(deps.dataDir)) return;

      const candidate: LegacyImportCandidate | undefined = deps.port.discover()[0];
      if (candidate === undefined) return;

      publish({ phase: "prompt", candidate });
    },

    promptImport() {
      const candidate = store().candidate;
      if (candidate === null) return false;

      return review(candidate.path) && applyNow();
    },

    startFresh() {
      return mark("start_fresh");
    },

    dismissPrompt() {
      if (store().phase !== "prompt") return false;
      return mark("dismissed");
    },

    openManual() {
      // A manual import is available even after the first launch, so it never
      // consults the offered flag.
      const candidate = deps.port.discover()[0];

      if (candidate === undefined) {
        publish({
          phase: "review",
          candidate: null,
          plan: null,
          conversion: null,
          summary: null,
          error: null,
          errorApplied: false,
        });
        return;
      }

      review(candidate.path);
    },

    chooseFile() {
      const path = deps.chooseFile?.();
      if (path === null || path === undefined || path.trim() === "") return false;
      return review(path);
    },

    confirm() {
      if (store().phase !== "review") return false;
      if (store().plan === null) {
        publish({
          phase: "error",
          error: "Choose a GridPlayer settings file first.",
          errorApplied: false,
        });
        return false;
      }
      return applyNow();
    },

    close() {
      store.set({ ...idleState(), offered: store().offered });
    },
  };
}
