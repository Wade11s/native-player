/** Grid templates and grid structure editing (P3.2, issue #26). */
export {
  createGridTemplatesController,
  placesOf,
  shouldAnimateTemplate,
  TEMPLATE_MOVE_MS,
  templateAnimation,
  type GridTemplatesController,
  type GridTemplatesControllerOptions,
} from "./gridTemplateController";
export {
  createRustGridTemplatePort,
  refusalText,
  type GridTemplatePort,
  type GridTemplatesModule,
  type SpanAnswer,
  type TemplateNameAnswer,
  type TemplateRequest,
} from "./gridTemplateBridge";
export {
  GRID_ACTIONS,
  gridAction,
  gridDefaultBindings,
  isPreset,
  type GridActionDef,
  type GridActionState,
} from "./gridTemplateActions";
export {
  cellSizeMenu,
  deleteTemplateMenu,
  editGridMenu,
  fixedGridMenu,
  isMergeable,
  menuState,
  ownTemplateIcon,
  presetIcon,
  SIZE_PRESETS,
  type GridMenuItem,
} from "./gridTemplateMenus";
export {
  cellsOf,
  gridSize,
  isPresetShape,
  isSplittable,
  MAX_TEMPLATE_NAME_LEN,
  mergeSpan,
  placedVideos,
  renameTemplate,
  stepSpans,
  STEP_DELTAS,
  templatePlaces,
  templateSummary,
  validateTemplateName,
  videoAt,
  type NameCheck,
} from "./gridStructure";
export { GridEditBar, clampCrop, type GridEditBarProps, type GridLookSettings } from "./GridEditBar";
export {
  GridTemplateManagerDialog,
  ownRows,
  type GridTemplateManagerDialogProps,
  type OwnTemplateRow,
} from "./GridTemplateManagerDialog";
export type {
  BuiltInTemplate,
  CellStep,
  ConfirmPrompt,
  GridCellJson,
  GridCommandResult,
  GridSession,
  GridStateJson,
  GridStateView,
  GridTemplateShape,
  MergeDirection,
  OwnTemplate,
  PlaylistSettingValue,
  TemplateMenuItem,
  TraceEventJson,
} from "./types";
