// The window feature's public surface: the controller the shell creates for
// its main window, and the pure policies it applies.
export {
  WindowController,
  type CursorInputs,
  type TitleCell,
  type TitleGrid,
  type WindowHandle,
} from "./windowController";
export {
  ALWAYS_ON_TOP_LEVEL,
  alwaysOnTopLevel,
  cellVisible,
  nextFullscreenMode,
  type PlaylistWindowState,
  type WindowStatePlan,
  windowStatePlan,
  windowStateToSave,
} from "./windowPolicy";
