// The Parameters feature's public surface (P2.2 #17, P2.3 #18).
//
// The shell imports from here only: the controller factory, the production
// window, the intents it spreads into `ActionRoot`, and the bridge's
// availability probe. Nothing in `src/runtime/`, `src/features/overlay/` or
// `App.tsx` changes in this issue; Audio/Subtitles wiring is in ADR `0013`, View/Playback in ADR `0014`.

export { AudioTab } from "./AudioTab";
export { bridgeAvailable, rustParametersBridge } from "./audioSubBridge";
export { CropRatioDialog } from "./CropRatioDialog";
export { ParametersPanelContent } from "./ParametersPanelContent";
export { PlaybackTab } from "./PlaybackTab";
export { ViewTab } from "./ViewTab";
export {
  describeViewCommand,
  rustViewPlaybackBridge,
  viewPlaybackAvailable,
} from "./viewPlaybackBridge";
export {
  createViewPlaybackController,
  type ViewPlaybackController,
  type ViewPlaybackDeps,
} from "./viewPlaybackController";
export { ParametersWindow } from "./ParametersWindow";
export { SubtitlesTab } from "./SubtitlesTab";
export {
  audioSelectValue,
  createParametersController,
  defaultParams,
  describeCommand,
  subtitleSelectValue,
  type ParametersController,
  type ParametersContext,
  type ParametersDeps,
  type ParametersTargets,
} from "./parametersController";
export {
  createParametersActionIntents,
  tabForContext,
  type ParametersIntentDeps,
} from "./intents";
export { PARAMETERS_LABELS } from "./labels";
export type {
  AudioEffects,
  AudioSelection,
  AvAction,
  AvActionReport,
  AvCommand,
  AvSnapshot,
  ExecuteReport,
  ParametersBridge,
  ParametersCatalog,
  ParametersViewState,
  ScopeMode,
  SubtitleSelection,
  SubtitleStyle,
  TabId,
  TrackOption,
  TrackSet,
} from "./types";
