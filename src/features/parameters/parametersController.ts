// The Parameters controller (P2.2, issue #17): the Audio & Subtitles panel's
// one owner of state and the actions every control calls.
//
// It is deliberately free of NSH imports: a controller is a plain object a
// test drives directly, and the view (`ParametersPanelContent.tsx`) reads one
// `ParametersViewState` signal it writes. The bridge is injected, so the tests
// wrap the real Rust module with a command recorder and never open a session,
// a panel or a window.
//
// Scope mirrors upstream `video_parameters_each.py`: "This cell" sends a change
// to the active cell's session, "All open cells" to every open one. Copy/Paste
// mirrors `video_parameters_copy.py`'s default groups — a `DEFAULT_COPY_GROUPS`
// set that leaves out `VOLUME`, `DELAY`, `DEVICE` and `SUBTITLE_DELAY`. What is
// carried is exactly upstream's other groups:
//
// - audio: `MODE` (the channel mode) + `AUDIO_EFFECTS`;
// - subtitles: `SUBTITLE_LOOK` (`size`, `margin`, `color`, `font`, `bold`) +
//   `SUBTITLE_EFFECTS` (`outline`, `outline_color`, `shadow`, `shadow_color`,
//   `background`, `background_color`), which together are every field of
//   `SubtitleStyle`, so one `style` carries both groups.

import { signal, type Accessor } from "nsh";
import { PARAMETERS_LABELS } from "./labels";
import type { ViewPlaybackController } from "./viewPlaybackController";
import type {
  ApplyPlanResult,
  AvAction,
  AvCommand,
  AvSnapshot,
  ParametersBridge,
  ParametersCatalog,
  ParametersViewState,
  ScopeMode,
  SubtitleStyle,
  TabId,
  TrackSet,
} from "./types";

/** Which session a change goes to. Injected so tests name their own ids. */
export interface ParametersTargets {
  /** The cell's session, for "This cell" and as the one the panel shows. */
  primary(cellId: string | null): string | null;
  /** Every open session, for "All open cells". */
  open(cellId: string | null): string[];
}

/** What the controller needs from the shell. */
export interface ParametersDeps {
  bridge: ParametersBridge;
  targets: ParametersTargets;
  /** The video record to build a cell's parameters from (`.gpls` shape). */
  paramsForSession?(sessionId: string): AvSnapshot | null;
  /** A real file picker, injected: tests answer plain temp paths. */
  pickExternalAudio?(): Promise<string | string[]> | string | string[];
  pickExternalSubtitle?(): Promise<string | null> | string | null;
  /** A clock for the coalesced slider updates; tests pass a counter. */
  now?(): number;
  /** The View & Playback half (P2.3): absent in tests that do not mount it. */
  viewPlayback?: ViewPlaybackController;
}

/** The audio subset Copy/Paste carries (`video_parameters_copy.py`:
 * `MODE` + `AUDIO_EFFECTS`; not `VOLUME`, `DELAY` or `DEVICE`). */
interface CopiedAudio {
  channelMode: string;
  effects: AvSnapshot["audioEffects"];
}

/** The subtitle subset Copy/Paste carries: upstream's `SUBTITLE_LOOK` (size,
 * margin, color, font, bold) **and** `SUBTITLE_EFFECTS` (outline and its
 * color, shadow and its color, the box and its color), which are together the
 * whole of `SubtitleStyle`. `SUBTITLE_DELAY` is left out, as upstream's
 * `DEFAULT_COPY_GROUPS` does. */
interface CopiedSubtitles {
  style: SubtitleStyle;
}

/** One session's surfaces: its Rust handle and its current parameters. */
interface Surface {
  handle: string;
  params: AvSnapshot;
  tracks: TrackSet;
  /** The raw mpv `track-list` JSON, for the resolver's external-file match. */
  trackListJson: string | null;
  note: string | null;
  /** The effects this libmpv lacks, from the last capability answer. */
  unavailable: string[];
  /** The last applied pre-playback plan, so applying it twice runs it once. */
  appliedPlan: string | null;
}

