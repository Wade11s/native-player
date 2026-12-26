// The grid-template controller (P3.2, issue #26).
//
// One reactive store over a [`GridTemplatePort`]: the session as a signal, what
// the grid is (from the port's own snapshot), the last notice, the last closed
// videos and the busy flag. Every command goes through the port, so the rules
// run in Rust (or in a test's port) and this file only keeps the answer.
//
// Three rules this file owns, and they are the reason it exists at all:
//
// 1. **A question is asked, then the same command is run again.** A command
//    that needs a confirmation answers `pending` and applies nothing; the
//    controller shows it (`showAlert`, or the test's own `confirm`) and re-runs
//    the command with the answer. Nothing is ever half-applied while a dialog
//    is up, and Cancel leaves the grid, the videos and the settings exactly as
//    they were.
// 2. **The shell's side effects are the shell's.** Closed videos, the
//    playlist's own values and the templates are handed to the callbacks the
//    shell passed; the controller never closes a session or writes a setting
//    itself.
// 3. **Removing a row or a column offers the prompt.** Upstream's menu item is
//    *disabled* when a removal would close a video (`can_resize_fixed_grid`),
//    and its size dialog instead runs `_resize_fixed`, which asks. This
//    controller does both: `canResize(rows, cols)` answers upstream's
//    enablement for a menu that wants it, and `removeRow()`/`removeColumn()` run
//    the asking path so a button that says "Remove Row" can say why it closed a
//    video instead of silently doing nothing. ADR `0025` records the choice.

import { reduceMotion as nshReduceMotion, signal, type Accessor } from "nsh";

import { showAlert } from "../../ui";
import {
  mergeSpan,
  gridSize,
  isSplittable,
  renameTemplate,
  stepSpans,
  templatePlaces,
  validateTemplateName,
} from "./gridStructure";
import { createRustGridTemplatePort, refusalText, type GridTemplatePort } from "./gridTemplateBridge";
import type {
  BuiltInTemplate,
  CellStep,
  ConfirmPrompt,
  GridCommandResult,
  GridSession,
  GridStateView,
  GridTemplateShape,
  MergeDirection,
  OwnTemplate,
  PlaylistSettingValue,
} from "./types";

/** The motion token a template's cells rearrange over, in milliseconds. */
export const TEMPLATE_MOVE_MS = 240;

/** Whether the cells should animate into their new places. */
export function shouldAnimateTemplate(reduceMotion: boolean): boolean {
  return !reduceMotion;
}

/** What the controller needs. */
export interface GridTemplatesControllerOptions {
  /** The rules: the compiled Rust module, or a test's port. */
  port?: GridTemplatePort;
  /** The session to start from: the layout's grid state, the open videos, the
   * templates the shell loaded from `player/grid_templates`. */
  session: GridSession;
  /** Ask the user. Defaults to this app's own system alert (`showAlert`),
   * whose `confirmed` is the answer. */
  confirm?: (prompt: ConfirmPrompt) => Promise<boolean>;
  /** The templates the user now has: the shell stores them under
   * `player/grid_templates`. */
  onTemplates?: (templates: OwnTemplate[]) => void;
  /** The playlist's own values to save (`playlist/grid_rows`, …). */
  onPlaylistSettings?: (settings: PlaylistSettingValue[]) => void;
  /** Close these videos' cells. The grid has already dropped them. */
  onCloseVideos?: (ids: string[]) => void;
  /** The system's reduced-motion preference; read at call time. */
  reduceMotion?: () => boolean;
}

