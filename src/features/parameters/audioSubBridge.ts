// The TSX side of `player-core`'s `AudioSubParams` (P2.2, issue #17).
//
// The Rust module owns the parameters value, the validation, the coalesced
// command planning and the actual `PlayerSession` calls. This file is only the
// typed wrapper: JSON in, JSON out, and a parsed answer or `null` when the
// module says `{ok:false}`. Nothing here touches libmpv, a panel or a window.
//
// Availability follows `ActionCommands` (P1.7): under pure headless
// `nsh test` the module member is callable from the test file; under a native
// target it is not, so a caller checks [`bridgeAvailable`] and skips, exactly
// as `actionCommands.test.ts` does.

import { AudioSubParams } from "player-core";
import type {
  AvAction,
  AvActionReport,
  AvCommand,
  AvConfigureReport,
  AvPlanReport,
  AvSnapshot,
  ExecuteReport,
  ParametersBridge,
  ParametersCatalog,
  TrackSet,
} from "./types";

/** Whether this run can call the Rust module directly. */
export function bridgeAvailable(): boolean {
  try {
    AudioSubParams.defaults();
    return true;
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    if (message.includes("is not available in the test file under --target")) {
      return false;
    }
    throw error;
  }
}

/** Turn `(id, label)` pairs into the options a Select lists. */
function optionsOf(pairs: [string, string][] | undefined): TrackSet["audio"] {
  return (pairs ?? []).map((pair) => ({ id: String(pair[0]), label: String(pair[1]) }));
}

/** Parse a JSON string, or `null` when it is not JSON. */
function parseJson<T>(text: string): T | null {
  try {
    return JSON.parse(text) as T;
  } catch {
    return null;
  }
}

/** The failure envelope, if the module answered one. */
function failureOf(value: unknown): string | null {
  if (typeof value !== "object" || value === null) return "the module answered no object";
  const envelope = value as { ok?: unknown; error?: unknown };
  if (envelope.ok !== false) return null;
  return typeof envelope.error === "string" ? envelope.error : "the module refused the request";
}

/**
 * The real bridge: every call goes to `AudioSubParams`. The controller is
 * built on this, so the tests prove the real Rust planner and the real command
 * list; `execute` is the one call a test wraps with a recorder (there are no
 * sessions in a pure headless test).
 */
export function rustParametersBridge(): ParametersBridge {
  return {
    create(params: AvSnapshot): string {
      return AudioSubParams.create(JSON.stringify(params));
    },

    destroy(handle: string): void {
      AudioSubParams.destroy(handle);
    },

    state(handle: string): AvSnapshot | null {
      const raw = parseJson<unknown>(AudioSubParams.state(handle));
      if (failureOf(raw) !== null) return null;
      return raw as AvSnapshot;
    },

    action(handle: string, action: AvAction): AvActionReport {
      const raw = parseJson<AvActionReport>(AudioSubParams.action(handle, JSON.stringify(action)));
      return raw ?? { ok: false, error: "the module answered no JSON" };
    },

    configure(handle: string, config: unknown): AvConfigureReport | null {
      const parsed = parseJson<AvConfigureReport>(
        AudioSubParams.configure(handle, JSON.stringify(config ?? {})),
      );
      return parsed !== null && failureOf(parsed) === null ? parsed : null;
    },

    execute(sessionId: string, commands: AvCommand[]): ExecuteReport {
      const raw = parseJson<ExecuteReport>(
        AudioSubParams.execute(sessionId, JSON.stringify(commands)),
      );
      return raw ?? { ok: false, error: "the module answered no JSON" };
    },

    catalog(): ParametersCatalog {
      const raw = parseJson<ParametersCatalog>(AudioSubParams.catalog());
      if (raw === null) throw new Error("the audio/subtitle catalog could not be read");
      return raw;
    },

    parseTracks(trackListJson: string): TrackSet {
      // The Rust side answers `(id, label)` pairs; the panel wants objects.
      const raw = parseJson<{
        ok: boolean;
        audio?: [string, string][];
        subtitles?: [string, string][];
      }>(AudioSubParams.parseTracks(trackListJson));
      return {
        audio: optionsOf(raw?.audio),
        subtitles: optionsOf(raw?.subtitles),
      };
    },

    trackList(sessionId: string): string | null {
      const raw = parseJson<{ ok: boolean; tracks?: string }>(
        AudioSubParams.trackList(sessionId),
      );
      return raw?.ok === true && typeof raw.tracks === "string" ? raw.tracks : null;
    },

    resolvePlan(params: AvSnapshot, trackListJson: string): AvPlanReport {
      const raw = parseJson<AvPlanReport>(
        AudioSubParams.resolvePlan(JSON.stringify(params), trackListJson),
      );
      return raw ?? { ok: false, error: "the module answered no JSON" };
    },

    subtitleOptions(
      params: AvSnapshot,
      view: unknown,
      limits: unknown,
    ): { options: [string, string][]; codepage: string } {
      const raw = parseJson<{ ok: boolean; options?: [string, string][]; codepage?: string }>(
        AudioSubParams.subtitleOptions(
          JSON.stringify(params),
          JSON.stringify(view ?? null),
          JSON.stringify(limits ?? null),
        ),
      );
      return { options: raw?.options ?? [], codepage: raw?.codepage ?? "" };
    },
  };
}
