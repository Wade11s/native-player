// The Decoding feature's public surface (P2.8, issue #23).
//
// The shell mounts `<DecodeSettingsSection>` with a controller it builds from
// three ports (`bridge.ts` over `player-core`'s `Decoding`, a settings port
// over `SettingsStore`, and a session driver over the open cells). Nothing in
// `src/features/settings/` or `src/features/parameters/` is edited: ADR `0023`
// §6 carries the wiring snippet, so the panel can be placed in the Settings
// window's Playback/Decoding area when that shell change is scheduled.

export { DecodeSettingsSection, ReloadAllButton, reloadStatusText, type DecodeTranslate } from "./DecodeSettingsSection";
export {
  createDecodeController,
  INITIAL_DECODE_STATE,
  type DecodeController,
  type DecodeControllerDeps,
} from "./controller";
export { createRustDecodingBridge, decodingAvailable, type DecodingModule } from "./bridge";
export { MemoryDecodeSettings, MemorySessionDriver } from "./memoryPort";
export * from "./types";