/** The mutating half of the controller, as the view calls it. */
export interface ParametersController {
  /** The one value the view renders. */
  readonly view: Accessor<ParametersViewState>;
  /** The View & Playback half (P2.3), when the shell wires it. */
  readonly viewPlayback: ViewPlaybackController | null;
  /** The current value, for a handler or a test. */
  snapshot(): ParametersViewState;
  openParameters(cellId: string | null, tab?: TabId): void;
  close(): void;
  setTab(tab: TabId): void;
  setScope(scope: ScopeMode): void;
  copyAudio(): void;
  copySubtitles(): void;
  /** Copy the View & Playback groups selected in the header (P2.3). */
  copyViewPlayback(): void;
  paste(): void;
  stepAudioDelay(deltaMs: number): void;
  resetAudioDelay(): void;
  stepSubtitleDelay(deltaMs: number): void;
  resetSubtitleDelay(): void;
  chooseAudioTrack(value: string): void;
  chooseSubtitleTrack(value: string): void;
  cycleAudio(): void;
  cycleSubtitles(): void;
  addExternalAudio(): Promise<void>;
  removeExternalAudio(file: string): Promise<void>;
  addExternalSubtitle(): Promise<void>;
  removeExternalSubtitle(file: string): Promise<void>;
  attachExternalSubtitle(sessionId: string, file: string): Promise<void>;
  setEncoding(encoding: string): void;
  setAudioChannelMode(mode: string): void;
  setEqPreset(preset: string): void;
  setEqBand(index: number, value: number, flush?: boolean): void;
  setPreamp(value: number, flush?: boolean): void;
  setLevelling(levelling: string): void;
  setNightMode(on: boolean): void;
  resetEffects(): void;
  setStyleField(field: string, value: string | number | boolean): void;
  resetStyle(): void;
  setVolume(percent: number): void;
  setVolumeMax(percent: number): void;
  setMuted(muted: boolean): void;
  /** Read a session's tracks through the bridge (the shell does this after a
   * file loads); a no-op when the session is unknown. */
  refreshTracks(sessionId: string): void;
  /** Seed the tracks a test or a shell already knows, with the raw
   * `track-list` JSON when the resolver needs the external-file match. */
  setTracks(sessionId: string, tracks: TrackSet, trackListJson?: string): void;
  /** Tell the Rust planner what the player and the picture can do
   * (`{capabilities, view, limits, trackChannels}`). The shell calls this when
   * a file's tracks are known and after the filter probe answers. A late
   * answer re-plans the `af` graph through the same execution path, so a mode
   * picked before the probe is corrected without a second click. */
  configureSession(sessionId: string, config: unknown): void;
  /** Apply the model's saved selection to a session that just loaded its file
   * (`trackList` → `resolvePlan` → `execute`): the shell calls it once the
   * track list is known, before playback resumes, so a `.gpls` reopens on the
   * track it was saved with and its external files re-attach. */
  applySelectionPlan(sessionId: string): ApplyPlanResult;
  /** Put a session's parameters and tracks away (its cell closed). */
  forget(sessionId: string): void;
}

/** The subtitle view the layout line computes against: a full 1080-high
 * picture, mpv's own 720-size reference. */
const DEFAULT_SUBTITLE_VIEW = {
  bottom: 1,
  height: 1,
  cut_off_each_side: 0,
  pixels_high: 1080,
};

/** What an older libmpv would lack: the layout line assumes a current one. */
const DEFAULT_SUBTITLE_LIMITS = {
  has_outline_options: true,
  has_border_style: true,
  largest_side_margin: null,
};

/** The starting value before anything is open. */
function initialView(catalog: ParametersCatalog | null): ParametersViewState {
  return {
    isOpen: false,
    tab: "audio",
    scope: "cell",
    cellId: null,
    primary: null,
    tracks: { audio: [], subtitles: [] },
    catalog,
    copied: { audio: false, subtitles: false },
    note: null,
    lastCommands: [],
    notice: null,
    unavailable: [],
    layout: null,
  };
}

/** The context a shell opens the panel from (`dialogs/video_parameters*.py`). */
export type ParametersContext = "audio" | "subtitles" | "view" | "general";

/** The layout values the Subtitles tab shows, from the option list. */
function layoutOf(options: [string, string][]): {
  subPos: string;
  subMarginX: string;
  subScale: string;
} {
  const find = (name: string): string => options.find(([key]) => key === name)?.[1] ?? "";
  return { subPos: find("sub-pos"), subMarginX: find("sub-margin-x"), subScale: find("sub-scale") };
}

