// The View & Playback controller (P2.3, issue #18).
//
// The twin of `parametersController` (#17) for the two remaining tabs: one
// owner of the per-session ViewPlayback values, the actions every control
// calls, and the copy groups. It is free of NSH imports (except the signal
// type) so a test can drive it directly; the tabs read one
// `ViewPlaybackViewState` signal it writes.
//
// The Rust module owns the value and the plan. This controller decides *which
// sessions* an action goes to (upstream's "This cell" / "All open cells"),
// runs the plan's mpv calls through the injected bridge (`execute`, which
// routes to the real `PlayerSession`s), and hands the plan's `view` object to
// the injected `ViewSink` — the renderer's placement, never an mpv option
// (ADR `0014`).
//
// A change that touches a **global** setting (zoom step, proportional zoom,
// seek precision) also calls the injected `onSettings`, which the shell wires
// to `#15`'s `SettingsStore` (`playlist/zoom_step`,
// `playlist/zoom_proportional`, `player/mpv_seek_precision`).

import { signal, type Accessor } from "nsh";
import { describeViewCommand } from "./viewPlaybackBridge";
import type { ParametersTargets } from "./parametersController";
import type {
  ScopeMode,
  ViewPlaybackBridge,
  ViewPlaybackCatalog,
  ViewPlaybackConfig,
  ViewPlaybackCommand,
  ViewPlaybackSettingsWire,
  ViewPlaybackSnapshot,
  ViewPlaybackViewState,
  ViewParamsWire,
  ViewSink,
} from "./types";

/** What the View & Playback controller needs from the shell. */
export interface ViewPlaybackDeps {
  bridge: ViewPlaybackBridge;
  targets: ParametersTargets;
  /** The panel's scope, owned by `parametersController` (the header's buttons). */
  scope(): ScopeMode;
  /** The panel's cell, owned by `parametersController`. */
  cellId(): string | null;
  /** A `.gpls` `Video` record (or wire state) to build a session's value from. */
  paramsForSession?(sessionId: string): unknown | null;
  /** What the shell knows about a session's media and this libmpv. */
  configForSession?(sessionId: string): ViewPlaybackConfig | null;
  /** The renderer's placement sink (fake in tests). */
  viewSink?: ViewSink;
  /** Where global settings changes go (the shell's `SettingsStore`). */
  onSettings?(settings: ViewPlaybackSettingsWire): void;
  /** The session's live position in milliseconds (for Set to Now). */
  position?(): number;
}

/** One session's surfaces: its Rust handle and current value. */
interface Surface {
  handle: string;
  state: ViewPlaybackSnapshot;
  config: ViewPlaybackConfig;
}

/** The View & Playback half of the panel, as the view calls it. */
export interface ViewPlaybackController {
  readonly view: Accessor<ViewPlaybackViewState>;
  snapshot(): ViewPlaybackViewState;
  /** Ensure the primary session's value exists and publish it. */
  open(): void;
  /** Tell a session's planner about its media and this libmpv. */
  configure(sessionId: string, config: ViewPlaybackConfig): void;
  /** Put a session away (its cell closed). */
  forget(sessionId: string): void;

  setCopyGroup(key: string, on: boolean): void;
  copySelected(): void;
  paste(): void;

  setViewMode(value: string): void;
  /** Commit a typed aspect ratio; the error string when it is not a shape. */
  setAspectRatio(value: string): string | null;
  setPictureScaling(value: string): void;
  setCropMargins(margins: [number, number, number, number]): void;
  setCropRatio(value: string, copyToAll?: boolean): void;
  clearCrop(): void;
  setAnchor(value: string): void;
  setShift(x: number, y: number): void;
  stepShift(dx: number, dy: number): void;
  setShiftPastEdges(on: boolean): void;
  setScale(value: number): void;
  stepZoom(direction: number): void;
  setZoomToCursor(on: boolean): void;
  setTransform(value: string): void;
  turn(degrees: number): void;
  flip(flip: "across" | "up_down"): void;
  resetView(): void;
  resetZoom(): void;

  setPictureField(field: string, value: number | boolean): void;
  resetPicture(): void;
  resetAdjust(): void;

  setDeinterlace(value: string): void;
  setDeinterlaceMode(mode: string): void;

  setRate(value: number): void;
  setPlaybackState(value: string): void;
  setEndAction(value: string): void;
  setLoopEnabled(on: boolean): void;
  setLoopPoint(which: "start" | "end", ms: number): void;
  setLoopNow(which: "start" | "end", positionMs: number): void;
  clearLoop(): void;
  setStartRandom(on: boolean): void;
  setDirRecursive(on: boolean): void;
  setFolderKinds(value: string): void;
  setListEndAction(value: string): void;
  setListFailAction(value: string): void;
  setListFailWait(seconds: number): void;

