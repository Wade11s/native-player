// The legacy GridPlayer settings import's types (P2.9, issue #24).
//
// These mirror the JSON the `LegacyImport` Rust module answers
// (`ext/player-core/src/settings_import/`) and the shapes the controller and the
// two dialogs read. The plan is computed by Rust; this side adds the Qt →
// NSH keymap conversion (`qtKeymap.ts`) and the user's decisions.

import type { SettingsPatch } from "../settings/types";

/** Which reader a legacy file needs. */
export type LegacyImportKind = "ini" | "plist";

/** One legacy settings file found (or chosen) on the Mac. */
export interface LegacyImportCandidate {
  /** Its absolute path. */
  path: string;
  /** How it is read. */
  kind: LegacyImportKind;
  /** Why it is a candidate (shown so the user can tell the installations apart). */
  origin: string;
}

/** One group of legacy keys the import deliberately ignores. */
export interface LegacyIgnoredGroup {
  /** e.g. `streaming (yt-dlp/streamlink)`, `VLC`, `network and proxy`. */
  category: string;
  /** How many keys it holds. */
  count: number;
  /** The keys, sorted. */
  keys: string[];
}

/** One legacy key with no place in this build. */
export interface LegacyUnmappedKey {
  /** The `group/key`. */
  key: string;
  /** Why it was not imported (English, from Rust). */
  reason: string;
}

/** The plan Rust computed for one legacy file (nothing has been written). */
export interface LegacyImportPlan {
  /** The file it was read from. */
  sourcePath: string;
  /** `ini` or `plist`. */
  sourceKind: LegacyImportKind;
  /** The discovery origin, or `chosen file`. */
  sourceOrigin: string;
  /** How many `group/key` entries the file held. */
  parsedEntries: number;
  /** How many were left after upstream's legacy migrations. */
  migratedEntries: number;
  /** The validated sparse settings patch (only keys the store accepts). */
  settings: SettingsPatch;
  /** How many settings the patch holds. */
  settingsImported: number;
  /** The raw legacy keymap (`action name → Qt shortcut`), converted in TS. */
  legacyKeymap: Record<string, unknown>;
  /** The ignored groups, categories sorted. */
  ignored: LegacyIgnoredGroup[];
  /** How many keys were ignored in total. */
  ignoredCount: number;
  /** The keys with no place here, sorted. */
  unmapped: LegacyUnmappedKey[];
  /** The values the reader could not decode (`key=reason`). */
  skippedValues: string[];
  /** Migration and mapping warnings. */
  warnings: string[];
}

/** A plan, or the reason the file could not be read. */
export type LegacyImportPlanResult =
  | { ok: true; plan: LegacyImportPlan }
  | { ok: false; error: string };

/** What applying the import did. */
export type LegacyImportApplyResult =
  | {
      ok: true;
      /** Where the previous settings were saved, `null` for a first launch. */
      backupPath: string | null;
      /** How many settings the atomic write carried (the keymap included). */
      settingsImported: number;
    }
  | {
      ok: false;
      error: string;
      /**
       * Whether the settings were already written (only the one-time import
       * record failed). `true` means the error step must not claim that
       * nothing was changed.
       */
      applied: boolean;
    };

/** The one-time offer's persisted state. */
export interface LegacyOfferedState {
  /** Whether the offer was answered (any decision). */
  offered: boolean;
  /** `imported`, `start_fresh`, `dismissed`, or `null`. */
  decision: "imported" | "start_fresh" | "dismissed" | null;
  /** The legacy file the import came from, when it was an import. */
  source: string | null;
}

/** A legacy keymap binding that could not be imported, and why. */
export interface LegacyDroppedBinding {
  /** The legacy action name (or `gesture:…` id). */
  action: string;
  /** How many of its shortcuts were dropped. */
  count: number;
}

/** Two actions that would answer the same keystroke after the import. */
export interface LegacyKeystrokeCollision {
  /** The NSH keystroke (`mod+o`). */
  keystroke: string;
  /** The action ids that would answer it. */
  actionIds: string[];
}