/** The controller the window and the dialogs press. */
export interface GridTemplatesController {
  /** The session as the module last left it. */
  session: Accessor<GridSession>;
  /** What the grid is, and what can be done with it. */
  view: Accessor<GridStateView>;
  /** The six presets, in upstream's order. */
  builtIns: Accessor<BuiltInTemplate[]>;
  /** The last warning (`No room in the grid to make the cell bigger.`). */
  notice: Accessor<string | null>;
  /** The last failure, in one line. */
  error: Accessor<string | null>;
  /** The videos the last command closed, for the shell's own "closed N" line. */
  lastClosed: Accessor<string[]>;
  /** A command is running (a dialog is up). */
  busy: Accessor<boolean>;
  /** Re-read the view from the session (after the shell changed its settings). */
  refresh(): void;
  /** Forget the last notice. */
  dismissNotice(): void;
  /** A built-in preset, by name. */
  applyBuiltIn(name: string): Promise<boolean>;
  /** A template handed in whole (a size, or a shape the user made). */
  applyTemplate(template: GridTemplateShape): Promise<boolean>;
  /** One of the user's own, by its store index. */
  applyOwn(index: number): Promise<boolean>;
  /** The current grid saved as a template under this name. */
  saveCurrent(name: string): Promise<boolean>;
  /** One of the user's, renamed in place. */
  renameOwn(index: number, name: string): Promise<boolean>;
  /** One of the user's, deleted. */
  deleteOwn(index: number): Promise<boolean>;
  /** Every one of the user's, deleted. */
  deleteAll(): Promise<boolean>;
  /** A cell's span (a merge, a split, or a number typed in). */
  setSpan(videoId: string, rowspan: number, colspan: number): Promise<boolean>;
  /** A merged cell back to one place. */
  splitCell(videoId: string): Promise<boolean>;
  /** A cell merged with the neighbour to its right or below. */
  mergeWith(videoId: string, direction: MergeDirection): Promise<boolean>;
  /** A cell's step (`bigger`, `narrower`, …); the active one's by default. */
  stepCell(videoId: string | null, step: CellStep): Promise<boolean>;
  /** Every video back to one cell. */
  resetSizes(): Promise<boolean>;
  /** A row more, a video closing if it must (with the prompt). */
  addRow(): Promise<boolean>;
  /** A row fewer. */
  removeRow(): Promise<boolean>;
  /** A column more. */
  addColumn(): Promise<boolean>;
  /** A column fewer. */
  removeColumn(): Promise<boolean>;
  /** The size dialog's own path: a size, and how many videos it closes. */
  resizeFixed(rows: number, cols: number, preallocate?: boolean): Promise<boolean>;
  /** Upstream's `can_resize_fixed_grid`: whether a size closes no video. */
  canResize(rows: number, cols: number): boolean;
  /** Whether this cell has a neighbour it can merge with. */
  canMerge(videoId: string, direction: MergeDirection): boolean;
  /** Whether a cell covers more than one place. */
  canSplit(videoId: string): boolean;
  /** Whether there is room for a step. */
  canStep(videoId: string | null, step: CellStep): boolean;
}

/** The default confirmation: this app's own system alert, same labels. */
async function alertConfirm(prompt: ConfirmPrompt): Promise<boolean> {
  const description = prompt.info === null ? prompt.message : `${prompt.message}\n${prompt.info}`;
  const outcome = await showAlert({
    title: prompt.title,
    description,
    confirm: prompt.confirm_label,
    destructive: prompt.is_destructive,
    cancel: "Cancel",
  });
  return outcome.confirmed === true;
}

