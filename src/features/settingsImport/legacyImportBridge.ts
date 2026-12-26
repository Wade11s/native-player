// The bridge to `player-core`'s `LegacyImport` module (P2.9, issue #24).
//
// [`LegacyImportPort`] is an interface so the controller and both dialogs run
// against an in-memory port in tests: no test reads a real
// `~/Library/Preferences` or writes a real `settings.json`. The production
// adapter only translates JSON envelopes — the Rust module answers
// `{"ok": true, …}` / `{"ok": false, "error": …}` and never throws.
//
// `discover` passes empty overrides by default, so Rust reads `$HOME` itself and
// the normal application-support / preferences candidates are found. The shell
// may pass a `--user-data-dir` or `GP_USER_DATA_DIR` value; the tests never call
// this adapter at all.

import { LegacyImport } from "player-core";

import type {
  LegacyImportApplyResult,
  LegacyImportCandidate,
  LegacyImportKind,
  LegacyImportPlan,
  LegacyImportPlanResult,
  LegacyImportPort,
  LegacyOfferedState,
} from "./types";

/** The `player-core` `LegacyImport` members this bridge uses. */
export interface LegacyImportModule {
  discover(
    homeDir: string,
    userDataDir: string,
    envUserDataDir: string,
    portableExeDir: string,
  ): string;
  analyze(path: string): string;
  applyImport(
    dataDir: string,
    patchJson: string,
    keymapJson: string,
    sourcePath: string,
  ): string;
  markOffered(dataDir: string, decision: string, sourcePath: string): string;
  offeredState(dataDir: string): string;
  settingsExists(dataDir: string): boolean;
}

/** Which paths the shell already knows (all optional). */
export interface LegacyImportBridgeOptions {
  /** `--user-data-dir`, when the app was launched with one. */
  userDataDir?: string;
  /** `GP_USER_DATA_DIR`, when the app was launched with one. */
  envUserDataDir?: string;
  /** The executable's directory, for a portable GridPlayer install. */
  portableExeDir?: string;
}

/** A parsed envelope, or a synthetic failure for malformed JSON. */
function envelope<T>(text: string, what: string): T & { ok?: boolean; error?: string } {
  try {
    return JSON.parse(text) as T & { ok?: boolean; error?: string };
  } catch (error) {
    return {
      ok: false,
      error: `${what} answered no JSON: ${String(error)}`,
    } as T & { ok: false; error: string };
  }
}

function asKind(value: unknown): LegacyImportKind {
  return value === "plist" ? "plist" : "ini";
}

/** One plan from the Rust envelope. */
function planFrom(envelopeValue: Record<string, unknown>): LegacyImportPlan {
  const source = (envelopeValue.source ?? {}) as Record<string, unknown>;
  return {
    sourcePath: String(source.path ?? ""),
    sourceKind: asKind(source.kind),
    sourceOrigin: String(source.origin ?? ""),
    parsedEntries: Number(envelopeValue.parsedEntries ?? 0),
    migratedEntries: Number(envelopeValue.migratedEntries ?? 0),
    settings: (envelopeValue.settings ?? {}) as LegacyImportPlan["settings"],
    settingsImported: Number(envelopeValue.settingsImported ?? 0),
    legacyKeymap: (envelopeValue.legacyKeymap ?? {}) as Record<string, unknown>,
    ignored: (envelopeValue.ignored ?? []) as LegacyImportPlan["ignored"],
    ignoredCount: Number(envelopeValue.ignoredCount ?? 0),
    unmapped: (envelopeValue.unmapped ?? []) as LegacyImportPlan["unmapped"],
    skippedValues: (envelopeValue.skippedValues ?? []) as string[],
    warnings: (envelopeValue.warnings ?? []) as string[],
  };
}

/**
 * The production port over the native module.
 *
 * `module` is injectable so `settingsBridge`-style unit tests can pass a plain
 * object of the same shape; the app uses the generated `LegacyImport`.
 */
export function rustLegacyImportPort(
  module: LegacyImportModule = LegacyImport,
  options: LegacyImportBridgeOptions = {},
): LegacyImportPort {
  return {
    discover(): LegacyImportCandidate[] {
      const answer = envelope<{ candidates?: LegacyImportCandidate[] }>(
        module.discover("", options.userDataDir ?? "", options.envUserDataDir ?? "", options.portableExeDir ?? ""),
        "LegacyImport.discover",
      );

      if (answer.ok !== true || !Array.isArray(answer.candidates)) return [];

      return answer.candidates.map((candidate) => ({
        path: String(candidate.path),
        kind: asKind(candidate.kind),
        origin: String(candidate.origin),
      }));
    },

    analyze(path: string): LegacyImportPlanResult {
      const answer = envelope<Record<string, unknown>>(module.analyze(path), "LegacyImport.analyze");

      if (answer.ok !== true) {
        return { ok: false, error: String(answer.error ?? "the legacy file could not be read") };
      }

      return { ok: true, plan: planFrom(answer) };
    },

    apply(dataDir, patch, keymapOverrides, sourcePath): LegacyImportApplyResult {
      const answer = envelope<{
        backupPath?: string | null;
        settingsImported?: number;
        applied?: boolean;
      }>(
        module.applyImport(dataDir, JSON.stringify(patch), JSON.stringify(keymapOverrides), sourcePath),
        "LegacyImport.applyImport",
      );

      if (answer.ok !== true) {
        return {
          ok: false,
          error: String(answer.error ?? "the import could not be written"),
          // Rust sets this when the settings write already succeeded and only
          // the one-time record failed, so the error step can say so (L1).
          applied: answer.applied === true,
        };
      }

      return {
        ok: true,
        backupPath: answer.backupPath ?? null,
        settingsImported: Number(answer.settingsImported ?? 0),
      };
    },

    markOffered(dataDir, decision, sourcePath): boolean {
      const answer = envelope<Record<string, unknown>>(
        module.markOffered(dataDir, decision, sourcePath ?? ""),
        "LegacyImport.markOffered",
      );
      return answer.ok === true;
    },

    offeredState(dataDir): LegacyOfferedState {
      const answer = envelope<{ offered?: boolean; decision?: string; source?: string | null }>(
        module.offeredState(dataDir),
        "LegacyImport.offeredState",
      );

      const decision = answer.decision;
      return {
        offered: answer.ok === true && answer.offered === true,
        decision:
          decision === "imported" || decision === "start_fresh" || decision === "dismissed"
            ? decision
            : null,
        source: answer.source ?? null,
      };
    },

    settingsExists(dataDir): boolean {
      return module.settingsExists(dataDir) === true;
    },
  };
}
