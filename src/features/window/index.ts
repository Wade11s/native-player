// The window feature's public surface: the controller the shell creates for
// its main window, and the pure policies it applies.
export {
  WindowController,
  type CursorInputs,
  type TitleCell,
  type TitleGrid,
  type WindowControllerOptions,
  type WindowHandle,
} from "./windowController";
export {
  ALWAYS_ON_TOP_LEVEL,
  alwaysOnTopLevel,
  cellVisible,
  countOwnedInRoster,
  nextFullscreenMode,
  type PlaylistWindowState,
  type WindowStatePlan,
  type WindowedMode,
  windowStatePlan,
  windowStateToSave,
  windowedModeOf,
} from "./windowPolicy";
