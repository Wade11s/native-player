// The Parameters feature's public surface (P2.2, issue #17).
//
// The shell imports from here only: the controller factory, the production
// window, the intents it spreads into `ActionRoot`, and the bridge's
// availability probe. Nothing in `src/runtime/`, `src/features/overlay/` or
// `App.tsx` changes in this issue; the wiring snippet is in ADR `0013`.

export { AudioTab } from "./AudioTab";
export { bridgeAvailable, rustParametersBridge } from "./audioSubBridge";
export { ParametersPanelContent } from "./ParametersPanelContent";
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
