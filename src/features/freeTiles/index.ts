/** Free Tiles, Mosaic and Fit Shapes (P3.1, issue #25): the six grid modes,
 * the surface the tiles are dragged on, and the controller that owns a
 * layout. */
export {
  buildGridModeMenuItems,
  GRID_MODE_LABELS,
  GRID_MODES,
  gridModeItems,
  gridModeLabel,
  isGridMode,
  isTiledMode,
  TILE_OVERLAP_LABELS,
  TILE_SNAP_LABELS,
  TILE_SNAPS,
  type GridMode,
  type TileOverlap,
  type TileSnap,
} from "./gridModes";
export {
  createFreeTilesController,
  shouldAnimateTiles,
  TILE_MOVE_MS,
  type FreeTilesController,
  type FreeTilesControllerOptions,
} from "./freeTilesController";
export {
  createBridgeFreeTilesPort,
  handleAt,
  mosaicDragTiles,
} from "./freeTilesBridge";
export { createMemoryFreeTilesPort, MAX_SIZE_STEPS, MIN_CELL, SNAP_REACH } from "./memoryFreeTilesPort";
export {
  FreeTilesLayer,
  HANDLE_SIZE,
  TILE_HANDLES,
  type FreeTilesDragValue,
  type FreeTilesLayerProps,
} from "./FreeTilesLayer";
export { GridModeSelect, type GridModeSelectProps } from "./GridModeSelect";
export {
  FreeTilesPreview,
  PREVIEW_HEIGHT,
  PREVIEW_WIDTH,
  type FreeTilesPreviewProps,
} from "./FreeTilesPreviewScreen";
export type {
  Box,
  CreateLayoutRequest,
  DragView,
  FreeTilesAction,
  FreeTilesPort,
  FreeTilesSnapshot,
  GridStateJson,
  Guide,
  ModeLayout,
  ModesLayoutRequest,
  Rect,
} from "./types";
