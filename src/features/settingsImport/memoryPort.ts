// In-memory legacy-import port for the controller and dialog tests (issue #24).
//
// It implements the same [`LegacyImportPort`] as `legacyImportBridge.ts`, so the
// code under test cannot tell the difference, and it never reads a real legacy
// file or writes a real `settings.json`. The Rust module's own behaviour is
// proved by `cargo test` (`settings_import_*`); this fake proves the controller
// and dialogs.
//
// Test support only: the app never imports this module.

import type {
  LegacyImportApplyResult,
  LegacyImportCandidate,
  LegacyImportPlan,
  LegacyImportPlanResult,
  LegacyImportPort,
  LegacyOfferedState,
} from "./types";

/** What a test seeds the fake with. */
export interface MemoryLegacyImportOptions {
  /** The candidates `discover()` answers. */
  candidates?: LegacyImportCandidate[];
  /** The plans by path; a path without one is "could not be read". */
  plans?: Record<string, LegacyImportPlan>;
  /** Whether `settings.json` already exists (the first-launch test). */
  settingsExists?: boolean;
  /** The persisted offer state per data directory. */
  offered?: Record<string, LegacyOfferedState>;
  /** When set, `apply` answers this error instead of writing. */
  applyError?: string;
  /**
   * With `applyError`: whether the settings write had already happened and only
   * the one-time record's write failed, so the dialog must not say nothing
   * changed.
   */
  applyErrorApplied?: boolean;
}

/** What the fake recorded, for assertions. */
export interface MemoryLegacyImportLog {
  /** Every `apply` call, in order. */
  applied: {
    dataDir: string;
    patch: Record<string, unknown>;
    keymap: Record<string, string[]>;
    sourcePath: string;
  }[];
  /** Every `markOffered` call. */
  offered: { dataDir: string; decision: string; sourcePath: string | null }[];
  /** Every `analyze` path. */
  analyzed: string[];
}

/** A fresh empty state for a data directory. */
export function notOffered(): LegacyOfferedState {
  return { offered: false, decision: null, source: null };
}

/** The fake port plus its recorded calls and its mutable state. */
export function createMemoryLegacyImportPort(
  options: MemoryLegacyImportOptions = {},
): {
  port: LegacyImportPort;
  log: MemoryLegacyImportLog;
  /** The persisted offer state (what a relaunch would read). */
  offeredFor(dataDir: string): LegacyOfferedState;
  /** Whether `settings.json` exists now. */
  settingsExist(): boolean;
} {
  const log: MemoryLegacyImportLog = { applied: [], offered: [], analyzed: [] };
  const offered = new Map<string, LegacyOfferedState>(Object.entries(options.offered ?? {}));
  let settingsExist = options.settingsExists ?? false;

  const port: LegacyImportPort = {
    discover() {
      return options.candidates ?? [];
    },

    analyze(path: string): LegacyImportPlanResult {
      log.analyzed.push(path);
      const plan = options.plans?.[path];

      if (plan === undefined) {
        return { ok: false, error: `no memory plan for ${path}` };
      }

      return { ok: true, plan };
    },

    apply(dataDir, patch, keymapOverrides, sourcePath): LegacyImportApplyResult {
      log.applied.push({ dataDir, patch, keymap: keymapOverrides, sourcePath });

      if (options.applyError !== undefined) {
        return {
          ok: false,
          error: options.applyError,
          applied: options.applyErrorApplied === true,
        };
      }

      const backupPath = settingsExist ? `${dataDir}/settings.json.pre-import-backup` : null;
      settingsExist = true;
      offered.set(dataDir, { offered: true, decision: "imported", source: sourcePath });

      return {
        ok: true,
        backupPath,
        settingsImported: Object.keys(patch).length + (Object.keys(keymapOverrides).length > 0 ? 1 : 0),
      };
    },

    markOffered(dataDir, decision, sourcePath): boolean {
      log.offered.push({ dataDir, decision, sourcePath });
      offered.set(dataDir, { offered: true, decision, source: sourcePath });
      return true;
    },

    offeredState(dataDir): LegacyOfferedState {
      return offered.get(dataDir) ?? notOffered();
    },

    settingsExists(): boolean {
      return settingsExist;
    },
  };

  return {
    port,
    log,
    offeredFor: (dataDir) => offered.get(dataDir) ?? notOffered(),
    settingsExist: () => settingsExist,
  };
}
