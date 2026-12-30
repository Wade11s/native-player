// The settings controller (P1.9, issue #15): the one TSX owner of the settings
// signal, over Rust's authoritative store.
//
// Division of work:
//
// - **Rust** validates, writes atomically and answers the resolved snapshot
//   (`src/features/settings/settingsBridge.ts`). It is the only writer of
//   `settings.json`.
// - **This controller** holds the snapshot in a signal, applies live side
//   effects (app color scheme, `nsh/i18n` locale), debounces rapid
//   slider/text changes by [`DEBOUNCE_MS`] and flushes them on dialog close,
//   Open/Save/Quit and in tests.
//
// Write semantics (ADR `0012`): a change is applied to the signal at once (a
// slider must follow the pointer) and written 300 ms later; **a failed write
// rolls the optimistic value back** and shows an error notice, so the UI never
// shows a value the file does not hold. `set()` for a discrete control (a
// Switch, a Select) writes immediately with no debounce at all.
//
// The controller never touches a real panel, a real dialog or `Application.quit`
// — those are the document session's injected ports.

import { signal } from "nsh";

import { t } from "nsh/i18n";

import { SYSTEM_LANGUAGE } from "./i18n";
import type { SettingsPort } from "./settingsBridge";
import type { RecentEntry, SettingsNotice, SettingsPatch, SettingsSnapshot } from "./types";

/** How long rapid changes wait before one batch write (issue #15: 300 ms). */
export const DEBOUNCE_MS = 300;

/** The controller's readable state. */
export interface SettingsState {
  /** Whether the store opened (a failure still leaves the defaults readable). */
  ready: boolean;
  /** The store's handle (empty before ready). */
  handle: string;
  /** The data directory the store writes. */
  dataDir: string;
  /** Every setting in effect (the authoritative snapshot, with pending values). */
  settings: SettingsPatch;
  /** A non-blocking load warning (a recovered corrupt file, a bad value). */
  warning: string | null;
  /** A corrupt file was set aside and the defaults are in use. */
  recoveredFromCorrupt: boolean;
  /** The settings whose write is still pending. */
  pending: SettingsPatch;
  /** Whether a debounced write is scheduled. */
  scheduled: boolean;
}

/** What the controller needs from the app. */
export interface SettingsControllerDeps {
  /** The store port (Rust in production, in memory in tests). */
  port: SettingsPort;
  /** The data directory this launch writes to. */
  dataDir: string;
  /** Show a notice (a warning banner or an error Toast), injected. */
  notify?: (notice: SettingsNotice) => void;
  /** Apply the app-scoped color scheme (`setColorScheme`), injected. */
  applyColorScheme?: (scheme: "system" | "dark" | "light") => void;
  /** Apply the app locale (`nsh/i18n`'s `setLocale`), injected. */
  applyLocale?: (tag: string | null) => void;
  /** The debounce, in milliseconds (`DEBOUNCE_MS` unless a test overrides it). */
  debounceMs?: number;
  /**
   * How a scheduled write waits. Defaults to `setTimeout`; a test passes a
   * manual scheduler so it can step the debounce without a real sleep.
   */
  scheduler?: {
    set(run: () => void, ms: number): unknown;
    clear(handle: unknown): void;
  };
}

/** The settings controller. */
export interface SettingsController {
  /** Everything the dialog reads. Read it in a JSX binding, not a body. */
  state: () => SettingsState;
  /** One setting in effect (a pending value wins until its write lands). */
  value(key: string): unknown;
  /** A setting as a string (`""` when unset). */
  text(key: string): string;
  /** A setting as a number (`fallback` when not a number). */
  number(key: string, fallback?: number): number;
  /** A setting as a boolean. */
  bool(key: string): boolean;
  /** Apply a discrete change now (Switch, Select): one atomic write. */
  set(key: string, value: unknown): boolean;
  /** Apply and batch a rapid change (Slider, text): written after the debounce. */
  setSoon(key: string, value: unknown): void;
  /** Write every pending change now, answering whether the store accepted it. */
  flush(): boolean;
  /** Drop one setting back to its default. */
  resetKey(key: string): boolean;
  /** Re-read `settings.json` from disk (after an external writer such as LegacyImport). */
  reload(): boolean;
  /** The keymap overrides (P1.7's `effectiveBindings` reads these). */
  keymapOverrides(): Record<string, string[]>;
  /** The current BCP 47 language tag, `null` for the default. */
  languageTag(): string | null;
  /** A recent list, newest first. */
  recent(kind: "videos" | "playlists"): RecentEntry[];
  /** Add paths to a recent list (batch order kept) and persist. */
  addRecent(kind: "videos" | "playlists", paths: string[]): RecentEntry[];
  /** Drop one path from a recent list. */
  removeRecent(kind: "videos" | "playlists", path: string): RecentEntry[];
  /** The snapshot the document session hands to Rust as the globals. */
  globals(): SettingsPatch;
  /** Re-apply the persisted appearance/locale (bootstrap). */
  applyStartupSettings(): void;
  /** Cancel a scheduled write and close the store handle. */
  dispose(): void;
}