/** The controller. */
export function createGridTemplatesController(
  options: GridTemplatesControllerOptions,
): GridTemplatesController {
  const port = options.port ?? createRustGridTemplatePort();
  const confirm = options.confirm ?? alertConfirm;
  const reduceMotion = options.reduceMotion ?? (() => nshReduceMotion());

  const session = signal<GridSession>(options.session);
  const builtIns = signal<BuiltInTemplate[]>([]);
  const notice = signal<string | null>(null);
  const error = signal<string | null>(null);
  const lastClosed = signal<string[]>([]);
  const busy = signal(false);

  const view = signal<GridStateView>(port.state(options.session));

  const refresh = (): void => {
    view.set(port.state(session()));
  };

  try {
    builtIns.set(port.builtIns());
  } catch (failure) {
    error.set(refusalText(failure));
  }

  /** Take one result: the session, the shell's side effects, the notice. */
  const apply = (result: GridCommandResult): boolean => {
    if (result.ok !== true) {
      error.set(result.error ?? "The grid refused it.");
      return false;
    }
    if (result.session) session.set(result.session);
    if (result.state) view.set(result.state);
    else refresh();

    if (result.notice) notice.set(result.notice);
    if (result.closed && result.closed.length > 0) {
      lastClosed.set(result.closed);
      options.onCloseVideos?.(result.closed);
    }
    if (result.settings && result.settings.length > 0) {
      options.onPlaylistSettings?.(result.settings);
    }
    if (result.session && options.onTemplates) {
      options.onTemplates(result.session.templates);
    }
    return result.changed === true;
  };

  /** Run a command that may stop to ask, ask, and run it again with the answer. */
  const runPrompted = async (
    send: (answer: boolean | null) => GridCommandResult,
  ): Promise<boolean> => {
    busy.set(true);
    error.set(null);
    try {
      const first = send(null);
      if (first.ok !== true) return apply(first);
      if (!first.pending) return apply(first);

      const yes = await confirm(first.pending);
      return apply(send(yes));
    } catch (failure) {
      error.set(refusalText(failure));
      return false;
    } finally {
      busy.set(false);
    }
  };

  const current = () => session();

  const setSpan = (videoId: string, rowspan: number, colspan: number): Promise<boolean> =>
    runPrompted((answer) =>
      port.setSpan({ session: current(), video_id: videoId, rowspan, colspan, confirm: answer }),
    );

  const mergeWith = (videoId: string, direction: MergeDirection): Promise<boolean> => {
    const span = mergeSpan(current().grid_state, videoId, direction);
    if (span === null) {
      notice.set("There is no cell there to merge with.");
      return Promise.resolve(false);
    }
    return setSpan(videoId, span[0], span[1]);
  };

  return {
    session,
    view,
    builtIns,
    notice,
    error,
    lastClosed,
    busy,

    refresh,

    dismissNotice() {
      notice.set(null);
    },

    applyBuiltIn(name) {
      return runPrompted((answer) =>
        port.applyTemplate({ session: current(), name, confirm: answer }),
      );
    },

    applyTemplate(template) {
      return runPrompted((answer) =>
        port.applyTemplate({ session: current(), template, confirm: answer }),
      );
    },

    applyOwn(index) {
      return runPrompted((answer) =>
        port.applyTemplate({ session: current(), index, confirm: answer }),
      );
    },

    async saveCurrent(name) {
      const check = validateTemplateName(
        name,
        current().templates.map((template) => template.name),
        { allowTaken: true },
      );
      if (!check.ok) {
        error.set(check.error);
        return false;
      }

      // A taken name is a replacement, and the module asks before it replaces.
      return runPrompted((answer) =>
        port.saveTemplate({ session: current(), name: check.name, confirm: answer }),
      );
    },

    async renameOwn(index, name) {
      const renamed = renameTemplate(current().templates, index, name);
      if (!renamed.ok) {
        error.set(renamed.error);
        return false;
      }
      error.set(null);
      session.set({ ...current(), templates: renamed.templates });
      refresh();
      options.onTemplates?.(renamed.templates);
      return true;
    },

    deleteOwn(index) {
      return runPrompted((answer) =>
        port.deleteTemplate({ session: current(), index, confirm: answer }),
      );
    },

    deleteAll() {
      return runPrompted((answer) =>
        port.deleteAllTemplates({ session: current(), confirm: answer }),
      );
    },

    setSpan,

    splitCell(videoId) {
      return setSpan(videoId, 1, 1);
    },

    mergeWith,

    stepCell(videoId, step) {
      return runPrompted((answer) =>
        port.stepCell({ session: current(), step, video_id: videoId ?? undefined, confirm: answer }),
      );
    },

    resetSizes() {
      return runPrompted(() => port.resetSizes(current()));
    },

    addRow() {
      const { rows, cols } = gridSize(current());
      return runPrompted((answer) =>
        port.resizeFixed({ session: current(), rows: rows + 1, cols, confirm: answer }),
      );
    },

    removeRow() {
      const { rows, cols } = gridSize(current());
      if (rows <= 1) {
        notice.set("A grid has at least one row.");
        return Promise.resolve(false);
      }
      // The size dialog's path: it asks before a video is closed, and a Cancel
      // puts the grid back exactly as it was.
      return runPrompted((answer) =>
        port.resizeFixedInternal({
          session: current(),
          rows: rows - 1,
          cols,
          preallocate: current().grid_state.preallocate === true,
          confirm: answer,
        }),
      );
    },

    addColumn() {
      const { rows, cols } = gridSize(current());
      return runPrompted((answer) =>
        port.resizeFixed({ session: current(), rows, cols: cols + 1, confirm: answer }),
      );
    },

    removeColumn() {
      const { rows, cols } = gridSize(current());
      if (cols <= 1) {
        notice.set("A grid has at least one column.");
        return Promise.resolve(false);
      }
      return runPrompted((answer) =>
        port.resizeFixedInternal({
          session: current(),
          rows,
          cols: cols - 1,
          preallocate: current().grid_state.preallocate === true,
          confirm: answer,
        }),
      );
    },

    resizeFixed(rows, cols, preallocate) {
      return runPrompted((answer) =>
        port.resizeFixedInternal({
          session: current(),
          rows,
          cols,
          preallocate: preallocate ?? current().grid_state.preallocate === true,
          confirm: answer,
        }),
      );
    },

    canResize(rows, cols) {
      try {
        return port.canResizeFixed(current(), rows, cols);
      } catch {
        return false;
      }
    },

    canMerge(videoId, direction) {
      const span = mergeSpan(current().grid_state, videoId, direction);
      if (span === null) return false;
      try {
        return port.canSetSpan(current(), videoId, span[0], span[1]).can;
      } catch {
        return false;
      }
    },

    canSplit(videoId) {
      return isSplittable(current().grid_state, videoId);
    },

    canStep(videoId, step) {
      const spans = stepSpans(current().grid_state, videoId, step);
      if (spans.length === 0) return false;
      try {
        return spans.some((span) => {
          const id = videoId ?? current().active_id ?? "";
          return port.canSetSpan(current(), id, span[0], span[1]).can;
        });
      } catch {
        return false;
      }
    },
  };
}

/** The videos a template would hold: for the manager's rows. */
export function placesOf(template: GridTemplateShape): number {
  return templatePlaces(template);
}

/** Whether the cells should animate (the token above, and the system's wish). */
export function templateAnimation(reduceMotion: boolean): number {
  return shouldAnimateTemplate(reduceMotion) ? TEMPLATE_MOVE_MS : 0;
}