/** The selection a Select value stands for. */
function audioSelectionOf(value: string): AvSnapshot["audioSelection"] {
  if (value === "off") return { kind: "disabled" };
  if (value === "default") return { kind: "default" };
  if (value === "preferred") return { kind: "preferred" };
  return { kind: "track", id: Number(value) };
}

function subtitleSelectionOf(value: string): AvSnapshot["subtitleSelection"] {
  if (value === "off") return { kind: "disabled" };
  if (value === "default") return { kind: "default" };
  if (value === "preferred") return { kind: "preferred" };
  return { kind: "track", id: Number(value) };
}

/** The Select value a selection shows. */
export function audioSelectValue(selection: AvSnapshot["audioSelection"]): string {
  switch (selection.kind) {
    case "disabled":
      return "off";
    case "default":
      return "default";
    case "preferred":
    case "language":
      return "preferred";
    case "track":
      return String(selection.id);
    default:
      return "off";
  }
}

export function subtitleSelectValue(selection: AvSnapshot["subtitleSelection"]): string {
  switch (selection.kind) {
    case "disabled":
    case "site":
      return "off";
    case "default":
      return "default";
    case "preferred":
    case "language":
      return "preferred";
    case "track":
      return String(selection.id);
    default:
      return "off";
  }
}

/** Build the controller. */
export function createParametersController(deps: ParametersDeps): ParametersController {
  const catalog = deps.bridge.catalog();
  const state = signal<ParametersViewState>(initialView(catalog));
  const surfaces = new Map<string, Surface>();
  let copiedAudio: CopiedAudio | null = null;
  let copiedSubtitles: CopiedSubtitles | null = null;
  let tick = 0;

  const now = (): number => {
    tick += 1;
    return deps.now ? deps.now() : tick * 40;
  };

  function surfaceFor(sessionId: string): Surface {
    const existing = surfaces.get(sessionId);
    if (existing !== undefined) return existing;
    const params = deps.paramsForSession?.(sessionId) ?? defaultParams();
    const surface: Surface = {
      handle: deps.bridge.create(params),
      params,
      tracks: { audio: [], subtitles: [] },
      trackListJson: null,
      note: null,
      unavailable: [],
      appliedPlan: null,
    };
    surfaces.set(sessionId, surface);
    return surface;
  }

  function targets(): string[] {
    const view = state();
    if (view.scope === "all") return deps.targets.open(view.cellId);
    const primary = deps.targets.primary(view.cellId);
    return primary === null ? [] : [primary];
  }

  function targetTrackSet(sessionId: string): TrackSet {
    return surfaces.get(sessionId)?.tracks ?? { audio: [], subtitles: [] };
  }

  /** Push a surface's new parameters into the view. */
  function publish(): void {
    const view = state();
    const primaryId = deps.targets.primary(view.cellId);
    const primary =
      primaryId === null ? null : (surfaces.get(primaryId)?.params ?? null);
    const tracks = primaryId === null ? { audio: [], subtitles: [] } : targetTrackSet(primaryId);
    const note = primaryId === null ? null : (surfaces.get(primaryId)?.note ?? null);
    const unavailable = primaryId === null ? [] : (surfaces.get(primaryId)?.unavailable ?? []);
    const layout =
      primary === null
        ? null
        : layoutOf(
            deps.bridge.subtitleOptions(primary, DEFAULT_SUBTITLE_VIEW, DEFAULT_SUBTITLE_LIMITS)
              .options,
          );
    state.set({
      ...view,
      primary,
      tracks,
      note: note ?? null,
      unavailable,
      copied: { audio: copiedAudio !== null, subtitles: copiedSubtitles !== null },
      catalog,
      layout,
    });
  }

  /** Whether a subtitle is showing, for the `sub-reload` half of a codepage
   * change: the model's choice is not "off", and — when the track list is
   * known — the file really carries a subtitle track. mpv refuses
   * `sub-reload` with nothing selected, so that case sets the codepage only. */
  function hasSelectedSubtitle(surface: Surface): boolean {
    const kind = surface.params.subtitleSelection.kind;
    if (kind === "disabled" || kind === "site") return false;
    if (surface.trackListJson === null) return true;
    return surface.tracks.subtitles.length > 0;
  }

  /** Send one action to every target session, in order. */
  function dispatch(action: AvAction, options?: { only?: string[] }): void {
    const sessions = options?.only ?? targets();
    const ran: string[] = [];
    let note: string | null = null;
    let notice: string | null = null;
    for (const sessionId of sessions) {
      const surface = surfaceFor(sessionId);
      let enriched: AvAction = action;
      if (
        action.type === "audioSelection" ||
        action.type === "subtitleSelection" ||
        action.type === "replanSelections" ||
        action.type === "externalAudio" ||
        action.type === "removeExternalAudio" ||
        action.type === "externalSubtitle" ||
        action.type === "removeExternalSubtitle"
      ) {
        enriched = { ...action, tracks: surface.trackListJson ?? "[]" };
      } else if (action.type === "encoding") {
        enriched = { ...action, hasSelectedSubtitle: hasSelectedSubtitle(surface) };
      }
      const report = deps.bridge.action(surface.handle, enriched);
      if (!report.ok) {
        notice = report.error ?? "the parameters change was refused";
        continue;
      }
      if (report.state !== undefined) surface.params = report.state;
      surface.note = report.note ?? null;
      if (report.note !== undefined) note = report.note;
      const commands = report.commands ?? [];
      if (commands.length > 0) {
        const executed = deps.bridge.execute(sessionId, commands);
        if (!executed.ok) {
          notice = executed.error ?? "the player refused a command";
        }
        for (const command of commands) ran.push(describeCommand(command));
      }
    }
    const view = state();
    state.set({
      ...view,
      lastCommands: ran,
      note,
      notice,
    });
    publish();
  }

  function openFor(cellId: string | null, tab: TabId): void {
    const view = state();
    state.set({ ...view, isOpen: true, cellId, tab, notice: null });
    // The View & Playback half builds its own per-session value from the same
    // cell, after the state names it (its scope accessors read that state).
    deps.viewPlayback?.open();
    const primary = deps.targets.primary(cellId);
    if (primary !== null) {
      surfaceFor(primary);
      refreshTracks(primary);
    }
    publish();
  }

  function refreshTracks(sessionId: string): void {
    const surface = surfaces.get(sessionId);
    if (surface === undefined) return;
    const json = deps.bridge.trackList(sessionId);
    if (json === null) return;
    surface.tracks = deps.bridge.parseTracks(json);
    surface.trackListJson = json;
    // mpv's list just moved: the model's choice may now resolve (a first add
    // landed, or a saved sidecar was re-attached). The Rust planner sends only
    // a pick that changed, so a periodic refresh re-issues nothing.
    dispatch({ type: "replanSelections" }, { only: [sessionId] });
  }

  const controller: ParametersController = {
    view: state,
    viewPlayback: deps.viewPlayback ?? null,
    snapshot: () => state(),

    openParameters(cellId, tab = "audio") {
      openFor(cellId, tab);
    },

    close() {
      state.set({ ...state(), isOpen: false });
    },

    setTab(tab) {
      state.set({ ...state(), tab });
    },

    setScope(scope) {
      state.set({ ...state(), scope });
      publish();
    },

    copyAudio() {
      const primary = state().primary;
      if (primary === null) return;
      copiedAudio = {
        channelMode: primary.audioChannelMode,
        effects: primary.audioEffects,
      };
      state.set({ ...state(), copied: { audio: true, subtitles: copiedSubtitles !== null }, notice: PARAMETERS_LABELS.copiedAudio });
    },

    copySubtitles() {
      const primary = state().primary;
      if (primary === null) return;
      copiedSubtitles = { style: primary.subtitleStyle };
      state.set({ ...state(), copied: { audio: copiedAudio !== null, subtitles: true }, notice: PARAMETERS_LABELS.copiedSubtitles });
    },

    copyViewPlayback() {
      deps.viewPlayback?.copySelected();
    },

    paste() {
      const viewCopied = deps.viewPlayback?.view().copied === true;
      if (copiedAudio === null && copiedSubtitles === null && !viewCopied) {
        state.set({ ...state(), notice: PARAMETERS_LABELS.nothingCopied });
        return;
      }
      if (viewCopied) deps.viewPlayback?.paste();
      if (copiedAudio !== null) {
        dispatch({ type: "audioChannelMode", mode: copiedAudio.channelMode });
        dispatch({ type: "replaceEffects", effects: copiedAudio.effects });
      }
      if (copiedSubtitles !== null) {
        dispatch({ type: "replaceStyle", style: copiedSubtitles.style });
      }
      state.set({ ...state(), notice: PARAMETERS_LABELS.pasted });
    },

    stepAudioDelay(deltaMs) {
      dispatch({ type: "audioDelayStep", deltaMs });
    },

    resetAudioDelay() {
      dispatch({ type: "resetAudioDelay" });
    },

    stepSubtitleDelay(deltaMs) {
      dispatch({ type: "subtitleDelayStep", deltaMs });
    },

    resetSubtitleDelay() {
      dispatch({ type: "resetSubtitleDelay" });
    },

    chooseAudioTrack(value) {
      dispatch({ type: "audioSelection", selection: audioSelectionOf(value) });
    },

    chooseSubtitleTrack(value) {
      dispatch({ type: "subtitleSelection", selection: subtitleSelectionOf(value) });
    },

    cycleAudio() {
      const primary = state().primary;
      if (primary === null) return;
      const list = state().tracks.audio;
      if (list.length === 0) return;
      // mpv's own `cycle audio` order: the file's tracks, then `no`, then
      // round again. `Disabled` on a sound-only file is a `Leave` pick in the
      // planner, so mpv keeps playing rather than ending the file (upstream's
      // guard, `mpv_player/player.py:2064-2072`).
      const order = [...list.map((track) => track.id), "off"];
      const current = audioSelectValue(primary.audioSelection);
      const index = order.indexOf(current);
      const next = order[(index + 1) % order.length];
      if (next === "off") {
        dispatch({ type: "audioSelection", selection: { kind: "disabled" } });
        return;
      }
      dispatch({ type: "audioSelection", selection: { kind: "track", id: Number(next) } });
    },

    cycleSubtitles() {
      const primary = state().primary;
      if (primary === null) return;
      const list = state().tracks.subtitles;
      const current = subtitleSelectValue(primary.subtitleSelection);
      if (list.length === 0) {
        dispatch({ type: "subtitleSelection", selection: { kind: "disabled" } });
        return;
      }
      // As mpv's `cycle sub`: every track, then off, then round again.
      const order = [...list.map((track) => track.id), "off"];
      const index = order.indexOf(current);
      const next = order[(index + 1) % order.length];
      if (next === "off") {
        dispatch({ type: "subtitleSelection", selection: { kind: "disabled" } });
        return;
      }
      dispatch({ type: "subtitleSelection", selection: { kind: "track", id: Number(next) } });
    },

    async addExternalAudio() {
      const picked = await deps.pickExternalAudio?.();
      if (picked === undefined || picked === null) return;
      const files = typeof picked === "string" ? [picked] : picked;
      for (const file of files) {
        dispatch({ type: "externalAudio", file });
      }
    },

    async removeExternalAudio(file) {
      dispatch({ type: "removeExternalAudio", file });
    },

    async addExternalSubtitle() {
      const picked = await deps.pickExternalSubtitle?.();
      if (typeof picked !== "string" || picked === "") return;
      dispatch({ type: "externalSubtitle", file: picked });
    },

    async removeExternalSubtitle(file) {
      dispatch({ type: "removeExternalSubtitle", file });
    },

    async attachExternalSubtitle(sessionId, file) {
      surfaceFor(sessionId);
      const sessionTargets = targets();
      if (!sessionTargets.includes(sessionId)) sessionTargets.push(sessionId);
      dispatch({ type: "externalSubtitle", file }, { only: sessionTargets });
    },

    setEncoding(encoding) {
      dispatch({ type: "encoding", value: encoding });
    },

    setAudioChannelMode(mode) {
      dispatch({ type: "audioChannelMode", mode });
    },

    setEqPreset(preset) {
      dispatch({ type: "effectsPreset", preset });
    },

    setEqBand(index, value, flush = true) {
      dispatch({ type: "eqBand", index, value, flush, nowMs: now() });
    },

    setPreamp(value, flush = true) {
      dispatch({ type: "preamp", value, flush, nowMs: now() });
    },

    setLevelling(levelling) {
      dispatch({ type: "levelling", value: levelling });
    },

    setNightMode(on) {
      dispatch({ type: "nightMode", value: on });
    },

    resetEffects() {
      dispatch({ type: "resetEffects" });
    },

    setStyleField(field, value) {
      dispatch({ type: "styleField", field, value });
    },

    resetStyle() {
      dispatch({ type: "resetStyle" });
    },

    setVolume(percent) {
      dispatch({ type: "volume", percent });
    },

    setVolumeMax(percent) {
      dispatch({ type: "volumeMax", percent });
    },

    setMuted(muted) {
      dispatch({ type: "muted", muted });
    },

    refreshTracks(sessionId) {
      refreshTracks(sessionId);
    },

    setTracks(sessionId, tracks, trackListJson) {
      const surface = surfaceFor(sessionId);
      surface.tracks = tracks;
      if (trackListJson !== undefined) {
        surface.trackListJson = trackListJson;
        // A new list may resolve the same selection to a different id.
        surface.appliedPlan = null;
      }
      publish();
    },

    configureSession(sessionId, config) {
      const surface = surfaceFor(sessionId);
      const report = deps.bridge.configure(surface.handle, config);
      if (report === null) return;
      if (report.state !== undefined) surface.params = report.state;
      if (report.unavailable !== undefined) surface.unavailable = report.unavailable;
      surface.note = report.note === undefined ? surface.note : report.note;
      const commands = report.commands ?? [];
      if (commands.length > 0) {
        const executed = deps.bridge.execute(sessionId, commands);
        state.set({
          ...state(),
          lastCommands: commands.map(describeCommand),
          notice: executed.ok ? null : (executed.error ?? "the player refused a command"),
        });
      }
      publish();
    },

    applySelectionPlan(sessionId) {
      // The session is asked first: an id that closed meanwhile answers
      // cleanly, and no surface is created for it.
      const json = deps.bridge.trackList(sessionId);
      if (json === null) {
        return { ok: false, commands: [], error: "unknown session" };
      }
      const surface = surfaceFor(sessionId);
      surface.tracks = deps.bridge.parseTracks(json);
      surface.trackListJson = json;
      const plan = deps.bridge.resolvePlan(surface.params, json);
      if (!plan.ok) {
        publish();
        return { ok: false, commands: [], error: plan.error ?? "the plan could not be resolved" };
      }
      const commands = plan.commands ?? [];
      // A refresh that changes nothing runs nothing: the plan is a function of
      // the model and the track list, so an equal plan is already in force.
      const key = JSON.stringify(commands);
      if (surface.appliedPlan === key) {
        publish();
        return { ok: true, commands: [] };
      }
      let ran: string[] = [];
      if (commands.length > 0) {
        const executed = deps.bridge.execute(sessionId, commands);
        if (!executed.ok) {
          return { ok: false, commands: [], error: executed.error ?? "the player refused a command" };
        }
        ran = commands.map(describeCommand);
      }
      surface.appliedPlan = key;
      state.set({ ...state(), lastCommands: ran });
      publish();
      return { ok: true, commands: ran };
    },

    forget(sessionId) {
      deps.viewPlayback?.forget(sessionId);
      const surface = surfaces.get(sessionId);
      if (surface === undefined) return;
      deps.bridge.destroy(surface.handle);
      surfaces.delete(sessionId);
      publish();
    },
  };

  return controller;
}