/**
 * The `player/language` value as an `nsh/i18n` tag (`en_US` → `en-US`).
 *
 * `null` means "follow the user's own languages": an empty setting and the
 * selector's `system` sentinel are the same answer (ADR `0012` §10), so writing
 * `system` must never reach `setLocale` as a literal tag.
 */
export function localeTagOf(setting: unknown): string | null {
  if (typeof setting !== "string") return null;
  const trimmed = setting.trim();
  if (trimmed === "" || trimmed === SYSTEM_LANGUAGE) return null;
  return trimmed.replace(/_/g, "-");
}

/** The `player/color_scheme` value, defaulting to `system`. */
function colorSchemeOf(setting: unknown): "system" | "dark" | "light" {
  return setting === "dark" || setting === "light" ? setting : "system";
}

/** An empty snapshot for a store that could not open. */
function fallbackSnapshot(dataDir: string, error: string): SettingsSnapshot {
  return {
    dataDir,
    path: `${dataDir}/settings.json`,
    settings: {},
    warning: error,
    recoveredFromCorrupt: false,
    corruptBackup: null,
  };
}

/**
 * Open the store and build the controller.
 *
 * A store that cannot be created leaves the controller readable on the
 * defaults and reports a warning; it never throws into the app's bootstrap.
 */