  setSeekPrecision(value: string): void;
  setZoomStep(percent: number): void;
  setZoomProportional(on: boolean): void;

  /** The Crop Ratio dialog's preview margins for a ratio (frame pixels). */
  previewCrop(ratio: string): [number, number, number, number];
  /** A loop time as its box shows it (`1:05.5`, `""` for the video's own). */
  loopLabel(ms: number | null): string;
  /** A typed loop time, or `null`. */
  parseTimeText(text: string): number | null;
  /** Where a Go-to text sends the video. */
  goTo(text: string): [string, number] | null;
  /** The picture row's label, and a value with its sign. */
  pictureLabel(field: string): string;
  signed(value: number): string;
  /** The zoom ladder for the preview: one press in from where it is. */
  nextZoom(scale: number, direction: number): number;
  /** Where the video is now, in milliseconds (0 before a session reports). */
  currentPosition(): number;
}

function initialView(catalog: ViewPlaybackCatalog | null, available: boolean): ViewPlaybackViewState {
  return {
    available,
    sessionId: null,
    snapshot: null,
    catalog,
    copyGroups: catalog === null ? [] : catalog.copy_groups.filter((group) => group.default).map((group) => group.key),
    copied: false,
    lastCommands: [],
    notice: null,
    note: null,
  };
}

