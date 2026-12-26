// The bridge to `player-core`'s `MediaSession` module (P2.7, issue #22).
//
// [`createRustMediaSessionPort`] turns the module's JSON envelopes into the
// typed [`MediaSessionPort`] the controller uses. It takes the module as an
// argument (defaulting to the real `player-core` export), so a test passes a
// recording object and proves the exact call sequence and the envelope parsing
// with no native module, no session and no Objective-C object — the same shape
// issue #15's settings bridge and issue #16's loop bridge use.
//
// The module is imported at the top level, as those bridges do: the import
// never touches MediaPlayer, and nothing here runs at import time.
//
// `create` builds the **in-memory** host; `createNative` (macOS only) is the
// production path that binds the real Now Playing center, and it is never
// called by a test — that would take the machine's media keys (ADR 0018).
//
// A refusal (`{"ok": false, "error": …}`) throws an `Error` with the bridge's
// own message; the controller turns it into its `notice`, and an unknown handle
// or a malformed config is something a caller must see rather than swallow.

import { MediaSession } from "player-core";

import {
  MEDIA_KEYS,
  type MediaKey,
  type MediaSessionCommandResult,
  type MediaSessionCreateConfig,
  type MediaSessionCreated,
  type MediaSessionEffect,
  type MediaSessionPollResult,
  type MediaSessionPort,
  type MediaSessionResult,
  type MediaSessionSnapshot,
  type MediaStateView,
  type NowPlayingInfoView,
  type PlaybackStatusName,
} from "./types";

/** The `player-core` `MediaSession` members this bridge uses, as plain signatures. */
export interface MediaSessionModule {
  create(configJson: string): string;
  createNative(configJson: string): string;
  setContext(handle: string, contextJson: string): string;
  refresh(handle: string): string;
  setEnabled(handle: string, enabled: boolean): string;
  handleCommand(handle: string, command: string, positionTime?: number | null): string;
  poll(handle: string): string;
  raiseWindow(handle: string): string;
  snapshot(handle: string): string;
  count(): number;
  destroy(handle: string): boolean;
}

/** One parsed envelope: `ok` and the object's own fields. */
type Envelope = { ok: true; [key: string]: unknown } | { ok: false; error?: unknown };

/** Parse an envelope, throwing the bridge's message on a refusal. */
function parse(answer: string): Extract<Envelope, { ok: true }> {
  let envelope: Envelope;
  try {
    envelope = JSON.parse(answer) as Envelope;
  } catch (error) {
    throw new Error(`the media session bridge answered unreadable JSON: ${String(error)}`);
  }
  if (envelope.ok !== true) {
    const message =
      typeof envelope.error === "string"
        ? envelope.error
        : "the media session bridge refused the call";
    throw new Error(message);
  }
  return envelope;
}

function asBoolean(value: unknown, what: string): boolean {
  if (typeof value !== "boolean") {
    throw new Error(`${what} is not a boolean: ${String(value)}`);
  }
  return value;
}

function asNumber(value: unknown, what: string): number {
  if (typeof value !== "number" || !Number.isFinite(value)) {
    throw new Error(`${what} is not a number: ${String(value)}`);
  }
  return value;
}

function asNumberOrNull(value: unknown, what: string): number | null {
  return value === null || value === undefined ? null : asNumber(value, what);
}

function asString(value: unknown, what: string): string {
  if (typeof value !== "string") {
    throw new Error(`${what} is not a string: ${String(value)}`);
  }
  return value;
}

function asMediaKey(value: unknown): MediaKey {
  const key = asString(value, "a media key");
  if (!(MEDIA_KEYS as readonly string[]).includes(key)) {
    throw new Error(`\`${key}\` is not one of the six media keys`);
  }
  return key as MediaKey;
}

const STATUSES: readonly PlaybackStatusName[] = ["PLAYING", "PAUSED", "STOPPED"];

