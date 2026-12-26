// The Now Playing and media keys feature's public types (P2.7, issue #22).
//
// The Rust side (`player-core`'s `MediaSession` nshm) answers JSON envelopes;
// this file is the one place their shapes are named, so the bridge, the
// controller, the toggle, the preview and every test share one description.
//
// Three vocabularies are upstream's, verbatim (`gridplayer/utils/media_session.py`,
// `media_session_macos.py`):
//
// - the six media key strings (`"Toggle Media Play/Pause"`, `"Media Play"`, …),
//   which are what the keymap binds and what the system sends back;
// - the MediaPlayer command method names (`"togglePlayPauseCommand"`, …), which
//   the native adapter registers handler blocks on;
// - the numeric values: `MPNowPlayingInfoMediaTypeVideo = 2` and
//   `MPNowPlayingPlaybackStatePlaying/Paused/Stopped = 1/2/3`, verified in the
//   macOS SDK's `MediaPlayer.framework/Headers` (ADR 0018).
//
// The effects the controller emits are the shell's work list. They name engine
// calls, never Objective-C: a system callback must not touch the player.

/** The six media keys, as the keymap spells them. */
export type MediaKey =
  | "Toggle Media Play/Pause"
  | "Media Play"
  | "Media Pause"
  | "Media Stop"
  | "Media Next"
  | "Media Previous";

/** Upstream's `MEDIA_KEYS`, in order. */
export const MEDIA_KEYS: readonly MediaKey[] = [
  "Toggle Media Play/Pause",
  "Media Play",
  "Media Pause",
  "Media Stop",
  "Media Next",
  "Media Previous",
];

/** The play/pause key's keymap name. */
export const KEY_PLAY_PAUSE: MediaKey = "Toggle Media Play/Pause";
/** The play key's keymap name. */
export const KEY_PLAY: MediaKey = "Media Play";
/** The pause key's keymap name. */
export const KEY_PAUSE: MediaKey = "Media Pause";
/** The stop key's keymap name. */
export const KEY_STOP: MediaKey = "Media Stop";
/** The next-track key's keymap name. */
export const KEY_NEXT: MediaKey = "Media Next";
/** The previous-track key's keymap name. */
export const KEY_PREVIOUS: MediaKey = "Media Previous";

/** Upstream's `PlaybackStatus` member names (the oracle spells them so). */
export type PlaybackStatusName = "PLAYING" | "PAUSED" | "STOPPED";

/** `MPNowPlayingInfoMediaTypeVideo`. */
export const MEDIA_TYPE_VIDEO = 2;

/** `MPNowPlayingPlaybackStatePlaying`, `Paused`, `Stopped`. */
export const STATE_PLAYING = 1;
/** `MPNowPlayingPlaybackStatePaused`. */
export const STATE_PAUSED = 2;
/** `MPNowPlayingPlaybackStateStopped`. */
export const STATE_STOPPED = 3;

/** `MPRemoteCommandHandlerStatusSuccess` — upstream's `_HANDLED`. */
export const HANDLED = 0;
/** `MPRemoteCommandHandlerStatusNoSuchContent`. */
export const NO_SUCH_CONTENT = 100;
/** `MPRemoteCommandHandlerStatusCommandFailed`. */
export const COMMAND_FAILED = 200;

/** How often the session refreshes while active (`REFRESH_MS`): 1 Hz. */
export const REFRESH_MS = 1000;

/** The remote commands a session enables (upstream's six, in its order). */
export type RemoteCommandName =
  | "togglePlayPauseCommand"
  | "playCommand"
  | "pauseCommand"
  | "stopCommand"
  | "nextTrackCommand"
  | "previousTrackCommand";

/** The scrub command issue #22 enables while a cell can seek. */
export const CHANGE_POSITION_COMMAND = "changePlaybackPositionCommand";

/** Which cells the shell's default media-key map acts on. */
export type MediaKeyTargetPolicy = "active" | "all";

