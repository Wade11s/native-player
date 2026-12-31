// The TSX side of `player-core`'s `ViewPlaybackParams` (P2.3, issue #18).
//
// The Rust module owns the parameters value, the validation, the one `vf`
// chain and the exact command list. This file is only the typed wrapper: JSON
// in, JSON out, and a parsed answer or `null` when the module refuses. Nothing
// here touches libmpv, a panel or a window.
//
// Availability follows `AudioSubParams` (#17): under pure headless `nsh test`
// the module member is callable; under a native target it is not, so callers
// check [`viewPlaybackAvailable`] and show the panel's note.

import { ViewPlaybackParams } from "player-core";
import type {
  ViewPlaybackBridge,
  ViewPlaybackCatalog,
  ViewPlaybackCommand,
  ViewPlaybackConfig,
  ViewPlaybackConfigureReport,
  ViewPlaybackExecuteReport,
  ViewPlaybackPasteReport,
  ViewPlaybackReport,
  ViewPlaybackSnapshot,
} from "./types";

/** Whether this run can call the Rust module directly. */
export function viewPlaybackAvailable(): boolean {
  try {
    ViewPlaybackParams.catalog();
    return true;
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    if (message.includes("is not available in the test file under --target")) {
      return false;
    }
    throw error;
  }
}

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
 * The real bridge: every call goes to `ViewPlaybackParams`. The controller is
 * built on this, so the tests prove the real Rust planner and the real command
 * list; `execute` is the one call a pure headless test wraps with a recorder
 * (there are no sessions in a pure headless run).
 */
export function rustViewPlaybackBridge(): ViewPlaybackBridge {
  return {
    create(params: unknown): string {
      return ViewPlaybackParams.create(JSON.stringify(params ?? {}));
    },

    destroy(handle: string): void {
      ViewPlaybackParams.destroy(handle);
    },

    state(handle: string): ViewPlaybackSnapshot | null {
      const raw = parseJson<unknown>(ViewPlaybackParams.state(handle));
      if (raw === null || failureOf(raw) !== null) return null;
      return raw as ViewPlaybackSnapshot;
    },

    action(handle: string, action: Record<string, unknown>): ViewPlaybackReport {
      const raw = parseJson<ViewPlaybackReport>(
        ViewPlaybackParams.action(handle, JSON.stringify(action)),
      );
      return raw ?? { ok: false, error: "the module answered no JSON" };
    },

    configure(handle: string, config: ViewPlaybackConfig): ViewPlaybackConfigureReport | null {
      const raw = parseJson<ViewPlaybackConfigureReport>(
        ViewPlaybackParams.configure(handle, JSON.stringify(config ?? {})),
      );
      return raw !== null && failureOf(raw) === null ? raw : null;
    },

    execute(sessionId: string, commands: ViewPlaybackCommand[]): ViewPlaybackExecuteReport {
      const raw = parseJson<ViewPlaybackExecuteReport>(
        ViewPlaybackParams.execute(sessionId, JSON.stringify(commands)),
      );
      return raw ?? { ok: false, error: "the module answered no JSON" };
    },

    catalog(): ViewPlaybackCatalog {
      const raw = parseJson<ViewPlaybackCatalog>(ViewPlaybackParams.catalog());
      if (raw === null) throw new Error("the view/playback catalog could not be read");
      return raw;
    },

    copyState(handle: string, groups: string[]) {
      const raw = parseJson<{ ok: boolean; payload?: unknown; error?: string }>(
        ViewPlaybackParams.copyState(handle, JSON.stringify(groups)),
      );
      return raw ?? { ok: false, error: "the module answered no JSON" };
    },

    pasteState(handle: string, payload: unknown, groups: string[]): ViewPlaybackPasteReport {
      const raw = parseJson<ViewPlaybackPasteReport>(
        ViewPlaybackParams.pasteState(handle, JSON.stringify(payload), JSON.stringify(groups)),
      );
      return raw ?? { ok: false, error: "the module answered no JSON" };
    },

    zoomStepped(scale: number, direction: number, percent: number, proportional: boolean): number {
      return ViewPlaybackParams.zoomStepped(scale, direction, percent, proportional);
    },

    seekText(stepMs: number): string {
      return ViewPlaybackParams.seekText(stepMs);
    },

    seekStepMs(seconds: number): number {
      return ViewPlaybackParams.seekStepMs(seconds);
    },

    goTo(text: string): [string, number] | null {
      const raw = parseJson<[string, number] | null>(ViewPlaybackParams.goTo(text));
      return raw;
    },

    loopText(timeMs: number | null): string {
      return ViewPlaybackParams.loopText(JSON.stringify(timeMs));
    },

    parseTime(text: string): number | null {
      return parseJson<number | null>(ViewPlaybackParams.parseTime(text));
    },

    pictureLabel(field: string): string {
      return ViewPlaybackParams.pictureLabel(field);
    },

    signed(value: number): string {
      return ViewPlaybackParams.signed(value);
    },

    cropMargins(ratio: string, frameWidth: number, frameHeight: number, transform: string) {
      const raw = parseJson<{ crop: [number, number, number, number]; crop_ratio: string }>(
        ViewPlaybackParams.cropMargins(ratio, frameWidth, frameHeight, transform),
      );
      return raw ?? { crop: [0, 0, 0, 0], crop_ratio: "" };
    },
  };
}

/** A readable one-line form of a command, for the diagnostics line. */
export function describeViewCommand(command: ViewPlaybackCommand): string {
  switch (command.op) {
    case "set":
      return `set ${command.name} ${command.value}`;
    case "command":
      return command.args.join(" ");
    case "rate":
      return `speed ${command.rate}`;
    case "transport":
      return command.what;
    case "end_action":
      return `end ${command.value}`;
    case "loop":
      return `loop ${command.startMs ?? "-"} ${command.endMs ?? "-"}`;
    case "clear_loop":
      return "loop off";
    default:
      return "unknown";
  }
}