export function createViewPlaybackController(deps: ViewPlaybackDeps): ViewPlaybackController {
  let catalog: ViewPlaybackCatalog | null = null;
  let available = true;
  try {
    catalog = deps.bridge.catalog();
  } catch {
    available = false;
  }

  const state = signal<ViewPlaybackViewState>(initialView(catalog, available));
  const surfaces = new Map<string, Surface>();
  let copiedPayload: unknown | null = null;

  function surfaceFor(sessionId: string): Surface {
    const existing = surfaces.get(sessionId);
    if (existing !== undefined) return existing;
    const params = deps.paramsForSession?.(sessionId) ?? {};
    const handle = deps.bridge.create(params);
    const initial = deps.bridge.state(handle) ?? emptySnapshot();
    const surface: Surface = { handle, state: initial, config: {} };
    surfaces.set(sessionId, surface);
    const config = deps.configForSession?.(sessionId);
    if (config !== undefined && config !== null) {
      applyConfig(sessionId, config);
    }
    return surface;
  }

  function applyConfig(sessionId: string, config: ViewPlaybackConfig): void {
    const surface = surfaces.get(sessionId);
    if (surface === undefined) return;
    surface.config = { ...surface.config, ...config };
    const report = deps.bridge.configure(surface.handle, surface.config);
    if (report === null) return;
    if (report.state !== undefined) surface.state = report.state;
    runCommands(sessionId, report.commands ?? []);
    if (report.view !== null && report.view !== undefined) {
      deps.viewSink?.apply(sessionId, report.view);
    }
    publish();
  }

  function targetsForScope(): string[] {
    const scope = deps.scope();
    const cellId = deps.cellId();
    if (scope === "all") return deps.targets.open(cellId);
    const primary = deps.targets.primary(cellId);
    return primary === null ? [] : [primary];
  }

  function runCommands(sessionId: string, commands: ViewPlaybackCommand[]): string[] {
    if (commands.length === 0) return [];
    const report = deps.bridge.execute(sessionId, commands);
    if (!report.ok) {
      state.set({
        ...state(),
        notice: report.error ?? "the player refused a command",
      });
    }
    return commands.map(describeViewCommand);
  }

  function publish(): void {
    const primaryId = deps.targets.primary(deps.cellId());
    const surface = primaryId === null ? undefined : surfaces.get(primaryId);
    state.set({
      ...state(),
      available,
      catalog,
      sessionId: primaryId,
      snapshot: surface?.state ?? null,
    });
  }

  /** Send one action to every session in scope, run the plans, publish. */
  function dispatch(
    action: Record<string, unknown>,
    options?: { sessions?: string[]; settings?: boolean },
  ): string | null {
    const sessions = options?.sessions ?? targetsForScope();
    const ran: string[] = [];
    let notice: string | null = null;
    let note: string | null = null;
    let error: string | null = null;

    for (const sessionId of sessions) {
      const surface = surfaceFor(sessionId);
      const report = deps.bridge.action(surface.handle, action);
      if (!report.ok) {
        error = report.error ?? "the parameters change was refused";
        notice = error;
        continue;
      }
      if (report.state !== undefined) surface.state = report.state;
      if (report.note !== undefined && report.note !== null) note = report.note;
      const commands = report.commands ?? [];
      if (commands.length > 0) {
        const executed = runCommands(sessionId, commands);
        ran.push(...executed.map((line) => `${sessionId}: ${line}`));
      }
      if (report.view !== null && report.view !== undefined) {
        deps.viewSink?.apply(sessionId, report.view);
      }
    }

    state.set({ ...state(), lastCommands: ran, notice, note });
    publish();

    if (options?.settings === true && catalog !== null) {
      const primaryId = deps.targets.primary(deps.cellId());
      const primary = primaryId === null ? undefined : surfaces.get(primaryId);
      if (primary !== undefined) deps.onSettings?.(primary.state.settings);
    }

    return error;
  }

  const controller: ViewPlaybackController = {
    view: state,
    snapshot: () => state(),

    open() {
      const primary = deps.targets.primary(deps.cellId());
      if (primary !== null) {
        surfaceFor(primary);
        const config = deps.configForSession?.(primary);
        if (config !== undefined && config !== null) applyConfig(primary, config);
      }
      publish();
    },

    configure(sessionId, config) {
      surfaceFor(sessionId);
      applyConfig(sessionId, config);
    },

    forget(sessionId) {
      const surface = surfaces.get(sessionId);
      if (surface === undefined) return;
      deps.bridge.destroy(surface.handle);
      surfaces.delete(sessionId);
      publish();
    },

    setCopyGroup(key, on) {
      const view = state();
      const groups = new Set(view.copyGroups);
      if (on) groups.add(key);
      else groups.delete(key);
      state.set({
        ...view,
        copyGroups: catalog === null ? [] : catalog.copy_groups.map((g) => g.key).filter((k) => groups.has(k)),
      });
    },

    copySelected() {
      const primaryId = deps.targets.primary(deps.cellId());
      if (primaryId === null) return;
      const surface = surfaceFor(primaryId);
      const report = deps.bridge.copyState(surface.handle, state().copyGroups);
      if (!report.ok) {
        state.set({ ...state(), notice: report.error ?? "the copy was refused" });
        return;
      }
      copiedPayload = report.payload ?? null;
      state.set({ ...state(), copied: true, notice: "View & Playback parameters copied" });
    },

    paste() {
      if (copiedPayload === null) {
        state.set({ ...state(), notice: "Copy View & Playback parameters first" });
        return;
      }
      const groups = state().copyGroups;
      const sessions = targetsForScope();
      const ran: string[] = [];
      let notice: string | null = null;

      for (const sessionId of sessions) {
        const surface = surfaceFor(sessionId);
        const report = deps.bridge.pasteState(surface.handle, copiedPayload, groups);
        if (!report.ok) {
          notice = report.error ?? "the paste was refused";
          continue;
        }
        if (report.state !== undefined) surface.state = report.state;
        if ((report.changed ?? []).length === 0) continue;
        const commands = report.commands ?? [];
        if (commands.length > 0) {
          ran.push(...runCommands(sessionId, commands).map((line) => `${sessionId}: ${line}`));
        }
        if (report.view !== null && report.view !== undefined) {
          deps.viewSink?.apply(sessionId, report.view);
        }
      }

      state.set({ ...state(), lastCommands: ran, notice: notice ?? "Parameters pasted" });
      publish();
    },

    setViewMode(value) {
      dispatch({ type: "setViewMode", value });
    },

    setAspectRatio(value) {
      const error = dispatch({ type: "setAspectRatio", value });
      return error;
    },

    setPictureScaling(value) {
      dispatch({ type: "setPictureScaling", value });
    },

    setCropMargins(margins) {
      dispatch({ type: "setCropMargins", margins });
    },

    setCropRatio(value, copyToAll = false) {
      const sessions = copyToAll ? deps.targets.open(deps.cellId()) : targetsForScope();
      dispatch({ type: "setCropRatio", value }, { sessions });
    },

    clearCrop() {
      dispatch({ type: "clearCrop" });
    },

    setAnchor(value) {
      dispatch({ type: "setAnchor", value });
    },

    setShift(x, y) {
      dispatch({ type: "setShift", x, y });
    },

    stepShift(dx, dy) {
      dispatch({ type: "stepShift", dx, dy });
    },

    setShiftPastEdges(on) {
      dispatch({ type: "setShiftPastEdges", value: on });
    },

    setScale(value) {
      dispatch({ type: "setScale", value });
    },

    stepZoom(direction) {
      dispatch({ type: "stepZoom", direction });
    },

    setZoomToCursor(on) {
      dispatch({ type: "setZoomToCursor", value: on });
    },

    setTransform(value) {
      dispatch({ type: "setTransform", value });
    },

    turn(degrees) {
      dispatch({ type: "turn", turn: degrees });
    },

    flip(flip) {
      dispatch({ type: "flip", flip });
    },

    resetView() {
      dispatch({ type: "resetView" });
    },

    resetZoom() {
      dispatch({ type: "resetZoom" });
    },

    setPictureField(field, value) {
      dispatch({ type: "setPictureField", field, value });
    },

    resetPicture() {
      dispatch({ type: "resetPicture" });
    },

    resetAdjust() {
      dispatch({ type: "resetAdjust" });
    },

    setDeinterlace(value) {
      dispatch({ type: "setDeinterlace", deinterlace: value });
    },

    setDeinterlaceMode(mode) {
      dispatch({ type: "setDeinterlace", mode });
    },

    setRate(value) {
      dispatch({ type: "setRate", value });
    },

    setPlaybackState(value) {
      dispatch({ type: "setPlaybackState", value });
    },

    setEndAction(value) {
      dispatch({ type: "setEndAction", value });
    },

    setLoopEnabled(on) {
      dispatch({ type: "setLoopEnabled", value: on });
    },

    setLoopPoint(which, ms) {
      dispatch({ type: "setLoopPoint", which, ms });
    },

    setLoopNow(which, positionMs) {
      dispatch({ type: "setLoopNow", which, positionMs });
    },

    clearLoop() {
      dispatch({ type: "clearLoop" });
    },

    setStartRandom(on) {
      dispatch({ type: "setStartRandom", value: on });
    },

    setDirRecursive(on) {
      dispatch({ type: "setDirRecursive", value: on });
    },

    setFolderKinds(value) {
      dispatch({ type: "setFolderKinds", value });
    },

    setListEndAction(value) {
      dispatch({ type: "setListEndAction", value });
    },

    setListFailAction(value) {
      dispatch({ type: "setListFailAction", value });
    },

    setListFailWait(seconds) {
      dispatch({ type: "setListFailWait", value: seconds });
    },

    setSeekPrecision(value) {
      dispatch({ type: "setSeekPrecision", value }, { settings: true });
    },

    setZoomStep(percent) {
      dispatch({ type: "setZoomStep", value: percent }, { settings: true });
    },

    setZoomProportional(on) {
      dispatch({ type: "setZoomProportional", value: on }, { settings: true });
    },

    previewCrop(ratio) {
      const view = state();
      const snapshot = view.snapshot;
      if (snapshot === null || view.sessionId === null) return [0, 0, 0, 0];
      const config = surfaces.get(view.sessionId)?.config ?? {};
      const frame = config.frame_size ?? [0, 0];
      return deps.bridge.cropMargins(
        ratio,
        frame[0],
        frame[1],
        snapshot.view.transform,
      ).crop;
    },

    loopLabel(ms) {
      return deps.bridge.loopText(ms);
    },

    parseTimeText(text) {
      return deps.bridge.parseTime(text);
    },

    goTo(text) {
      return deps.bridge.goTo(text);
    },

    pictureLabel(field) {
      return deps.bridge.pictureLabel(field);
    },

    signed(value) {
      return deps.bridge.signed(value);
    },

    nextZoom(scale, direction) {
      const settings = state().snapshot?.settings;
      return deps.bridge.zoomStepped(
        scale,
        direction,
        settings?.zoom_step ?? 10,
        settings?.zoom_proportional ?? false,
      );
    },

    currentPosition() {
      return deps.position?.() ?? 0;
    },
  };

  return controller;
}