export function createSettingsController(deps: SettingsControllerDeps): SettingsController {
  const { port, dataDir } = deps;
  const debounceMs = deps.debounceMs ?? DEBOUNCE_MS;
  const notify = deps.notify ?? (() => {});
  const applyColorScheme = deps.applyColorScheme ?? (() => {});
  const applyLocale = deps.applyLocale ?? (() => {});

  const scheduler = deps.scheduler ?? {
    set: (run: () => void, ms: number) => setTimeout(run, ms),
    clear: (scheduled: unknown) => clearTimeout(scheduled as number),
  };

  let handle = "";
  let snapshot: SettingsSnapshot;
  let pending: SettingsPatch = {};
  let timer: unknown;

  try {
    handle = port.create(dataDir);
    snapshot = port.snapshot(handle);
  } catch (error) {
    snapshot = fallbackSnapshot(dataDir, String(error));
  }

  const state = signal<SettingsState>({
    ready: handle !== "",
    handle,
    dataDir: snapshot.dataDir || dataDir,
    settings: { ...snapshot.settings },
    warning: snapshot.warning,
    recoveredFromCorrupt: snapshot.recoveredFromCorrupt,
    pending: {},
    scheduled: false,
  });

  /** Publish a new state (the signal's own object, so bindings re-run). */
  function publish(next: Partial<SettingsState>): void {
    state.set({ ...state(), ...next });
  }

  /** Take an authoritative snapshot, dropping any applied pending values. */
  function adopt(next: SettingsSnapshot): void {
    snapshot = next;
    const settings = { ...next.settings, ...pending };
    publish({
      ready: true,
      handle,
      dataDir: next.dataDir || dataDir,
      settings,
      warning: next.warning,
      recoveredFromCorrupt: next.recoveredFromCorrupt,
    });
  }

  /** Clear the debounce timer. */
  function cancelTimer(): void {
    if (timer !== undefined) {
      scheduler.clear(timer);
      timer = undefined;
    }
  }

  /** Write the pending patch; on failure roll it back and report. */
  function writePending(): boolean {
    const patch = pending;
    if (Object.keys(patch).length === 0) return true;

    const answer = port.setMany(handle, patch);
    if (!answer.ok || answer.snapshot === undefined) {
      pending = {};
      cancelTimer();
      // Put the last known good values back into the signal.
      adopt({ ...snapshot });
      publish({ pending: {}, scheduled: false });
      notify({
        kind: "error",
        message: answer.error ?? t("notices.saveFailed"),
      });
      return false;
    }

    pending = {};
    cancelTimer();
    publish({ pending: {}, scheduled: false });
    adopt(answer.snapshot);
    applySideEffects(patch);
    return true;
  }

  /** Apply the live consequences of the settings that just landed. */
  function applySideEffects(patch: SettingsPatch): void {
    if ("player/color_scheme" in patch) {
      applyColorScheme(colorSchemeOf(patch["player/color_scheme"]));
    }
    if ("player/language" in patch) {
      applyLocale(localeTagOf(patch["player/language"]));
    }
  }

  /** Schedule one debounced write (a second change restarts the window). */
  function schedule(): void {
    cancelTimer();
    publish({ scheduled: true });
    timer = scheduler.set(() => {
      timer = undefined;
      writePending();
    }, debounceMs);
  }

  const controller: SettingsController = {
    state,

    value(key) {
      if (key in pending) return pending[key];
      const live = state().settings[key];
      if (live !== undefined) return live;
      return snapshot.settings[key];
    },

    text(key) {
      const value = controller.value(key);
      return typeof value === "string" ? value : "";
    },

    number(key, fallback = 0) {
      const value = controller.value(key);
      return typeof value === "number" && Number.isFinite(value) ? value : fallback;
    },

    bool(key) {
      return controller.value(key) === true;
    },

    set(key, value) {
      // Keep the file's order: anything waiting is written first.
      if (!writePending()) return false;

      const answer = port.set(handle, key, value);
      if (!answer.ok || answer.snapshot === undefined) {
        notify({
          kind: "error",
          message: answer.error ?? "The setting was refused.",
        });
        return false;
      }

      adopt(answer.snapshot);
      applySideEffects({ [key]: value });
      return true;
    },

    setSoon(key, value) {
      pending = { ...pending, [key]: value };
      publish({ pending, settings: { ...state().settings, [key]: value } });
      schedule();
    },

    flush() {
      return writePending();
    },

    resetKey(key) {
      if (!writePending()) return false;
      const answer = port.reset(handle, key);
      if (!answer.ok || answer.snapshot === undefined) {
        notify({ kind: "error", message: answer.error ?? "The setting was refused." });
        return false;
      }
      adopt(answer.snapshot);
      applySideEffects({ [key]: answer.snapshot.settings[key] });
      return true;
    },

    reload() {
      cancelTimer();
      pending = {};
      const next = port.reload ? port.reload(handle) : port.snapshot(handle);
      if (next.dataDir === "" && Object.keys(next.settings).length === 0) {
        return false;
      }
      adopt(next);
      applySideEffects(next.settings);
      return true;
    },

    keymapOverrides() {
      return port.keymapOverrides(handle);
    },

    languageTag() {
      return localeTagOf(controller.value("player/language"));
    },

    recent(kind) {
      return port.recent(handle, kind);
    },

    addRecent(kind, paths) {
      const now = Date.now();
      const entries = paths.map((path, index) => ({ path, openedAt: now + index }));
      return port.addRecent(handle, kind, entries);
    },

    removeRecent(kind, path) {
      return port.removeRecent(handle, kind, path);
    },

    globals() {
      return { ...state().settings, ...pending };
    },

    applyStartupSettings() {
      applyColorScheme(colorSchemeOf(controller.value("player/color_scheme")));
      applyLocale(controller.languageTag());

      if (snapshot.warning !== null) {
        notify({ kind: "warning", message: snapshot.warning });
      }
    },

    dispose() {
      cancelTimer();
      if (handle !== "") port.destroy(handle);
      handle = "";
      publish({ ready: false, handle: "", scheduled: false });
    },
  };

  return controller;
}