/** The Qt → NSH keymap conversion's result. */
export interface LegacyKeymapConversion {
  /** The validated overrides, keyed by canonical action id. */
  overrides: Record<string, string[]>;
  /** How many keystrokes were imported. */
  imported: number;
  /** Legacy action names this build does not have. */
  unknownActions: LegacyDroppedBinding[];
  /** Mouse sequences (`Click`, `Wheel-Up`, `Hold Shift`, …), not keystrokes. */
  mouseSequences: LegacyDroppedBinding[];
  /** Gesture ids (`gesture:pan`), which this build's keymap has no place for. */
  gestures: LegacyDroppedBinding[];
  /** Shortcut strings `toNshKeystroke` refused, with their reason. */
  unparseable: { action: string; shortcut: string; error: string }[];
  /** Non-string entries in an action's shortcut list. */
  nonStrings: LegacyDroppedBinding[];
  /**
   * Overrides stored for an action the current keymap does not bind (it has no
   * default key yet): kept in `player/keymap` for the action to pick up, and
   * reported so the summary never implies the key works today.
   */
  storedUnbound: LegacyDroppedBinding[];
  /** Actions that would share a keystroke after the import. */
  collisions: LegacyKeystrokeCollision[];
}

/** Everything the summary dialog shows after a successful import. */
export interface LegacyImportSummary {
  /** The legacy file imported. */
  sourcePath: string;
  /** How many settings were written. */
  settingsImported: number;
  /** How many keymap keystrokes were written. */
  keymapImported: number;
  /** The backup written before the import, `null` for a first launch. */
  backupPath: string | null;
  /** The ignored groups. */
  ignored: LegacyIgnoredGroup[];
  /** The skipped key count by category. */
  ignoredCount: number;
  /** The keys with no place here. */
  unmapped: LegacyUnmappedKey[];
  /** The values the reader could not decode. */
  skippedValues: string[];
  /** Migration warnings. */
  warnings: string[];
  /** Unknown actions, mouse sequences, gestures and unparseable shortcuts. */
  dropped: LegacyDroppedBinding[];
  /** Shortcuts stored for an action this build does not bind yet. */
  storedUnbound: LegacyDroppedBinding[];
  /** The refused shortcut strings. */
  unparseable: { action: string; shortcut: string; error: string }[];
  /** Keystroke collisions the user must know about. */
  collisions: LegacyKeystrokeCollision[];
}

/** The port the controller talks to (Rust in production, memory in tests). */
export interface LegacyImportPort {
  /** The existing legacy candidates, most explicit override first. */
  discover(): LegacyImportCandidate[];
  /** Parse + migrate + map one file. Reads only. */
  analyze(path: string): LegacyImportPlanResult;
  /** Back up the settings, apply the patch atomically, record the import. */
  apply(
    dataDir: string,
    patch: SettingsPatch,
    keymapOverrides: Record<string, string[]>,
    sourcePath: string,
  ): LegacyImportApplyResult;
  /** Persist a decision so the first-launch prompt never returns. */
  markOffered(
    dataDir: string,
    decision: "imported" | "start_fresh" | "dismissed",
    sourcePath: string | null,
  ): boolean;
  /** The persisted offer state. */
  offeredState(dataDir: string): LegacyOfferedState;
  /** Whether `settings.json` already exists (the first-launch test). */
  settingsExists(dataDir: string): boolean;
}

/** Where the controller is. */
export type LegacyImportPhase = "idle" | "prompt" | "review" | "applying" | "done" | "error";

/** The controller's readable state. */
export interface LegacyImportState {
  /** The current step. */
  phase: LegacyImportPhase;
  /** The candidate the prompt or the dialog is about. */
  candidate: LegacyImportCandidate | null;
  /** The plan under review, or the one that was applied. */
  plan: LegacyImportPlan | null;
  /** Its keymap conversion. */
  conversion: LegacyKeymapConversion | null;
  /** The summary after a successful apply. */
  summary: LegacyImportSummary | null;
  /** The last failure's message. */
  error: string | null;
  /**
   * Whether the failed import had already replaced the settings (only the
   * one-time record failed then). The error step says "imported, but…" when
   * this is `true` and never claims nothing changed.
   */
  errorApplied: boolean;
  /** Whether the one-time offer was answered (persisted, then read back). */
  offered: boolean;
}
