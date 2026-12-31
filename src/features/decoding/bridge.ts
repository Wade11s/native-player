// The bridge to `player-core`'s `Decoding` module (P2.8, issue #23).
//
// The nshm is stateless and every member is a pure function of its arguments,
// so this wrapper only parses the JSON envelopes into the typed
// [`DecodingBridge`] the controller plans with. The **only** state in the
// feature is the persisted `player/decode_mode`, and that goes through the
// existing `SettingsStore` handle (#15) whose schema now accepts the key — one
// settings store in the process, no second handle map.
//
// A refusal (`{"ok": false, "error": …}`) throws an `Error` with the module's
// own message: the only refusals are an invalid mode, a stored value that is
// neither JSON nor a mode, and a malformed reload snapshot list, all of which a
// caller must see rather than swallow.
//
// As in the other bridges here, the module is a parameter with the real export
// as its default, so a test can pass a recording stand-in and prove the exact
// calls and envelope parsing without the native module.

import { Decoding } from "player-core";

import type {
  CellReloadPlanWire,
  DecodeModeName,
  DecodePolicy,
  DecoderReport,
  DecodingBridge,
  NewFileMode,
  ReloadPlanWire,
  ReloadStepWire,
  SessionOpenOptions,
  SessionSnapshotWire,
} from "./types";

/** The `player-core` `Decoding` members this bridge uses, as plain
 * signatures. */
export interface DecodingModule {
  settingKey(): string;
  decodeMode(valueJson: string): string;
  validateDecodeMode(mode: string): string;
  policy(mode: string): string;
  classifyHwdec(requested: string, current: string): string;
  applyToNewFile(mode: string, height: number, active4k: number): string;
  sessionOpenOptions(mode: string): string;
  mergeSessionOpenOptions(mode: string, existingJson: string): string;
  planReloadAll(sessionsJson: string, mode: string, extraJson: string): string;
  recoverySequence(): string;
}

/** One parsed envelope: `ok` and the object's own fields. */
type Envelope = ({ ok: true } & Record<string, unknown>) | { ok: false; error?: unknown };

function parseEnvelope(text: string, what: string): Record<string, unknown> {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch (error) {
    throw new Error(`${what} answered malformed JSON: ${String(error)}`);
  }
  if (typeof value !== "object" || value === null) {
    throw new Error(`${what} answered ${typeof value}, not an object`);
  }
  const envelope = value as Envelope;
  if (envelope.ok !== true) {
    const message = typeof envelope.error === "string" ? envelope.error : "refused";
    throw new Error(`${what}: ${message}`);
  }
  return envelope;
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

function modeOf(value: unknown, what: string): DecodeModeName {
  const name = text(value, "mode", what);
  if (name !== "auto" && name !== "software") {
    throw new Error(`${what}: ${name} is not a decode mode`);
  }
  return name;
}

/** One `sessionOpenOptions` envelope, with its `options_json` proven to be the
 * JSON object of strings `create_session` parses. */
function sessionOptions(envelope: Record<string, unknown>, what: string): SessionOpenOptions {
  const optionsJson = text(envelope.options_json, "options_json", what);
  let parsed: unknown;
  try {
    parsed = JSON.parse(optionsJson);
  } catch (error) {
    throw new Error(`${what}: options_json is not JSON: ${String(error)}`);
  }
  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
    throw new Error(`${what}: options_json is not a JSON object`);
  }
  for (const [name, value] of Object.entries(parsed as Record<string, unknown>)) {
    if (typeof value !== "string") {
      throw new Error(`${what}: options_json.${name} is not a string`);
    }
  }
  return {
    mode: modeOf(envelope.mode, what),
    hwdec: text(envelope.hwdec, "hwdec", what),
    hwdec_extra_frames: text(envelope.hwdec_extra_frames, "hwdec_extra_frames", what),
    options_json: optionsJson,
  };
}

