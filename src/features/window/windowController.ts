// The window controller: everything the shell does to the window's chrome and
// to the app's power and cursor state while it lives, driven by the real
// `WindowRef` and by the `Windowing` module in Rust.
//
// The split (ADR 0009): Rust owns the *state* — the title's change-only push,
// the display-sleep assertion, the cursor's balance and the `pause_minimized`
// bookkeeping — and this file owns the *window*: `WindowRef.set` for the title
// and the level, `setMode` for fullscreen, and the idle timer. A TSX hot
// reload therefore never unbalances `NSCursor` or leaks a power assertion.
//
// Shell integration (left to the parent, which owns `App.tsx`):
//
//   const controller = new WindowController(currentWindow());
//   controller.setPauseMinimized(Windowing.isPauseMinimized());
//   controller.noteSeconds...                     // see the methods below
//   Application.on("quit", () => controller.shutdown());
//
// and the `Window` gets `restoreBounds: true` (already set in `nsh.json`'s
// `window` section), `onFocusChange` → `controller.onFocusChange`,
// `onModeChange` → `controller.onModeChange`.

import type { WindowMode, WindowRef } from "nsh/desktop";
import {
  type CursorStateView,
  type MinimizeOutcome,
  Windowing,
} from "player-core";
import {
  type PlaylistWindowState,
  type WindowStatePlan,
  alwaysOnTopLevel,
  nextFullscreenMode,
  windowStatePlan,
} from "./windowPolicy";

/**
 * The part of a `WindowRef` this controller needs. The real `WindowRef`
 * satisfies it, and a test can pass a recording fake without casting.
 */
export type WindowHandle = Pick<
  WindowRef,
  "id" | "set" | "state" | "setMode" | "minimize" | "restore"
>;

/** One cell as the title sees it (a `VideoGrid` cell, not a session). */
export interface TitleCell {
  /** The cell's id (stable across a reorder). */
  id: string;
  /** The video's own title, `null` until one is set. */
  title: string | null;
  /** The file or link's name (`video_params.uri_name`). */
  uriName: string;
}

/** What the shell tells the controller about the grid for the title. */
export interface TitleGrid {
  /** The open cells, in grid order. */
  cells: readonly TitleCell[];
  /** Whether Single Mode is on. */
  singleMode: boolean;
  /** Single Mode's big cell, `null` when it heard none. */
  singleModeCellId: string | null;
  /** The playlist file, `null` when the grid is unsaved/ad-hoc. */
  playlistPath: string | null;
  /** Whether the playlist has unsaved changes (the `*` marker). */
  isModified: boolean;
}

/** What the cursor policy is told between ticks. */
export interface CursorInputs {
  /** A video plays (the shell reads the engine roster). */
  playing: boolean;
  /** The pointer rests on the video area. */
  pointerOverVideo: boolean;
  /** The pointer rests on a video's controls, kept up for it. */
  pointerOverKeptOverlay: boolean;
  /** A modal dialog is open. */
  modalOpen: boolean;
  /** The window is minimized or hidden. */
  windowAway: boolean;
  /** The window has the keyboard focus. */
  focused: boolean;
}

/**
 * The window's controller: one per app window, created while the window
 * renders (it captures the `WindowRef` a signal cannot carry).
 */
export class WindowController {
  private readonly window: WindowHandle;
  private readonly inputs: CursorInputs = {
    playing: false,
    pointerOverVideo: false,
    pointerOverKeptOverlay: false,
    modalOpen: false,
    windowAway: false,
    focused: true,
  };
  private alwaysOnTop = false;
  private cursorTimer: number | undefined;
  private cursor: CursorStateView | null = null;
  private disposed = false;

  constructor(window: WindowHandle) {
    this.window = window;
  }

  /** The window this controller drives. */
  get id(): string {
    return this.window.id;
  }

  /** The policy's last answer (a test's and the preview's read-out). */
  cursorState(): CursorStateView | null {
    return this.cursor;
  }

  // ------------------------------------------------------------- fullscreen

  /**
   * Toggles full screen (`Window` → `Enter Full Screen`, the green traffic
   * light and the `View` menu's item all end here). Answers the mode asked
   * for, or `null` when the window has no state to read.
   */
  toggleFullscreen(): WindowMode | null {
    const state = this.window.state();
    if (state === null) {
      return null;
    }
    const mode = nextFullscreenMode(state.mode);
    this.window.setMode(mode);
    return mode;
  }

  /** Minimizes the window (the yellow traffic light's request). */
  minimize(): void {
    this.window.minimize();
  }

  /** Brings it back from being minimized, in the mode it had. */
  restore(): void {
    this.window.restore();
  }

  // ----------------------------------------------------------- always on top

  /** Turns Always on Top on or off (`level: "floating"` / `"normal"`). */
  setAlwaysOnTop(on: boolean): void {
    this.alwaysOnTop = on;
    this.window.set({ level: alwaysOnTopLevel(on) });
  }

  /** Whether Always on Top was last asked for. */
  isAlwaysOnTop(): boolean {
    return this.alwaysOnTop;
  }

  // ------------------------------------------------------------------ title

  /**
   * Composes the title from the grid and gives it to the window **only when it
   * changed** (upstream tells the system only of a change). Answers whether
   * the window was told.
   */
  syncTitle(grid: TitleGrid): boolean {
    const update = Windowing.updateTitle({
      blocks: grid.cells.map((cell) => ({
        id: cell.id,
        title: cell.title,
        uriName: cell.uriName,
      })),
      singleMode: grid.singleMode,
      singleModeVideoId: grid.singleModeCellId,
      playlistPath: grid.playlistPath,
      isModified: grid.isModified,
    });
    if (update === null) {
      return false;
    }
    this.window.set({ title: update.displayTitle });
    return true;
  }

