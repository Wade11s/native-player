// The bridge to `player-core`'s `Updates` module (P3.8, issue #32).
//
// The nshm is stateless and every member is a pure function of its arguments,
// so this wrapper only parses the JSON envelopes into the typed
// [`UpdateBridge`] the controller drives with. The persisted
// `player/update_*` values go through the existing `SettingsStore` handle
// (#15) — one settings store in the process — and the network fetch and the
// browser hand-off are TSX ports, which is why a pure headless test can call
// the real module with zero network and zero browser.
//
// A refusal (`{"ok": false, "error": …}`) throws an `Error` carrying the
// module's own message: a malformed manifest or an invalid version is exactly
// what the manual check shows after "Couldn't check for updates".

import { Updates } from "player-core";

import type {
  AutoOutcome,
  AvailableUpdate,
  CheckRun,
  ClickOutcome,
  FetchAnswer,
  ManifestData,
  ManualOutcome,
  NoticeDialog,
  OfferChoice,
  ParsedManifest,
  StaticNotice,
  UpdateEvent,
  UpdateInterval,
  UpdateSettings,
} from "./types";

/** The `player-core` `Updates` members this bridge uses, as plain
 * signatures (the generated declaration is the same shape). */
export interface UpdatesModule {
  settingKeys(): string;
  delayMs(): string;
  intervalMs(interval: string): string;
  semverCompare(a: string, b: string): string;
  isNewer(current: string, candidate: string): string;
  parseManifest(jsonText: string): string;
  isDue(lastCheck: number, interval: string, nowTs: number): string;
  autoPlan(settingsJson: string, nowTs: number): string;
  autoOutcome(
    settingsJson: string,
    currentVersion: string,
    appName: string,
    brandName: string,
    nowTs: number,
    answerJson: string,
  ): string;
  manualPlan(settingsJson: string): string;
  manualButtonState(checking: boolean): string;
  manualOutcome(
    currentVersion: string,
    appName: string,
    brandName: string,
    answerJson: string,
  ): string;
  applyOfferClick(
    choice: string,
    offeredVersion: string,
    releaseUrl: string,
    skippedBefore: string,
  ): string;
  offerable(manifestJson: string, currentVersion: string, allowPrerelease: boolean): string;
  tagInfo(tag: string): string;
}

/** One parsed envelope: `ok` plus the object's own fields. */
type Envelope = { ok: true } & Record<string, unknown>;

function parseEnvelope(text: string, what: string): Envelope {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch (error) {
    throw new Error(`${what} answered malformed JSON: ${String(error)}`);
  }
  if (typeof value !== "object" || value === null) {
    throw new Error(`${what} answered ${typeof value}, not an object`);
  }
  const envelope = value as { ok?: unknown; error?: unknown };
  if (envelope.ok !== true) {
    const message = typeof envelope.error === "string" ? envelope.error : "refused";
    throw new Error(`${what}: ${message}`);
  }
  return envelope as Envelope;
}

function text(value: unknown, field: string, what: string): string {
  if (typeof value !== "string") {
    throw new Error(`${what}: ${field} is not a string`);
  }
  return value;
}

function number(value: unknown, field: string, what: string): number {
  if (typeof value !== "number" || !Number.isFinite(value)) {
    throw new Error(`${what}: ${field} is not a number`);
  }
  return value;
}

function bool(value: unknown, field: string, what: string): boolean {
  if (typeof value !== "boolean") {
    throw new Error(`${what}: ${field} is not a boolean`);
  }
  return value;
}

function optional<T>(value: unknown, parse: (input: unknown) => T): T | null {
  return value === null || value === undefined ? null : parse(value);
}

function interval(value: unknown, what: string): UpdateInterval {
  const name = text(value, "interval", what);
  if (name !== "daily" && name !== "weekly" && name !== "monthly") {
    throw new Error(`${what}: ${name} is not an update interval`);
  }
  return name;
}