function asSnapshot(value: unknown): MediaSessionSnapshot {
  if (typeof value !== "object" || value === null) {
    throw new Error("the media session snapshot is not an object");
  }
  const object = value as Record<string, unknown>;

  const enabledKeys = Array.isArray(object.enabledKeys)
    ? object.enabledKeys.map(asMediaKey)
    : (() => {
        throw new Error("enabledKeys is not an array");
      })();

  const info = object.nowPlayingInfo;
  let nowPlayingInfo: NowPlayingInfoView | null = null;
  if (info !== null && info !== undefined) {
    if (typeof info !== "object") {
      throw new Error("nowPlayingInfo is neither null nor an object");
    }
    const dict = info as Record<string, unknown>;
    nowPlayingInfo = {
      title: asString(dict.title, "nowPlayingInfo.title"),
      mediaType: asNumber(dict.mediaType, "nowPlayingInfo.mediaType"),
      durationSeconds: asNumberOrNull(dict.durationSeconds, "nowPlayingInfo.durationSeconds"),
      elapsedSeconds: asNumberOrNull(dict.elapsedSeconds, "nowPlayingInfo.elapsedSeconds"),
      playbackRate: asNumberOrNull(dict.playbackRate, "nowPlayingInfo.playbackRate"),
    };
  }

  const state = object.mediaState;
  let mediaState: MediaStateView | null = null;
  if (state !== null && state !== undefined) {
    if (typeof state !== "object") {
      throw new Error("mediaState is neither null nor an object");
    }
    const view = state as Record<string, unknown>;
    const status = asString(view.status, "mediaState.status");
    if (!(STATUSES as readonly string[]).includes(status)) {
      throw new Error(`\`${status}\` is not a playback status`);
    }
    mediaState = {
      status: status as PlaybackStatusName,
      title: asString(view.title, "mediaState.title"),
      keys: Array.isArray(view.keys) ? view.keys.map(asMediaKey) : [],
    };
  }

  const config = object.config;
  if (typeof config !== "object" || config === null) {
    throw new Error("the media session config is not an object");
  }
  const profile = config as Record<string, unknown>;

  return {
    sessionActive: asBoolean(object.sessionActive, "sessionActive"),
    timerActive: asBoolean(object.timerActive, "timerActive"),
    timerIntervalMs: asNumber(object.timerIntervalMs, "timerIntervalMs"),
    enabledKeys,
    nowPlayingInfo,
    playbackState: asNumberOrNull(object.playbackState, "playbackState"),
    targets: asNumber(object.targets, "targets"),
    unusedCommandsEnabled: asNumber(object.unusedCommandsEnabled, "unusedCommandsEnabled"),
    mediaState,
    config: {
      positionScrubbingEnabled: asBoolean(
        profile.positionScrubbingEnabled,
        "config.positionScrubbingEnabled",
      ),
      includeProgressMetadata: asBoolean(
        profile.includeProgressMetadata,
        "config.includeProgressMetadata",
      ),
    },
  };
}

function asEffect(value: unknown): MediaSessionEffect {
  if (typeof value !== "object" || value === null) {
    throw new Error("a media session effect is not an object");
  }
  const effect = value as Record<string, unknown>;
  switch (effect.kind) {
    case "triggerAction":
      return { kind: "triggerAction", actionId: asString(effect.actionId, "effect.actionId") };
    case "forgetMinimizePause":
      return { kind: "forgetMinimizePause" };
    case "activateWindow":
      return { kind: "activateWindow" };
    case "seekAbsolute":
      return {
        kind: "seekAbsolute",
        cellId: asString(effect.cellId, "effect.cellId"),
        positionMs: asNumber(effect.positionMs, "effect.positionMs"),
      };
    default:
      throw new Error(`\`${String(effect.kind)}\` is not a media session effect`);
  }
}

function asEffects(value: unknown): MediaSessionEffect[] {
  if (!Array.isArray(value)) {
    throw new Error("the media session effects are not an array");
  }
  return value.map(asEffect);
}

function asResult(envelope: Extract<Envelope, { ok: true }>): MediaSessionResult {
  const snapshot = asSnapshot(envelope.snapshot);
  return { snapshot, effects: asEffects(envelope.effects ?? []) };
}

/** The production port: the real module, translated. */
export function createRustMediaSessionPort(
  module: MediaSessionModule = MediaSession,
): MediaSessionPort {
  const created = (answer: string): MediaSessionCreated => {
    const envelope = parse(answer);
    return { ...asResult(envelope), handle: asString(envelope.handle, "handle") };
  };

  return {
    create(config: MediaSessionCreateConfig): MediaSessionCreated {
      return created(module.create(JSON.stringify(config)));
    },

    createNative(config: MediaSessionCreateConfig): MediaSessionCreated {
      return created(module.createNative(JSON.stringify(config)));
    },

    setContext(handle, context) {
      const envelope = parse(module.setContext(handle, JSON.stringify(context)));
      return asSnapshot(envelope.snapshot);
    },

    refresh(handle) {
      return asResult(parse(module.refresh(handle)));
    },

    setEnabled(handle, enabled) {
      return asResult(parse(module.setEnabled(handle, enabled)));
    },

    handleCommand(handle, command, positionTimeSeconds): MediaSessionCommandResult {
      const envelope = parse(module.handleCommand(handle, command, positionTimeSeconds ?? null));
      return { ...asResult(envelope), status: asNumber(envelope.status, "status") };
    },

    poll(handle): MediaSessionPollResult {
      const envelope = parse(module.poll(handle));
      const statuses = Array.isArray(envelope.statuses)
        ? envelope.statuses.map((status) => asNumber(status, "a poll status"))
        : [];
      return { ...asResult(envelope), statuses };
    },

    raiseWindow(handle) {
      return asResult(parse(module.raiseWindow(handle)));
    },

    snapshot(handle): MediaSessionSnapshot {
      const envelope = parse(module.snapshot(handle));
      return asSnapshot(envelope.snapshot);
    },

    destroy(handle) {
      return module.destroy(handle);
    },

    count() {
      return module.count();
    },
  };
}