/** The typed bridge over the real module (or a stand-in). */
export function createRustDecodingBridge(module: DecodingModule = Decoding): DecodingBridge {
  return {
    settingKey(): string {
      return module.settingKey();
    },

    decodeMode(valueJson: string): DecodeModeName {
      const envelope = parseEnvelope(module.decodeMode(valueJson), "Decoding.decodeMode");
      return modeOf(envelope.mode, "Decoding.decodeMode");
    },

    validateDecodeMode(mode: string): DecodeModeName {
      const envelope = parseEnvelope(
        module.validateDecodeMode(mode),
        "Decoding.validateDecodeMode",
      );
      return modeOf(envelope.mode, "Decoding.validateDecodeMode");
    },

    policy(mode: DecodeModeName): DecodePolicy {
      const what = "Decoding.policy";
      const envelope = parseEnvelope(module.policy(mode), what);
      const options = envelope.hwdec_extra_frames;
      return {
        mode: modeOf(envelope.mode, what),
        hwdec: text(envelope.hwdec, "hwdec", what),
        software_render: bool(envelope.software_render, "software_render", what),
        hwdec_extra_frames: text(options, "hwdec_extra_frames", what),
        vd_lavc_threads: text(envelope.vd_lavc_threads, "vd_lavc_threads", what),
        max_concurrent_4k_copy_back: number(
          envelope.max_concurrent_4k_copy_back,
          "max_concurrent_4k_copy_back",
          what,
        ),
        grace_ms: number(envelope.grace_ms, "grace_ms", what),
        rate_window_ms: number(envelope.rate_window_ms, "rate_window_ms", what),
        min_playback_rate: number(envelope.min_playback_rate, "min_playback_rate", what),
      };
    },

    classifyHwdec(requested: string, current: string): DecoderReport {
      const what = "Decoding.classifyHwdec";
      const envelope = parseEnvelope(module.classifyHwdec(requested, current), what);
      const path = text(envelope.path, "path", what);
      if (
        path !== "software" &&
        path !== "hardware_on_gpu" &&
        path !== "hardware_copy_back" &&
        path !== "other"
      ) {
        throw new Error(`${what}: unknown decode path ${path}`);
      }
      return {
        requested: text(envelope.requested, "requested", what),
        current: text(envelope.current, "current", what),
        path,
        decoder: text(envelope.decoder, "decoder", what),
        hardware_decode: bool(envelope.hardware_decode, "hardware_decode", what),
        frames_on_gpu: bool(envelope.frames_on_gpu, "frames_on_gpu", what),
        notice: text(envelope.notice, "notice", what),
      };
    },

    applyToNewFile(mode: DecodeModeName, height: number, active4k: number): NewFileMode {
      const what = "Decoding.applyToNewFile";
      const envelope = parseEnvelope(module.applyToNewFile(mode, height, active4k), what);
      return {
        requested: modeOf(envelope.requested, what),
        mode: modeOf(envelope.mode, what),
        hwdec: text(envelope.hwdec, "hwdec", what),
        is_uhd: bool(envelope.is_uhd, "is_uhd", what),
        budget_applied: bool(envelope.budget_applied, "budget_applied", what),
      };
    },

    sessionOpenOptions(mode: DecodeModeName): SessionOpenOptions {
      const what = "Decoding.sessionOpenOptions";
      return sessionOptions(parseEnvelope(module.sessionOpenOptions(mode), what), what);
    },

    mergeSessionOpenOptions(mode: DecodeModeName, existingJson: string): SessionOpenOptions {
      const what = "Decoding.mergeSessionOpenOptions";
      return sessionOptions(
        parseEnvelope(module.mergeSessionOpenOptions(mode, existingJson), what),
        what,
      );
    },

    planReloadAll(
      sessions: SessionSnapshotWire[],
      mode: DecodeModeName,
      extra: [string, string][],
    ) {
      const what = "Decoding.planReloadAll";
      const envelope = parseEnvelope(
        module.planReloadAll(JSON.stringify(sessions), mode, JSON.stringify(extra)),
        what,
      );
      const planValue = envelope.plan;
      if (typeof planValue !== "object" || planValue === null) {
        throw new Error(`${what}: no plan`);
      }
      const plan = planValue as { cells?: unknown; extra_restore?: unknown };
      if (!Array.isArray(plan.cells)) {
        throw new Error(`${what}: the plan has no cells`);
      }
      const cells = plan.cells.map((cell, index): CellReloadPlanWire => {
        if (typeof cell !== "object" || cell === null) {
          throw new Error(`${what}: cell ${index} is not an object`);
        }
        const record = cell as Record<string, unknown>;
        const steps = record.steps;
        if (!Array.isArray(steps)) {
          throw new Error(`${what}: cell ${index} has no steps`);
        }
        return {
          id: text(record.id, "id", what),
          decode_mode: modeOf(record.decode_mode, what),
          position_ms: number(record.position_ms, "position_ms", what),
          steps: steps as ReloadStepWire[],
        };
      });
      const extraRestore = Array.isArray(plan.extra_restore)
        ? (plan.extra_restore as [string, string][])
        : [];
      return {
        mode: modeOf(envelope.mode, what),
        hwdec: text(envelope.hwdec, "hwdec", what),
        plan: { cells, extra_restore: extraRestore } satisfies ReloadPlanWire,
        cell_count: number(envelope.cell_count, "cell_count", what),
      };
    },
  };
}

/** Whether the module is callable here (a pure headless run: yes; under a
 * target the test file cannot call a Rust member, so the tests skip). */
export function decodingAvailable(module: DecodingModule = Decoding): boolean {
  try {
    return module.settingKey() === "player/decode_mode";
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    if (message.includes("is not available in the test file under --target")) {
      return false;
    }
    throw error;
  }
}