function dialog(value: unknown, what: string): NoticeDialog {
  if (typeof value !== "object" || value === null) {
    throw new Error(`${what}: dialog is not an object`);
  }
  const record = value as Record<string, unknown>;
  const buttons = record.buttons;
  if (!Array.isArray(buttons) || !buttons.every((item) => typeof item === "string")) {
    throw new Error(`${what}: dialog.buttons is not a string array`);
  }
  return {
    title: text(record.title, "title", what),
    text: text(record.text, "text", what),
    informative: text(record.informative, "informative", what),
    buttons: buttons as string[],
    default_label: text(record.default_label, "default_label", what),
  };
}

function staticNotice(value: unknown, what: string): StaticNotice {
  if (typeof value !== "object" || value === null) {
    throw new Error(`${what}: notice is not an object`);
  }
  const record = value as Record<string, unknown>;
  return {
    kind: text(record.kind, "kind", what),
    title: text(record.title, "title", what),
    text: text(record.text, "text", what),
    info: text(record.info, "info", what),
  };
}

function event(value: unknown, what: string): UpdateEvent {
  if (typeof value !== "object" || value === null) {
    throw new Error(`${what}: event is not an object`);
  }
  const record = value as Record<string, unknown>;
  const kind = text(record.kind, "kind", what);
  switch (kind) {
    case "log_info":
    case "log_debug":
      return { kind, message: text(record.message, "message", what) };
    case "log_failure":
      return {
        kind,
        label: text(record.label, "label", what),
        error: text(record.error, "error", what),
      };
    default:
      throw new Error(`${what}: unknown event kind ${kind}`);
  }
}

function events(value: unknown, what: string): UpdateEvent[] {
  if (!Array.isArray(value)) {
    throw new Error(`${what}: events is not an array`);
  }
  return value.map((item) => event(item, what));
}

function checkRun(value: unknown, what: string): CheckRun | null {
  if (value === null || value === undefined) {
    return null;
  }
  if (typeof value !== "object") {
    throw new Error(`${what}: run is not an object`);
  }
  const record = value as Record<string, unknown>;
  return {
    what: text(record.what, "what", what),
    include_dev: bool(record.include_dev, "include_dev", what),
  };
}

function autoOutcome(value: unknown, what: string): AutoOutcome {
  if (typeof value !== "object" || value === null) {
    throw new Error(`${what}: outcome is not an object`);
  }
  const record = value as Record<string, unknown>;
  return {
    events: events(record.events, what),
    last_check_write: optional(record.last_check_write, (input) =>
      number(input, "last_check_write", what),
    ),
    dialog: optional(record.dialog, (input) => dialog(input, what)),
    offered_version: optional(record.offered_version, (input) =>
      text(input, "offered_version", what),
    ),
    release_url: optional(record.release_url, (input) => text(input, "release_url", what)),
  };
}

function manualOutcome(value: unknown, what: string): ManualOutcome {
  if (typeof value !== "object" || value === null) {
    throw new Error(`${what}: outcome is not an object`);
  }
  const record = value as Record<string, unknown>;
  return {
    dialog: optional(record.dialog, (input) => dialog(input, what)),
    static_notice: optional(record.static_notice, (input) => staticNotice(input, what)),
    offered_version: optional(record.offered_version, (input) =>
      text(input, "offered_version", what),
    ),
    release_url: optional(record.release_url, (input) => text(input, "release_url", what)),
  };
}

function clickOutcome(value: unknown, what: string): ClickOutcome {
  if (typeof value !== "object" || value === null) {
    throw new Error(`${what}: outcome is not an object`);
  }
  const record = value as Record<string, unknown>;
  return {
    open_url: optional(record.open_url, (input) => text(input, "open_url", what)),
    skipped_write: optional(record.skipped_write, (input) =>
      text(input, "skipped_write", what),
    ),
  };
}

