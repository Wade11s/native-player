// The update check's settings port and its in-memory fake (P3.8, issue #32).
//
// Production wires this to the existing `SettingsStore` handle (#15): its
// schema now accepts the five `player/update_*` keys, so there is exactly one
// settings store in the process and no second handle map. Tests use
// [`MemoryUpdateSettingsPort`], which records the exact JSON text written —
// that is how a test proves the switch persisted `true` and the interval
// persisted `"monthly"`, not a bare word.
//
// Reading is tolerant on purpose: a hand-edited `settings.json` with a value
// of the wrong type resolves to the default instead of crashing the panel,
// while the Rust policy still receives the typed snapshot it validates.

import {
  UPDATE_SETTING_KEYS,
  UPDATE_SETTINGS_DEFAULTS,
  type UpdateInterval,
  type UpdateSettings,
} from "./types";

/** One persisted value's text, keyed by upstream GridPlayer's setting path. */
export interface UpdateSettingsPort {
  /** The stored value's JSON text, `null` when the key is not stored. */
  get(key: string): string | null;
  /** Persist one value's JSON text; `false` when the store refused it. */
  set(key: string, valueJson: string): boolean;
}

/** A `SettingsStore` stand-in for one data directory's worth of settings. */
export class MemoryUpdateSettingsPort implements UpdateSettingsPort {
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

/** Parse one stored value, `undefined` when it is absent or invalid. */
function storedValue(port: UpdateSettingsPort, key: string): unknown {
  const text = port.get(key);
  if (text === null) {
    return undefined;
  }
  try {
    return JSON.parse(text) as unknown;
  } catch {
    return undefined;
  }
}

/** The settings in effect: stored values where they are the right type,
 * upstream defaults everywhere else. */
export function readUpdateSettings(port: UpdateSettingsPort): UpdateSettings {
  const settings = { ...UPDATE_SETTINGS_DEFAULTS };

  const check = storedValue(port, UPDATE_SETTING_KEYS.check);
  if (typeof check === "boolean") {
    settings.check = check;
  }
  const checkDev = storedValue(port, UPDATE_SETTING_KEYS.checkDev);
  if (typeof checkDev === "boolean") {
    settings.check_dev = checkDev;
  }
  const interval = storedValue(port, UPDATE_SETTING_KEYS.interval);
  if (interval === "daily" || interval === "weekly" || interval === "monthly") {
    settings.interval = interval;
  }
  const lastCheck = storedValue(port, UPDATE_SETTING_KEYS.lastCheck);
  if (typeof lastCheck === "number" && Number.isFinite(lastCheck) && lastCheck >= 0) {
    settings.last_check = lastCheck;
  }
  const skipped = storedValue(port, UPDATE_SETTING_KEYS.skipped);
  if (typeof skipped === "string") {
    settings.skipped = skipped;
  }
  return settings;
}

/** Persist a patch, then answer the settings now in effect (a refused write
 * keeps the old value, as `SettingsStore` does). */
export function writeUpdateSettings(
  port: UpdateSettingsPort,
  patch: Partial<UpdateSettings>,
): UpdateSettings {
  if (patch.check !== undefined) {
    port.set(UPDATE_SETTING_KEYS.check, JSON.stringify(patch.check));
  }
  if (patch.check_dev !== undefined) {
    port.set(UPDATE_SETTING_KEYS.checkDev, JSON.stringify(patch.check_dev));
  }
  if (patch.interval !== undefined) {
    const interval: UpdateInterval = patch.interval;
    port.set(UPDATE_SETTING_KEYS.interval, JSON.stringify(interval));
  }
  if (patch.last_check !== undefined) {
    port.set(UPDATE_SETTING_KEYS.lastCheck, JSON.stringify(patch.last_check));
  }
  if (patch.skipped !== undefined) {
    port.set(UPDATE_SETTING_KEYS.skipped, JSON.stringify(patch.skipped));
  }
  return readUpdateSettings(port);
}
