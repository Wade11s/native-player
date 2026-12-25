// The Active Cell's visual indicator (P1.7, issue #13).
//
// Upstream shows the active cell with a border (`models/overlay_rules.py`
// `is_border`, `playlist/show_overlay_border`, and
// `widgets/video_overlay.py:1238-1240,1349-1355` draws it only for the active
// cell). NativePlayer draws it the same way: a restrained accent ring
// (`border-primary`, semantic token only) around the one cell the menus and
// transport keys act on, suppressed when the playlist setting
// `showOverlayBorder` is off.
//
// The frame is also the pointer's way into the Active Cell: a press anywhere
// in the cell that is not consumed by a control sets it (upstream's
// `update_active_pressed`). The shell wraps each grid cell:
//
// ```tsx
// <ActiveCellFrame cellId={cell.id}>
//   <VideoSurface … />
// </ActiveCellFrame>
// ```

import type { JSX } from "nsh";
import { View } from "nsh";
import { actionUiState, activeCellId, setActiveCell } from "../../runtime/activeCellStore";

/** What the frame needs. */
export interface ActiveCellFrameProps {
  /** The slot's stable id (also the grid's cell id). */
  cellId: string;
  /** The test id; defaults to `cell-<cellId>` (`testID`, so accessibility
   * identifiers and e2e locators find it too — see the #12 N-2 note). */
  testID?: string;
  /** The caller's layout classes (size, flex, margin). */
  class?: string;
  /** The cell's content. */
  children?: JSX.Element;
}

/**
 * Wraps a grid cell with the Active Cell indicator and the press that makes
 * it active.
 *
 * The class is computed inside the JSX expression, so reading
 * `activeCellId()` there makes the border re-style when the active cell
 * changes (NSH components run once; only bindings that read a changed signal
 * re-run).
 */
export function ActiveCellFrame(props: ActiveCellFrameProps) {
  const isActive = () => activeCellId() === props.cellId && actionUiState().showOverlayBorder;

  return (
    <View
      testID={props.testID ?? `cell-${props.cellId}`}
      class={`relative min-w-0 flex-1 overflow-hidden rounded-(--radius) border-2 transition-colors duration-150 ease-out motion-reduce:transition-none ${
        isActive() ? "border-primary" : "border-border"
      } ${props.class ?? ""}`}
      onPress={() => setActiveCell(props.cellId)}
    >
      {props.children}
    </View>
  );
}