function manifest(value: unknown, isPrerelease: unknown, what: string): ParsedManifest {
  if (typeof value !== "object" || value === null) {
    throw new Error(`${what}: manifest is not an object`);
  }
  const record = value as Record<string, unknown>;
  const asset = record.macos_arm64;
  if (typeof asset !== "object" || asset === null) {
    throw new Error(`${what}: macos_arm64 is not an object`);
  }
  const assetRecord = asset as Record<string, unknown>;
  const data: ManifestData = {
    version: text(record.version, "version", what),
    tag: text(record.tag, "tag", what),
    notes_url: text(record.notes_url, "notes_url", what),
    macos_arm64: {
      url: text(assetRecord.url, "macos_arm64.url", what),
      sha256: text(assetRecord.sha256, "macos_arm64.sha256", what),
    },
  };
  if (typeof record.notes === "string") {
    data.notes = record.notes;
  }
  return { manifest: data, is_prerelease: bool(isPrerelease, "is_prerelease", what) };
}

/** The typed bridge over the real module (or a stand-in). */
export function createRustUpdateBridge(module: UpdatesModule = Updates): UpdateBridge {
  return {
    settingKeys() {
      const what = "Updates.settingKeys";
      const envelope = parseEnvelope(module.settingKeys(), what);
      const keys = envelope.keys;
      const intervals = envelope.intervals;
      if (!Array.isArray(keys) || !keys.every((item) => typeof item === "string")) {
        throw new Error(`${what}: keys is not a string array`);
      }
      if (!Array.isArray(intervals)) {
        throw new Error(`${what}: intervals is not an array`);
      }
      return {
        keys: keys as string[],
        intervals: intervals.map((item) => interval(item, what)),
      };
    },

    delayMs() {
      const what = "Updates.delayMs";
      return number(parseEnvelope(module.delayMs(), what).delay_ms, "delay_ms", what);
    },

    intervalMs(value: UpdateInterval) {
      const what = "Updates.intervalMs";
      return number(parseEnvelope(module.intervalMs(value), what).interval_ms, "interval_ms", what);
    },

    semverCompare(a: string, b: string) {
      const what = "Updates.semverCompare";
      return number(parseEnvelope(module.semverCompare(a, b), what).ordering, "ordering", what);
    },

    isNewer(current: string, candidate: string) {
      const what = "Updates.isNewer";
      return bool(parseEnvelope(module.isNewer(current, candidate), what).newer, "newer", what);
    },

    parseManifest(jsonText: string) {
      const what = "Updates.parseManifest";
      const envelope = parseEnvelope(module.parseManifest(jsonText), what);
      return manifest(envelope.manifest, envelope.is_prerelease, what);
    },

    isDue(lastCheck: number, value: string, nowTs: number) {
      const what = "Updates.isDue";
      return bool(parseEnvelope(module.isDue(lastCheck, value, nowTs), what).due, "due", what);
    },

    autoPlan(settings: UpdateSettings, nowTs: number) {
      const what = "Updates.autoPlan";
      const envelope = parseEnvelope(module.autoPlan(JSON.stringify(settings), nowTs), what);
      return checkRun(envelope.run, what);
    },

    autoOutcome(
      settings: UpdateSettings,
      currentVersion: string,
      appName: string,
      brandName: string,
      nowTs: number,
      answer: FetchAnswer,
    ) {
      const what = "Updates.autoOutcome";
      const envelope = parseEnvelope(
        module.autoOutcome(
          JSON.stringify(settings),
          currentVersion,
          appName,
          brandName,
          nowTs,
          JSON.stringify(answer),
        ),
        what,
      );
      return autoOutcome(envelope.outcome, what);
    },

    manualPlan(settings: UpdateSettings) {
      const what = "Updates.manualPlan";
      const envelope = parseEnvelope(module.manualPlan(JSON.stringify(settings)), what);
      const run = checkRun(envelope.run, what);
      if (run === null) {
        throw new Error(`${what}: the manual check always schedules a run`);
      }
      return run;
    },

    manualButtonState(checking: boolean) {
      const what = "Updates.manualButtonState";
      const envelope = parseEnvelope(module.manualButtonState(checking), what);
      if (!Array.isArray(envelope.state)) {
        throw new Error(`${what}: state is not an array`);
      }
      return envelope.state as [string, unknown][];
    },

    manualOutcome(currentVersion: string, appName: string, brandName: string, answer: FetchAnswer) {
      const what = "Updates.manualOutcome";
      const envelope = parseEnvelope(
        module.manualOutcome(currentVersion, appName, brandName, JSON.stringify(answer)),
        what,
      );
      return manualOutcome(envelope.outcome, what);
    },

    applyOfferClick(
      choice: OfferChoice,
      offeredVersion: string,
      releaseUrl: string,
      skippedBefore: string,
    ) {
      const what = "Updates.applyOfferClick";
      const envelope = parseEnvelope(
        module.applyOfferClick(choice, offeredVersion, releaseUrl, skippedBefore),
        what,
      );
      return clickOutcome(envelope.outcome, what);
    },

    offerable(data: ManifestData, currentVersion: string, allowPrerelease: boolean) {
      const what = "Updates.offerable";
      return bool(
        parseEnvelope(
          module.offerable(JSON.stringify(data), currentVersion, allowPrerelease),
          what,
        ).offerable,
        "offerable",
        what,
      );
    },

    tagInfo(tag: string) {
      const what = "Updates.tagInfo";
      const envelope = parseEnvelope(module.tagInfo(tag), what);
      return {
        valid: bool(envelope.valid, "valid", what),
        version: optional(envelope.version, (input) => text(input, "version", what)),
        is_prerelease: optional(envelope.is_prerelease, (input) =>
          bool(input, "is_prerelease", what),
        ),
        updates_latest_json: bool(
          envelope.updates_latest_json,
          "updates_latest_json",
          what,
        ),
      };
    },
  };
}

