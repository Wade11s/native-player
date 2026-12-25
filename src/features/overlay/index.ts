/** The cell overlay (P1.6, issue #12): the adaptive overlay, its controller
 * and its input model, as one barrel for the shell.
 *
 * Test ids: every layer names itself `<base>-<cell>` (`overlay-chrome-a`,
 * `mark-loud-a`, `overlay-line-a`, `overlay-loading-a`, `overlay-error-a`,
 * `overlay-notice-a`, `overlay-seek-a`) so a grid of cells can be read apart;
 * without a cell id the base stands alone. */
export { cellTestId } from "./testIds";
export {
  CellOverlay,
  asNumber,
  seekCommitChanged,
  seekPreviewChanged,
  volumeChanged,
  type CellOverlayProps,
} from "./CellOverlay";
export {
  OverlayLine,
  OverlayMarks,
  lineWidth,
  markLabel,
  type OverlayLineProps,
  type OverlayMarksProps,
} from "./OverlayMarks";
export {
  OverlayError,
  OverlayLoading,
  OverlayNotice,
  isWaitingState,
  type OverlayStatusProps,
} from "./OverlayStatus";
export {
  EMPTY_CELL_STATE,
  createCellOverlayController,
  type CellInputSettings,
  type CellOverlayActions,
  type CellOverlayController,
  type CellOverlayControllerOptions,
  type CellOverlayState,
  type TierView,
} from "./cellOverlayController";
export {
  DOUBLE_CLICK_WINDOW_MS,
  createClickTimer,
  type ClickTimer,
  type ClickTimerOptions,
} from "./clickTimer";
export {
  MAX_ZOOM,
  MIN_ZOOM,
  ZOOM_PROPORTIONAL,
  ZOOM_STEP_PERCENT,
  clampVolumePercent,
  isNewScrubPreview,
  seekMsForPercent,
  zoomStepped,
  type Point,
} from "./cellInput";
export {
  DEFAULT_RULES,
  DEFAULT_SETTINGS,
  INITIAL_OVERLAY_STATE,
  defaultRules,
  describe,
  isMouseEventEnabled,
  layoutFor,
  mouseAction,
  mouseBindings,
  opacityOf,
  overlayFromLegacy,
  overlayTrace,
  progressTxt,
  reduceOverlay,
  reduceStall,
  rulesFromSettings,
  settingKeys,
  timeTxt,
  wheelNotches,
  type Answer,
  type CellMarkState,
  type HeldModifiersInput,
  type LayoutAnswer,
  type MouseAction,
  type MouseGuards,
  type OverlayMarkKind,
  type OverlayModeKind,
  type OverlayPartKind,
  type OverlayRules,
  type OverlaySettingsInput,
  type OverlayShowKind,
  type OverlayState,
  type OverlayTierKind,
  type StallState,
  type StatusMark,
  type TraceAnswer,
  type TraceState,
  type WheelDirection,
  type WheelNotchState,
  type WheelNotches,
} from "./overlayBridge";
