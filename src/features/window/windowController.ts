// The window controller: everything the shell does to the window's chrome and
// to the app's power and cursor state while it lives, driven by the real
// `WindowRef` and by the `Windowing` module in Rust.
//
// The split (ADR 0009): Rust owns the *state* — the title's change-only push,
// the display-sleep assertion, the cursor's balance and the `pause_minimized`
// bookkeeping — and this file owns the *window*: `WindowRef.set` for the title
// and the level, `setMode` for fullscreen, the cells' layout visibility and
// the idle timer. A TSX hot reload therefore never unbalances `NSCursor` or
// leaks a power assertion.
//
// One controller per window, with a **stable window id** (the `Window` id,
// `"main"` by default): `Windowing` keeps one title memory and one
// `pause_minimized` reducer per id, so two windows in one process (or two
// controllers in one test process) never overwrite each other's title or
// resume each other's cells. The display-sleep assertion and the cursor are
// process-wide by nature (`NSCursor`'s hide count is).
//
// Shell integration (left to the parent, which owns `App.tsx`):
//
//   const controller = new WindowController(currentWindow(), { windowId: "main" });
//   controller.setPauseMinimized(Windowing.isPauseMinimized("main"));
//   Application.on("quit", async () => {
//     await controller.shutdown();
//   });
//   // and on every explicit pause command:
//   PlayerEngine.pause(cell.id);
//   controller.noteManualPause(cell.id);
//   // and for the grid's layout changes (the cell's `gpuView` `visible` prop):
//   <gpuView
//     renderer="nativeplayer/video"
//     props={{ sourceId: cell.id, visible: controller.cellVisible(cell.id) }}
//   />
//   controller.setCellVisible(cell.id, visibleInLayout);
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
  type WindowedMode,
  alwaysOnTopLevel,
  cellVisible,
  nextFullscreenMode,
  windowStatePlan,
  windowedModeOf,
} from "./windowPolicy";

/**
 * The part of a `WindowRef` this controller needs. The real `WindowRef`
 * satisfies it, and a test can pass a recording fake without casting.
 */
export type WindowHandle = Pick<
  WindowRef,
  "id" | "set" | "state" | "setMode" | "minimize" | "restore"
>;