/** One cell, as the session sees it (Rust `CellMediaInfo`). */
export interface CellMediaInfoInput {
  /** The cell's id. */
  id: string;
  /** The user's title (`""` when it has none). */
  title?: string;
  /** The file's name. */
  uriName?: string;
  /** The duration, milliseconds, when known. */
  durationMs?: number | null;
  /** The position, milliseconds. */
  positionMs?: number;
  /** The playback rate. */
  rate?: number;
  /** Whether the cell is paused. */
  isPaused?: boolean;
  /** Whether a file is loaded. */
  isLoaded?: boolean;
  /** Whether the cell can seek. */
  isSeekable?: boolean;
}

/** The player facts a context carries (`MediaSession.set_context`). */
export interface MediaSessionContextInput {
  /** The open cells, in `video_blocks` order. */
  cells?: readonly CellMediaInfoInput[];
  /** The active cell's id. */
  activeCellId?: string | null;
  /** Whether any cell is playing (`bool(video_blocks.unpaused)`). */
  anyUnpaused?: boolean;
  /** Whether Single Mode is on. */
  isSingleMode?: boolean;
  /** The cell Single Mode shows big. */
  bigCellId?: string | null;
  /** Whether the window is away. */
  isWindowAway?: boolean;
  /** The saved playlist's path. */
  savedPlaylistPath?: string | null;
  /** Action ids that cannot run right now. */
  unavailableActions?: readonly string[];
  /**
   * The resolved media-key bindings, replacing the session's configured map
   * (a shell that resolves the user's keymap itself passes this; otherwise the
   * bridge's default table and overrides apply).
   */
  mediaKeyMap?: Record<string, string | null>;
}

/** The Now Playing dictionary as the snapshot reports it. */
export interface NowPlayingInfoView {
  /** `MPMediaItemPropertyTitle`. */
  title: string;
  /** `MPNowPlayingInfoPropertyMediaType` (always `2`). */
  mediaType: number;
  /** `MPMediaItemPropertyPlaybackDuration`, seconds, when known. */
  durationSeconds: number | null;
  /** `MPNowPlayingInfoPropertyElapsedPlaybackTime`, seconds. */
  elapsedSeconds: number | null;
  /** `MPNowPlayingInfoPropertyPlaybackRate` (`0` paused). */
  playbackRate: number | null;
}

/** The state the session last told the system (Rust `MediaState`). */
export interface MediaStateView {
  /** Upstream's `PlaybackStatus` member name. */
  status: PlaybackStatusName;
  /** The title Control Center shows. */
  title: string;
  /** The media keys with something to do. */
  keys: readonly MediaKey[];
}

/** The profile in force. */
export interface MediaSessionConfigView {
  /** Whether `changePlaybackPositionCommand` is enabled/handled. */
  positionScrubbingEnabled: boolean;
  /** Whether the dictionary carries duration/elapsed/rate. */
  includeProgressMetadata: boolean;
}

/** What the bridge answers for a session (`MediaSession.snapshot`). */
export interface MediaSessionSnapshot {
  /** Whether a session exists (the setting is on and the platform has one). */
  sessionActive: boolean;
  /** Whether the 1 Hz refresh should run: the shell's pump gate. */
  timerActive: boolean;
  /** The refresh interval, milliseconds (`1000`). */
  timerIntervalMs: number;
  /** The media keys whose command is enabled, sorted. */
  enabledKeys: readonly MediaKey[];
  /** The dictionary, `null` when released. */
  nowPlayingInfo: NowPlayingInfoView | null;
  /** `MPNowPlayingPlaybackState`, `null` with no session. */
  playbackState: number | null;
  /** Registered command targets (six while a session is active). */
  targets: number;
  /** Unused commands that are enabled: always `0`. */
  unusedCommandsEnabled: number;
  /** The state last pushed, `null` after a release. */
  mediaState: MediaStateView | null;
  /** The profile the handle runs. */
  config: MediaSessionConfigView;
}

/** A player effect the shell must apply. */
export type MediaSessionEffect =
  | { readonly kind: "triggerAction"; readonly actionId: string }
  | { readonly kind: "forgetMinimizePause" }
  | { readonly kind: "activateWindow" }
  | {
      readonly kind: "seekAbsolute";
      readonly cellId: string;
      readonly positionMs: number;
    };