/** A structurally valid empty value for a bridge that answered nothing. */
function emptySnapshot(): ViewPlaybackSnapshot {
  return {
    view: emptyView(),
    picture: {
      brightness: 0,
      contrast: 0,
      saturation: 0,
      hue: 0,
      gamma: 0,
      invert: false,
      grayscale: false,
      sepia: false,
      posterize: false,
      sharpen: false,
      grain: false,
      sepia_amount: 50,
      posterize_levels: 6,
      sharpen_amount: 50,
      grain_amount: 50,
    },
    deinterlace: {
      deinterlace: "auto",
      deinterlace_mode: "auto",
      has_auto: false,
      is_interlaced: false,
      own_active: null,
    },
    playback: {
      rate: 1,
      playback_state: "playing",
      end_action: "loop_file",
      loop_start: null,
      loop_end: null,
      is_start_random: false,
      is_dir_recursive: false,
      folder_kinds: "same",
      list_end_action: "start_over",
      list_fail_action: "play_next",
      list_fail_wait_sec: 2,
    },
    settings: { zoom_step: 10, zoom_proportional: false, seek_precision: "exact" },
    unavailable: { deinterlace_modes: [], picture_fields: [] },
    deinterlace_options: { deinterlace: "no", vf: "", makes_field_pictures: false },
    vf_chain: "",
    is_loop_enabled: false,
  };
}

function emptyView(): ViewParamsWire {
  return {
    cell_view_mode: "fill",
    aspect_ratio: "",
    picture_scaling: "smooth",
    crop: [0, 0, 0, 0],
    crop_ratio: "",
    anchor: "center",
    shift: [0, 0],
    is_shift_past_edges: false,
    scale: 1,
    is_zoom_to_cursor: false,
    transform: "none",
  };
}