/** How a controller is told which window it drives. */
export interface WindowControllerOptions {
  /**
   * The window's id in `Windowing` (`Window`'s `id`, `"main"` by default).
   * Tests that create more than one controller in a process pass distinct ids
   * so their title and `pause_minimized` state can never collide.
   */
  windowId?: string;
}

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
  private readonly windowId: string;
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
  private readonly timers = new Set<number>();
  private cursor: CursorStateView | null = null;
  private disposed = false;
  /** The mode this controller last asked for (a fake window never echoes it). */
  private pendingMode: WindowMode | null = null;
  /** The mode the window was in at the last mode change it reported. */
  private lastMode: WindowMode = "normal";
  /** What a fullscreen exit returns to (upstream `_window_was_maximized`). */
  private preFullscreen: WindowedMode = "normal";
  /** Which cells the layout shows (`gpuView`'s `visible` input). */
  private readonly layoutVisible = new Map<string, boolean>();

  constructor(window: WindowHandle, options: WindowControllerOptions = {}) {
    this.window = window;
    this.windowId = options.windowId ?? window.id ?? "main";
    // The window may already be maximized when the controller is created: a
    // fullscreen change the system starts must return there. Reading the
    // state is only legal inside a render, so a caller that creates the
    // controller elsewhere falls back to `normal`.
    try {
      const state = window.state();
      if (state !== null) {
        this.lastMode = state.mode;
        this.preFullscreen = windowedModeOf(state.mode);
      }
    } catch {
      // Not in a render context: the first `onModeChange` reports the mode.
    }
  }

  /** The window this controller drives. */
  get id(): string {
    return this.window.id;
  }

  /** This window's id in `Windowing` (its per-window state's key). */
  get stateId(): string {
    return this.windowId;
  }

  /** The policy's last answer (a test's and the preview's read-out). */
  cursorState(): CursorStateView | null {
    return this.cursor;
  }

  /** Whether the cursor's idle timer is armed (a diagnostic). */
  cursorTimerArmed(): boolean {
    return this.cursorTimer !== undefined;
  }

  /** The mode a fullscreen exit would return to (a diagnostic). */
  fullscreenRestoreMode(): WindowedMode {
    return this.preFullscreen;
  }

  // ------------------------------------------------------------- fullscreen

  /** The mode the window is in, including a request it has not echoed yet. */
  private currentMode(): WindowMode {
    return this.pendingMode ?? this.window.state()?.mode ?? this.lastMode;
  }

  /** The mode a fullscreen request would move to. */
  nextFullscreenMode(): WindowMode {
    return nextFullscreenMode(this.currentMode(), this.preFullscreen);
  }

  /**
   * Toggles full screen (`Window` → `Enter Full Screen`, the green traffic
   * light and the `View` menu's item all end here). Answers the mode asked
   * for, or `null` when the window has no state to read.
   *
   * Entering remembers the windowed mode it came from (`maximized` stays
   * maximized, `normal` stays normal), and leaving returns to it — upstream
   * `window_state.py:178-191,397-400` (review M2).
   */
  toggleFullscreen(): WindowMode | null {
    if (this.window.state() === null) {
      return null;
    }
    const current = this.currentMode();
    const mode = nextFullscreenMode(current, this.preFullscreen);
    if (current !== "fullScreen") {
      this.preFullscreen = windowedModeOf(current);
    }
    this.window.setMode(mode);
    this.pendingMode = mode;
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

  /**
   * Minimizes and comes back `delayMs` later, inside the app's own clock: a
   * minimized window's controls cannot be pressed from outside and a test must
   * not depend on the runner's timing. The timer is tracked, so `clearTimers`
   * (and `shutdown`) cancels a return that never fired (review M2/H2).
   */
  scheduleRestore(delayMs: number): void {
    this.minimize();
    this.schedule(() => this.restore(), delayMs);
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
   * the window was told. Every window keeps its own change-only memory.
   */
  syncTitle(grid: TitleGrid): boolean {
    const update = Windowing.updateTitle(this.windowId, {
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
    const update = Windowing.setVideoTitleEnabled(this.windowId, enabled);
    if (update === null) {
      return false;
    }
    this.window.set({ title: update.displayTitle });
    return true;
  }

  /** The plain title the window should show now (the policy's own answer). */
  currentTitle(): string {
    return Windowing.displayTitle(this.windowId);
  }

  // ----------------------------------------------------- window from playlist

  /**
   * Puts the window in the mode a loaded playlist asks for. The Qt `geometry`
   * blob is carried through untouched and NSH's `restoreBounds` places the
   * window (SPEC §10.2). A playlist saved in full screen remembers whether it
   * was maximized, so leaving full screen returns there.
   */
  applyWindowState(
    saved: PlaylistWindowState | null | undefined,
  ): WindowStatePlan {
    const plan = windowStatePlan(saved);
    if (plan.mode !== null && this.window.state() !== null) {
      if (plan.mode === "fullScreen") {
        this.preFullscreen =
          plan.fullscreenRestoreMode ?? windowedModeOf(this.currentMode());
      }
      this.window.setMode(plan.mode);
      this.pendingMode = plan.mode;
    }
    return plan;
  }

  // ---------------------------------------------------------- away / pause

  /** Turns `playlist/pause_minimized` on or off for this window. */
  setPauseMinimized(enabled: boolean): void {
    Windowing.setPauseMinimized(this.windowId, enabled);
  }

  /** Whether `pause_minimized` is on for this window. */
  isPauseMinimized(): boolean {
    return Windowing.isPauseMinimized(this.windowId);
  }

  /**
   * The window went away or came back: pauses the cells that were playing,
   * plays only those again on return, and moves the display-sleep assertion
   * between `sleep` (every window away) and `screen` (one in sight). The
   * cells' `visible` value follows through the same call (`Windowing`).
   */
  setAway(away: boolean): MinimizeOutcome {
    this.inputs.windowAway = away;
    void this.refreshCursor();
    return Windowing.sessionAway(this.windowId, away);
  }

  /**
   * A `Window` `onModeChange`: minimized is "away", as upstream's tray is.
   * Fullscreen is not away (the video is more in sight, not less).
   *
   * The event is also how a fullscreen change started by the system (the green
   * light, the Dock's menu) reaches the controller: entering remembers the
   * windowed mode it left, exactly as the toggle does.
   */
  onModeChange(event: { mode: WindowMode; minimized: boolean }): MinimizeOutcome {
    if (event.mode === "fullScreen" && this.lastMode !== "fullScreen") {
      this.preFullscreen = windowedModeOf(this.lastMode);
    }
    this.lastMode = event.mode;
    this.pendingMode = null;
    return this.setAway(event.minimized);
  }

  /** Re-applies the display-sleep policy after the playing count changed. */
  refreshPower(inhibitScreensaver: boolean): string {
    return Windowing.powerRefresh(inhibitScreensaver);
  }

  /** The session ids this window paused by itself and would resume. */
  autoPausedSessions(): string[] {
    return Windowing.autoPausedSessions(this.windowId);
  }

  /**
   * The user paused one cell by hand. Every explicit pause command in the
   * shell must call this **as well as** the engine's pause (review M10): a cell
   * the app paused when the window went away is then no longer the app's to
   * resume, and stays paused when the window comes back.
   */
  noteManualPause(cellId: string): void {
    Windowing.noteManualPause(this.windowId, cellId);
  }

  /** Forgets what was auto-paused (the media keys' `forget_minimize_pause`). */
  forgetMinimizePause(): void {
    Windowing.forgetMinimizePause(this.windowId);
  }

  // ------------------------------------------------------- cell visibility

  /**
   * The layout shows or hides one cell. This is the single production caller
   * of the visibility rule: `Windowing.setCellVisibility` combines it with the
   * window's away state and drives the cell's **render** visibility
   * (`skip_rendering`), and [`Self::cellVisible`] is the value the cell's
   * `gpuView` gets as its `visible` prop (review M5).
   *
   * Answers the resulting `visible` value.
   */
  setCellVisible(cellId: string, visibleInLayout: boolean): boolean {
    this.layoutVisible.set(cellId, visibleInLayout);
    return Windowing.setCellVisibility(
      this.windowId,
      cellId,
      visibleInLayout,
    );
  }

  /**
   * Whether a cell is drawn: its layout shows it and its window is not away.
   * Bind it to the cell's `gpuView` `visible` prop (`cellVisible`).
   */
  cellVisible(cellId: string): boolean {
    return cellVisible(this.inputs.windowAway, this.layoutVisible.get(cellId) ?? true);
  }

  // ----------------------------------------------------------------- cursor

  /**
   * The setting and timeout changed (`misc/mouse_hide`,
   * `misc/mouse_hide_timeout` seconds). Arms the idle timer when the context
   * allows hiding.
   */
  async configureCursor(enabled: boolean, timeoutMs: number): Promise<CursorStateView> {
    this.cursor = await Windowing.cursorConfigure(enabled, timeoutMs);
    this.syncCursorTimer();
    return this.cursor;
  }

  /**
   * A `Window` `onFocusChange`: losing the focus shows the cursor at once.
   * The promise settles once the policy answered, so a read-out refreshed from
   * it shows the new state (the timer is armed or stopped before it).
   */
  onFocusChange(focused: boolean): Promise<void> {
    this.inputs.focused = focused;
    return this.refreshCursor();
  }

  /** The pointer entered or left the video area. */
  setPointerOverVideo(over: boolean): Promise<void> {
    this.inputs.pointerOverVideo = over;
    return this.refreshCursor();
  }

  /** The pointer entered or left a video's controls kept up for it. */
  setPointerOverKeptOverlay(over: boolean): Promise<void> {
    this.inputs.pointerOverKeptOverlay = over;
    return this.refreshCursor();
  }

  /** A modal dialog opened or closed. */
  setModalOpen(open: boolean): Promise<void> {
    this.inputs.modalOpen = open;
    return this.refreshCursor();
  }

  /** Whether any video plays (the shell reads the engine roster). */
  setPlaying(playing: boolean): Promise<void> {
    this.inputs.playing = playing;
    return this.refreshCursor();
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
   * pointer rests on controls kept up for it, or while the context still
   * allows hiding (upstream `mouse_timer.start()`), so a hidden cursor stays
   * hidden until activity.
   */
  async idleTick(): Promise<CursorStateView> {
    this.stopCursorTimer();
    this.cursor = await Windowing.cursorIdle();
    if (this.cursor.restartTimer) {
      this.restartCursorTimer();
    } else {
      this.syncCursorTimer();
    }
    return this.cursor;
  }

  /** Shows the cursor now, whatever the context (a test's and quit's cleanup). */
  async showCursorNow(): Promise<CursorStateView> {
    this.cursor = await Windowing.cursorForceShow();
    this.syncCursorTimer();
    return this.cursor;
  }

  private onIdle(): void {
    void this.idleTick();
  }

  /** Whether the context lets the cursor hide once the timeout passes. */
  private mayHide(): boolean {
    return (
      this.inputs.playing &&
      this.inputs.pointerOverVideo &&
      !this.inputs.pointerOverKeptOverlay &&
      !this.inputs.modalOpen &&
      !this.inputs.windowAway &&
      this.inputs.focused
    );
  }

  /**
   * Arms or stops the idle timer from the inputs now, without waiting for the
   * module's answer: a transition into an eligible context arms a fresh full
   * timeout (review M3), and any other transition stops it.
   */
  private syncCursorTimer(): void {
    if (this.disposed) {
      return;
    }
    const enabled = this.cursor?.enabled ?? true;
    const hidden = this.cursor?.hidden ?? false;
    if (!enabled || hidden || !this.mayHide()) {
      this.stopCursorTimer();
      return;
    }
    this.restartCursorTimer();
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
    this.cursorTimer = this.schedule(() => this.onIdle(), timeout);
  }

  private stopCursorTimer(): void {
    if (this.cursorTimer !== undefined) {
      clearTimeout(this.cursorTimer);
      this.timers.delete(this.cursorTimer);
      this.cursorTimer = undefined;
    }
  }

  private refreshCursor(): Promise<void> {
    if (this.disposed) {
      return Promise.resolve();
    }
    // Arm or stop at once from the inputs, then reconcile with the policy's
    // answer (the module may have shown the cursor on its own, e.g. a blur).
    this.syncCursorTimer();
    return Windowing.cursorContext({ ...this.inputs }).then((view) => {
      this.cursor = view;
      this.syncCursorTimer();
    });
  }

  /** Registers a tracked timer, cleared by `clearTimers`/`shutdown`. */
  private schedule(callback: () => void, delayMs: number): number {
    const handle = setTimeout(() => {
      this.timers.delete(handle);
      if (this.cursorTimer === handle) {
        this.cursorTimer = undefined;
      }
      callback();
    }, delayMs);
    this.timers.add(handle);
    return handle;
  }

  /** Cancels every timer this controller owns (cursor, scheduled restore). */
  clearTimers(): void {
    for (const handle of this.timers) {
      clearTimeout(handle);
    }
    this.timers.clear();
    this.cursorTimer = undefined;
  }

  // -------------------------------------------------------------- shutdown

  /**
   * Lets go of the power assertion, shows the cursor and cancels every timer.
   * Call it from the app's `quit` listener: it makes no blocking call (the
   * 200 ms budget of `Application.on("quit")`). Idempotent: a second call
   * issues nothing new.
   */
  shutdown(): Promise<CursorStateView> {
    this.disposed = true;
    this.clearTimers();
    if (this.shutdownView !== null) {
      return Promise.resolve(this.shutdownView);
    }
    return Windowing.shutdown().then((view) => {
      this.cursor = view;
      this.shutdownView = view;
      return view;
    });
  }

  private shutdownView: CursorStateView | null = null;

  /**
   * Forgets this window's per-window state (its window closed). The power
   * assertion and the cursor are process-wide and stay.
   */
  dispose(): void {
    this.disposed = true;
    this.clearTimers();
    Windowing.forgetWindow(this.windowId);
  }
}