/** The bridge the controller drives with (`Updates` in production, the real
 * module in tests too: every member is pure). */
export interface UpdateBridge {
  settingKeys(): { keys: string[]; intervals: UpdateInterval[] };
  delayMs(): number;
  intervalMs(value: UpdateInterval): number;
  semverCompare(a: string, b: string): number;
  isNewer(current: string, candidate: string): boolean;
  parseManifest(jsonText: string): ParsedManifest;
  isDue(lastCheck: number, value: string, nowTs: number): boolean;
  autoPlan(settings: UpdateSettings, nowTs: number): CheckRun | null;
  autoOutcome(
    settings: UpdateSettings,
    currentVersion: string,
    appName: string,
    brandName: string,
    nowTs: number,
    answer: FetchAnswer,
  ): AutoOutcome;
  manualPlan(settings: UpdateSettings): CheckRun;
  manualButtonState(checking: boolean): [string, unknown][];
  manualOutcome(
    currentVersion: string,
    appName: string,
    brandName: string,
    answer: FetchAnswer,
  ): ManualOutcome;
  applyOfferClick(
    choice: OfferChoice,
    offeredVersion: string,
    releaseUrl: string,
    skippedBefore: string,
  ): ClickOutcome;
  offerable(data: ManifestData, currentVersion: string, allowPrerelease: boolean): boolean;
  tagInfo(tag: string): {
    valid: boolean;
    version: string | null;
    is_prerelease: boolean | null;
    updates_latest_json: boolean;
  };
}

/** Whether the module is callable here (true in a pure headless run). */
export function updatesAvailable(module: UpdatesModule = Updates): boolean {
  try {
    return module.settingKeys().includes("player/update_check");
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    if (message.includes("is not available in the test file under --target")) {
      return false;
    }
    throw error;
  }
}

/** A manifest as the dialog's update view model. */
export function availableFrom(data: ParsedManifest, releaseUrl: string): AvailableUpdate {
  return {
    version: data.manifest.version,
    releaseUrl,
    notes: data.manifest.notes ?? "",
  };
}