  /** Turns the video's name in the title on or off (the `View` menu). */
  setVideoTitleEnabled(enabled: boolean): boolean {
    const update = Windowing.setVideoTitleEnabled(enabled);
    if (update === null) {
      return false;
    }
    this.window.set({ title: update.displayTitle });
    return true;
  }

  /** The plain title the window should show now (the policy's own answer). */
  currentTitle(): string {
    return Windowing.displayTitle();
  }

  // ----------------------------------------------------- window from playlist

  /**
   * Puts the window in the mode a loaded playlist asks for. The Qt `geometry`
   * blob is carried through untouched and NSH's `restoreBounds` places the
   * window (SPEC §10.2).
   */
  applyWindowState(
    saved: PlaylistWindowState | null | undefined,
  ): WindowStatePlan {
    const plan = windowStatePlan(saved);
    if (plan.mode !== null && this.window.state() !== null) {
      this.window.setMode(plan.mode);
    }
    return plan;
  }

  // ---------------------------------------------------------- away / pause

  /** Turns `playlist/pause_minimized` on or off for this playlist. */
  setPauseMinimized(enabled: boolean): void {
    Windowing.setPauseMinimized(enabled);
  }

  /**
   * The window went away or came back: pauses the cells that were playing,
   * plays only those again on return, and moves the display-sleep assertion
   * between `sleep` and `screen`.
   */
  setAway(away: boolean): MinimizeOutcome {
    this.inputs.windowAway = away;
    this.refreshCursor();
    return Windowing.sessionAway(away);
  }

  /**
   * A `Window` `onModeChange`: minimized is "away", as upstream's tray is.
   * Fullscreen is not away (the video is more in sight, not less).
   */
  onModeChange(event: { mode: WindowMode; minimized: boolean }): MinimizeOutcome {
    return this.setAway(event.minimized);
  }

  /** Re-applies the display-sleep policy after the playing count changed. */
  refreshPower(inhibitScreensaver: boolean): string {
    return Windowing.powerRefresh(inhibitScreensaver);
  }

  // ----------------------------------------------------------------- cursor

  /**
   * The setting and timeout changed (`misc/mouse_hide`,
   * `misc/mouse_hide_timeout` seconds). Restarts the idle timer when it is on.
   */
  async configureCursor(enabled: boolean, timeoutMs: number): Promise<CursorStateView> {
    this.cursor = await Windowing.cursorConfigure(enabled, timeoutMs);
    this.restartCursorTimer();
    return this.cursor;
  }

  /** A `Window` `onFocusChange`: losing the focus shows the cursor at once. */
  onFocusChange(focused: boolean): void {
    this.inputs.focused = focused;
    this.refreshCursor();
  }

  /** The pointer entered or left the video area. */
  setPointerOverVideo(over: boolean): void {
    this.inputs.pointerOverVideo = over;
    this.refreshCursor();
  }

  /** The pointer entered or left a video's controls kept up for it. */
  setPointerOverKeptOverlay(over: boolean): void {
    this.inputs.pointerOverKeptOverlay = over;
    this.refreshCursor();
  }

  /** A modal dialog opened or closed. */
  setModalOpen(open: boolean): void {
    this.inputs.modalOpen = open;
    this.refreshCursor();
  }

  /** Whether any video plays (the shell reads the engine roster). */
  setPlaying(playing: boolean): void {
    this.inputs.playing = playing;
    this.refreshCursor();
  }

  /**
   * Pointer movement, a wheel, a press, a context menu or a key: shows the
   * cursor at once when it was hidden and restarts the idle timer.
   */
  async noteActivity(): Promise<CursorStateView> {
    this.cursor = await Windowing.cursorActivity();
    this.restartCursorTimer();
    return this.cursor;
  }

  /**
   * The idle timer tick, as the timer runs it. Restarts itself only when the
   * pointer rests on controls kept up for it (upstream `mouse_timer.start()`).
   */
  async idleTick(): Promise<CursorStateView> {
    this.stopCursorTimer();
    this.cursor = await Windowing.cursorIdle();
    if (this.cursor.restartTimer) {
      this.restartCursorTimer();
    }
    return this.cursor;
  }

  private onIdle(): void {
    void this.idleTick();
  }

  private restartCursorTimer(): void {
    this.stopCursorTimer();
    if (this.disposed) {
      return;
    }
    const timeout = this.cursor?.timeoutMs ?? 5_000;
    if (this.cursor !== null && !this.cursor.enabled) {
      return;
    }
    this.cursorTimer = setTimeout(() => this.onIdle(), timeout);
  }

  private stopCursorTimer(): void {
    if (this.cursorTimer !== undefined) {
      clearTimeout(this.cursorTimer);
      this.cursorTimer = undefined;
    }
  }

  private refreshCursor(): void {
    if (this.disposed) {
      return;
    }
    void Windowing.cursorContext({ ...this.inputs }).then((view) => {
      this.cursor = view;
      if (!view.enabled) {
        this.stopCursorTimer();
      }
    });
  }

  // -------------------------------------------------------------- shutdown

  /**
   * Lets go of the power assertion and shows the cursor. Call it from the
   * app's `quit` listener: it makes no blocking call (the 200 ms budget of
   * `Application.on("quit")`).
   */
  shutdown(): Promise<CursorStateView> {
    this.disposed = true;
    this.stopCursorTimer();
    return Windowing.shutdown().then((view) => {
      this.cursor = view;
      return view;
    });
  }
}