/** A push answer: what the session looks like and what the shell must run. */
export interface MediaSessionResult {
  /** The snapshot after the call. */
  snapshot: MediaSessionSnapshot;
  /** The player effects, in the order the session asked for them. */
  effects: readonly MediaSessionEffect[];
}

/** A remote command's answer: the push, plus the handler status. */
export interface MediaSessionCommandResult extends MediaSessionResult {
  /** `MPRemoteCommandHandlerStatus` (`0` success, `100` no content, `200` failed). */
  status: number;
}

/** A poll answer: the statuses of the events it drained. */
export interface MediaSessionPollResult extends MediaSessionResult {
  /** One handler status per drained event, in order. */
  statuses: readonly number[];
}

/** What `create` answers. */
export interface MediaSessionCreated extends MediaSessionResult {
  /** The handle every other call needs. */
  handle: string;
}

/** What `create` may configure (the shell's defaults + the settings toggle). */
export interface MediaSessionCreateConfig {
  /** `"nativePlayer"` (default: scrubber + progress keys) or `"upstreamParity"`. */
  profile?: "nativePlayer" | "upstreamParity";
  /** Override the profile's scrub-command choice. */
  positionScrubbingEnabled?: boolean;
  /** Override the profile's progress-dictionary choice. */
  includeProgressMetadata?: boolean;
  /** Which cells the default media-key map acts on (`"active"` default). */
  targetPolicy?: MediaKeyTargetPolicy;
  /** The user's media-key overrides: an action id, or `null` to clear a key. */
  mediaKeyOverrides?: Record<string, string | null>;
  /** Start with the session on (persisted in `media-session.json`). */
  mediaKeysBackground?: boolean;
  /** Where the toggle is persisted; omit to keep it in memory (tests). */
  dataDir?: string;
  /** An initial player context. */
  context?: MediaSessionContextInput;
}

/** The port the controller drives: Rust in production, a fake in tests. */
export interface MediaSessionPort {
  /** Create a session on the safe in-memory host (tests, previews). */
  create(config: MediaSessionCreateConfig): MediaSessionCreated;
  /** Create a session on the real macOS Now Playing center (production only). */
  createNative?(config: MediaSessionCreateConfig): MediaSessionCreated;
  /** Replace the player facts; does not push them to the system. */
  setContext(handle: string, context: MediaSessionContextInput): MediaSessionSnapshot;
  /** Push the state if it changed; drains nothing. */
  refresh(handle: string): MediaSessionResult;
  /** Turn the session on/off (the settings toggle). */
  setEnabled(handle: string, enabled: boolean): MediaSessionResult;
  /** Handle one remote command (`pauseCommand`, or a media key string). */
  handleCommand(
    handle: string,
    command: string,
    positionTimeSeconds?: number | null,
  ): MediaSessionCommandResult;
  /** Drain the system's pending remote events (native handles) and effects. */
  poll(handle: string): MediaSessionPollResult;
  /** Ask the window to come back. */
  raiseWindow(handle: string): MediaSessionResult;
  /** The current snapshot. */
  snapshot(handle: string): MediaSessionSnapshot;
  /** Close the handle (idempotent). */
  destroy(handle: string): boolean;
  /** How many handles the port holds (the leak check), when it can say. */
  count?(): number;
}

/**
 * Upstream's label for the setting (`SettingsDialog`'s
 * `"Control playback with media keys globally"`,
 * `gridplayer/params/settings_fields/general.py:84`).
 */
export const MEDIA_KEYS_LABEL = "Control playback with media keys globally";

/** `"Videos: 1,234"` — upstream's English `count_txt` title (`f"{n:,}"`). */
export function formatVideoCount(count: number): string {
  const digits = String(Math.max(0, Math.trunc(count)));
  let grouped = "";
  for (let index = 0; index < digits.length; index += 1) {
    if (index > 0 && (digits.length - index) % 3 === 0) {
      grouped += ",";
    }
    grouped += digits[index];
  }
  return `Videos: ${grouped}`;
}