/** The parameters a session starts with when the shell gives none. */
export function defaultParams(): AvSnapshot {
  return {
    audioSelection: { kind: "default" },
    subtitleSelection: { kind: "disabled" },
    audioDelayMs: 0,
    subtitleDelayMs: 0,
    audioChannelMode: "unset",
    audioEffects: {
      levelling: "off",
      is_night_mode: false,
      eq_preset: "off",
      eq_preamp: 0,
      eq_bands: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    },
    subtitleStyle: {
      size: 100,
      margin: 0,
      color: "#ffffff",
      font: "",
      bold: false,
      outline: "normal",
      outline_color: "#000000",
      shadow: true,
      shadow_color: "#000000",
      background: false,
      background_color: "#000000",
    },
    subtitleEncoding: "",
    externalAudio: [],
    externalSubtitles: [],
    audioLanguages: "",
    subtitleLanguages: "",
    discoverAudio: true,
    discoverSubtitles: true,
    volume: 1,
    volumeMax: 100,
    isMuted: false,
  };
}

/** A readable one-line form of a command, for the diagnostics line. */
export function describeCommand(command: AvCommand): string {
  switch (command.op) {
    case "set":
      return `set ${command.name} ${command.value}`;
    case "command":
      return command.args.join(" ");
    case "track":
      return `${command.kind} ${command.id === null ? "off" : command.id}`;
    case "volume":
      return `volume ${command.percent}`;
    case "volumeMax":
      return `volume-max ${command.percent}`;
    case "muted":
      return `mute ${String(command.muted)}`;
    default:
      return "unknown";
  }
}
