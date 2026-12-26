// The Now Playing and media keys feature's public surface (P2.7, issue #22).
//
// The shell composes two things from here (ADR 0018 has the exact `App.tsx`
// snippet):
//
// ```tsx
// const media = createMediaSessionController({
//   port: createRustMediaSessionPort(),
//   native: true,                          // the real Now Playing center
//   config: { dataDir, targetPolicy: "active" },
//   applyEffect: (effect) => {
//     if (effect.kind === "triggerAction") dispatchAction(effect.actionId, actionContext);
//     else if (effect.kind === "seekAbsolute") engineCommands.seekAbsolute(effect.cellId, effect.positionMs);
//     else if (effect.kind === "forgetMinimizePause") PlayerEngine.forgetMinimizePause();
//     else engineCommands.activate();
//   },
// });
// // once a second while the session is active (Rust dedupes equal states):
// setInterval(() => { media.refresh(); media.tick(); }, media.refreshIntervalMs);
// // on unmount / `Application.on("quit", …)`: media.dispose();
// <MediaSessionToggle enabled={media.isEnabled()} onChange={({ checked }) => media.setEnabled(checked)} />
// ```
//
// `MediaSessionPreview.tsx` is the headless stage the tests mount; it is not an
// app screen.

export {
  createRustMediaSessionPort,
  type MediaSessionModule,
} from "./mediaSessionBridge";
export {
  createMediaSessionController,
  type MediaSessionController,
  type MediaSessionControllerDeps,
} from "./mediaSessionController";
export { MediaSessionToggle, type MediaSessionToggleProps } from "./MediaSessionToggle";
export { formatVideoCount, MEDIA_KEYS_LABEL } from "./types";
export type {
  CellMediaInfoInput,
  MediaKey,
  MediaKeyTargetPolicy,
  MediaSessionCommandResult,
  MediaSessionConfigView,
  MediaSessionContextInput,
  MediaSessionCreateConfig,
  MediaSessionCreated,
  MediaSessionEffect,
  MediaSessionPollResult,
  MediaSessionPort,
  MediaSessionResult,
  MediaSessionSnapshot,
  MediaStateView,
  NowPlayingInfoView,
  PlaybackStatusName,
  RemoteCommandName,
} from "./types";
export {
  CHANGE_POSITION_COMMAND,
  COMMAND_FAILED,
  HANDLED,
  KEY_NEXT,
  KEY_PAUSE,
  KEY_PLAY,
  KEY_PLAY_PAUSE,
  KEY_PREVIOUS,
  KEY_STOP,
  MEDIA_KEYS,
  MEDIA_TYPE_VIDEO,
  NO_SUCH_CONTENT,
  REFRESH_MS,
  STATE_PAUSED,
  STATE_PLAYING,
  STATE_STOPPED,
} from "./types";
