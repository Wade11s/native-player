// The wire shapes of the Parameters Audio & Subtitles panel (P2.2, issue #17).
//
// The Rust side (`ext/player-core/src/avparams/`) owns the parameters value,
// the validation and the command planning; these types describe the JSON it
// answers, not a second model. `AvSnapshot` is the parameters object
// `AudioSubParams.state` / `.action` return; `AvCommand` is one entry of the
// `commands` array `AudioSubParams.execute` runs through `PlayerSession`.

/** The tabs of the inspector. */
export type TabId = "playback" | "audio" | "subtitles" | "view";

/** Which cells a change goes to (`video_parameters_each.py`). */
export type ScopeMode = "cell" | "all";

/** One of upstream's `AudioSelection` tagged choices. */
export type AudioSelection =
  | { kind: "default" }
  | { kind: "preferred" }
  | { kind: "disabled" }
  | { kind: "track"; id: number }
  | { kind: "language"; tag: string }
  | { kind: "external"; file: string; track?: number };

/** One of upstream's `SubtitleSelection` tagged choices. */
export type SubtitleSelection =
  | { kind: "disabled" }
  | { kind: "preferred" }
  | { kind: "default" }
  | { kind: "track"; id: number }
  | { kind: "language"; tag: string }
  | { kind: "external"; file: string; track?: number }
  | { kind: "site"; language: string; source?: string };

/** The equalizer, levelling and night mode (`models/audio_effects.py`). */
export interface AudioEffects {
  levelling: "off" | "light" | "strong";
  is_night_mode: boolean;
  eq_preset: string;
  eq_preamp: number;
  eq_bands: number[];
}

/** The subtitle style (`models/subtitle_style.py`). */
export interface SubtitleStyle {
  size: number;
  margin: number;
  color: string;
  font: string;
  bold: boolean;
  outline: "none" | "thin" | "normal" | "thick";
  outline_color: string;
  shadow: boolean;
  shadow_color: string;
  background: boolean;
  background_color: string;
}

/** One cell's Audio & Subtitles parameters (the Rust `AvParams` value). */
export interface AvSnapshot {
  audioSelection: AudioSelection;
  subtitleSelection: SubtitleSelection;
  audioDelayMs: number;
  subtitleDelayMs: number;
  audioChannelMode: string;
  audioEffects: AudioEffects;
  subtitleStyle: SubtitleStyle;
  subtitleEncoding: string;
  externalAudio: string[];
  externalSubtitles: string[];
  audioLanguages: string;
  subtitleLanguages: string;
  discoverAudio: boolean;
  discoverSubtitles: boolean;
  volume: number;
  volumeMax: number;
  isMuted: boolean;
}

/** One track the Select offers, as `AudioSubParams.parseTracks` labels it. */
export interface TrackOption {
  id: string;
  label: string;
}

/** The tracks of the open file, by kind. */
export interface TrackSet {
  audio: TrackOption[];
  subtitles: TrackOption[];
}

/** One mpv call the controller must run (`SessionCommand::to_json`). */
export type AvCommand =
  | { op: "set"; name: string; value: string }
  | { op: "command"; args: string[] }
  | { op: "track"; kind: "audio" | "subtitle"; id: number | null }
  | { op: "volume"; percent: number }
  | { op: "volumeMax"; percent: number }
  | { op: "muted"; muted: boolean };

/** Upstream's fixed lists the panel renders (the Rust `catalog()`). */
export interface ParametersCatalog {
  presets: { key: string; label: string; preamp: number; bands: number[] }[];
  presetLabels: [string, string][];
  bandsHz: number[];
  bandLabels: string[];
  eqBandMin: number;
  eqBandMax: number;
  eqPreampMin: number;
  eqPreampMax: number;
  levelling: { value: string; label: string }[];
  encodings: { value: string; label: string }[];
  channelModes: string[];
  outlines: string[];
  audioDelay: { minMs: number; maxMs: number; stepMs: number };
  subtitleDelay: { minMs: number; maxMs: number; stepMs: number };
  coalesceMs: number;
  style: SubtitleStyle;
  sizeMin: number;
  sizeMax: number;
}

/** A bridge action: one UI change the Rust planner understands. */
export type AvAction =
  | { type: "audioDelay"; valueMs: number }
  | { type: "audioDelayStep"; deltaMs: number }
  | { type: "subtitleDelay"; valueMs: number }
  | { type: "subtitleDelayStep"; deltaMs: number }
  | { type: "resetAudioDelay" }
  | { type: "resetSubtitleDelay" }
  | { type: "audioSelection"; selection: AudioSelection; tracks?: unknown }
  | { type: "subtitleSelection"; selection: SubtitleSelection; tracks?: unknown }
  | { type: "replanSelections"; tracks?: unknown }
  | { type: "audioChannelMode"; mode: string }
  | { type: "effectsPreset"; preset: string }
  | { type: "eqBand"; index: number; value: number; nowMs?: number; flush?: boolean }
  | { type: "preamp"; value: number; nowMs?: number; flush?: boolean }
  | { type: "levelling"; value: string }
  | { type: "nightMode"; value: boolean }
  | { type: "replaceEffects"; effects: AudioEffects }
  | { type: "resetEffects" }
  | { type: "styleField"; field: string; value: string | number | boolean }
  | { type: "replaceStyle"; style: SubtitleStyle }
  | { type: "resetStyle" }
  | { type: "encoding"; value: string; hasSelectedSubtitle?: boolean }
  | { type: "externalAudio"; file: string; track?: number; tracks?: unknown }
  | { type: "removeExternalAudio"; file: string; tracks?: unknown }
  | { type: "externalSubtitle"; file: string; track?: number; tracks?: unknown }
  | { type: "removeExternalSubtitle"; file: string; tracks?: unknown }
  | { type: "volume"; percent: number }
  | { type: "volumeMax"; percent: number }
  | { type: "muted"; muted: boolean }
  | { type: "discovery"; audio?: boolean; subtitles?: boolean }
  | { type: "languages"; audio?: string; subtitles?: string };

/** What one `AudioSubParams.action` answers. */
export interface AvActionReport {
  ok: boolean;
  state?: AvSnapshot;
  commands?: AvCommand[];
  note?: string;
  error?: string;
}

/**
 * What `AudioSubParams.configure` answers: the (unchanged) state, the effects
 * this libmpv lacks for the greyed-out rows, and — when a **late** capability
 * probe invalidated the planned graph — the commands that fix it.
 */
export interface AvConfigureReport {
  ok: boolean;
  state?: AvSnapshot;
  commands?: AvCommand[];
  unavailable?: string[];
  note?: string | null;
  error?: string;
}

/** What `AudioSubParams.resolvePlan` answers: the pre-playback plan. */
export interface AvPlanReport {
  ok: boolean;
  commands?: AvCommand[];
  error?: string;
}

/** What `AudioSubParams.execute` answers. */
export interface ExecuteReport {
  ok: boolean;
  executed?: string[];
  error?: string;
}

/**
 * The Rust module, as the controller uses it. Tests wrap the real module (to
 * record `execute`) or stand in a fake; the panel never calls mpv itself.
 */
export interface ParametersBridge {
  create(params: AvSnapshot): string;
  destroy(handle: string): void;
  state(handle: string): AvSnapshot | null;
  action(handle: string, action: AvAction): AvActionReport;
  configure(handle: string, config: unknown): AvConfigureReport | null;
  execute(sessionId: string, commands: AvCommand[]): ExecuteReport;
  catalog(): ParametersCatalog;
  parseTracks(trackListJson: string): TrackSet;
  trackList(sessionId: string): string | null;
  resolvePlan(params: AvSnapshot, trackListJson: string): AvPlanReport;
  subtitleOptions(
    params: AvSnapshot,
    view: unknown,
    limits: unknown,
  ): { options: [string, string][]; codepage: string };
}

/** What `ParametersController.applySelectionPlan` answers. */
export interface ApplyPlanResult {
  ok: boolean;
  /** The commands it ran, in order (empty when there was nothing to do). */
  commands: string[];
  error?: string;
}

/** What the panel shows, as one value the view reads. */
export interface ParametersViewState {
  isOpen: boolean;
  tab: TabId;
  scope: ScopeMode;
  cellId: string | null;
  primary: AvSnapshot | null;
  tracks: TrackSet;
  catalog: ParametersCatalog | null;
  copied: { audio: boolean; subtitles: boolean };
  note: string | null;
  lastCommands: string[];
  notice: string | null;
  /** The effects this libmpv lacks (`AudioSubParams.configure`), by their
   * `AudioEffects` field names: the rows the tab greys out. */
  unavailable: string[];
  /** The computed `sub-pos` / `sub-margin-x` / `sub-scale` the subtitle style
   * gives on a 720-high picture, for the layout line. */
  layout: { subPos: string; subMarginX: string; subScale: string } | null;
}


// ---------------------------------------------------------------------------
// View & Playback parameters (P2.3, issue #18)
//
// The wire shapes of the Rust `ViewPlaybackParams` module. The keys are
// upstream's `.gpls` field names (snake_case), so the same object is what the
// shell writes back into a `Video` record; no second model is kept here.
// ---------------------------------------------------------------------------

/** The View tab's value (`view_playback/state.rs` `ViewState`). */
export interface ViewParamsWire {
  cell_view_mode: string;
  aspect_ratio: string;
  picture_scaling: string;
  /** Crop margins, frame pixels per side: left, top, right, bottom. */
  crop: [number, number, number, number];
  crop_ratio: string;
  anchor: string;
  /** Whole frame pixels from the anchor's place. */
  shift: [number, number];
  is_shift_past_edges: boolean;
  scale: number;
  is_zoom_to_cursor: boolean;
  transform: string;
}

/** One picture adjustment or effect (`VideoPicture`). */
export interface PictureWire {
  brightness: number;
  contrast: number;
  saturation: number;
  hue: number;
  gamma: number;
  invert: boolean;
  grayscale: boolean;
  sepia: boolean;
  posterize: boolean;
  sharpen: boolean;
  grain: boolean;
  sepia_amount: number;
  posterize_levels: number;
  sharpen_amount: number;
  grain_amount: number;
}

/** The deinterlace value plus what mpv says about it. */
export interface DeinterlaceWire {
  deinterlace: string;
  deinterlace_mode: string;
  has_auto: boolean;
  is_interlaced: boolean;
  own_active: boolean | null;
}

/** The Playback tab's value. */
export interface PlaybackWire {
  rate: number;
  playback_state: string;
  end_action: string;
  loop_start: number | null;
  loop_end: number | null;
  is_start_random: boolean;
  is_dir_recursive: boolean;
  folder_kinds: string;
  list_end_action: string;
  list_fail_action: string;
  list_fail_wait_sec: number;
}

/** The playlist-level settings the tab exposes (the shell persists them). */
export interface ViewPlaybackSettingsWire {
  zoom_step: number;
  zoom_proportional: boolean;
  seek_precision: string;
}

/** One cell's whole View & Playback parameters, as `ViewPlaybackParams.state` answers. */
export interface ViewPlaybackSnapshot {
  view: ViewParamsWire;
  picture: PictureWire;
  deinterlace: DeinterlaceWire;
  playback: PlaybackWire;
  settings: ViewPlaybackSettingsWire;
  /** What this libmpv cannot do (`AudioSubParams.configure`'s analogue). */
  unavailable: { deinterlace_modes: string[]; picture_fields: string[] };
  /** What mpv is told for the deinterlacing, and the field-picture handoff. */
  deinterlace_options: {
    deinterlace: string;
    vf: string;
    makes_field_pictures: boolean;
  };
  /** The one `vf` chain the current state needs. */
  vf_chain: string;
  is_loop_enabled: boolean;
}

/** One labelled enum choice. */
export interface Choice {
  value: string;
  label: string;
}

/** A picture slider's row. */
export interface PictureField {
  field: string;
  label: string;
  kind: "adjust" | "effect" | "amount";
  min: number;
  max: number;
  default: number | boolean;
}

/** One folder kind and the extensions its scan keeps. */
export interface FolderKindChoice extends Choice {
  extensions: string[];
}

/** A copy group and the fields it carries. */
export interface CopyGroup {
  key: string;
  label: string;
  default: boolean;
  fields: string[];
}

/** The fixed lists the View & Playback tabs render (`ViewPlaybackParams.catalog`). */
export interface ViewPlaybackCatalog {
  constants: {
    min_rate: number;
    max_rate: number;
    min_scale: number;
    max_scale: number;
    shift_step: number;
    max_list_fail_wait_sec: number;
    own_aspect_ratio: string;
    no_crop_ratio: string;
  };
  aspect_presets: string[];
  crop_presets: string[];
  rate_presets: number[];
  view_modes: Choice[];
  anchors: Choice[];
  transforms: Choice[];
  picture_scalings: Choice[];
  end_actions: Choice[];
  list_end_actions: Choice[];
  list_fail_actions: Choice[];
  initial_states: Choice[];
  deinterlace_states: Choice[];
  deinterlace_modes: Choice[];
  seek_precisions: Choice[];
  folder_kinds: FolderKindChoice[];
  copy_groups: CopyGroup[];
  picture_fields: PictureField[];
  picture_property_names: string[];
  deinterlace_mode_filters: Record<string, string>;
}

/** One call the controller runs, from `ViewCommand::to_json`. */
export type ViewPlaybackCommand =
  | { op: "set"; name: string; value: string }
  | { op: "command"; args: string[] }
  | { op: "rate"; rate: number }
  | { op: "transport"; what: "play" | "pause" | "stop" }
  | { op: "end_action"; value: string }
  | { op: "loop"; startMs: number | null; endMs: number | null }
  | { op: "clear_loop" };

/** What one `ViewPlaybackParams.action` answers. */
export interface ViewPlaybackReport {
  ok: boolean;
  state?: ViewPlaybackSnapshot;
  commands?: ViewPlaybackCommand[];
  /** The renderer's new placement, when a view field changed. */
  view?: ViewParamsWire | null;
  note?: string | null;
  error?: string;
}

/** What `ViewPlaybackParams.pasteState` answers. */
export interface ViewPlaybackPasteReport extends ViewPlaybackReport {
  changed?: string[];
}

/** What `ViewPlaybackParams.configure` answers. */
export interface ViewPlaybackConfigureReport {
  ok: boolean;
  state?: ViewPlaybackSnapshot;
  commands?: ViewPlaybackCommand[];
  view?: ViewParamsWire | null;
}

/** What the shell can tell the planner about a session. */
export interface ViewPlaybackConfig {
  frame_size?: [number, number];
  /** The file's own orientation transform, when the track list says one. */
  file_orientation?: string;
  /** The libmpv's FFmpeg filters; `null`/absent means "not probed: assume all". */
  has_filters?: string[] | null;
  has_auto_deinterlace?: boolean;
  is_interlaced?: boolean;
  own_deinterlace_active?: boolean | null;
  length_ms?: number;
}

/** A result of running commands through the real sessions. */
export interface ViewPlaybackExecuteReport {
  ok: boolean;
  executed?: string[];
  error?: string;
}

/** The Rust module, as the controller uses it (tests can wrap or fake it). */
export interface ViewPlaybackBridge {
  create(params: unknown): string;
  destroy(handle: string): void;
  state(handle: string): ViewPlaybackSnapshot | null;
  action(handle: string, action: Record<string, unknown>): ViewPlaybackReport;
  configure(handle: string, config: ViewPlaybackConfig): ViewPlaybackConfigureReport | null;
  execute(sessionId: string, commands: ViewPlaybackCommand[]): ViewPlaybackExecuteReport;
  catalog(): ViewPlaybackCatalog;
  copyState(handle: string, groups: string[]): { ok: boolean; payload?: unknown; error?: string };
  pasteState(
    handle: string,
    payload: unknown,
    groups: string[],
  ): ViewPlaybackPasteReport;
  zoomStepped(scale: number, direction: number, percent: number, proportional: boolean): number;
  seekText(stepMs: number): string;
  seekStepMs(seconds: number): number;
  goTo(text: string): [string, number] | null;
  loopText(timeMs: number | null): string;
  parseTime(text: string): number | null;
  pictureLabel(field: string): string;
  signed(value: number): string;
  cropMargins(
    ratio: string,
    frameWidth: number,
    frameHeight: number,
    transform: string,
  ): { crop: [number, number, number, number]; crop_ratio: string };
}

/**
 * The renderer's placement sink: what the View tab changes about where the
 * picture is drawn (#11's geometry, #4's `VideoGrid`), never an mpv option.
 * Tests inject a recorder.
 */
export interface ViewSink {
  apply(sessionId: string, view: ViewParamsWire): void;
}

/** What the View & Playback panels show, as one value. */
export interface ViewPlaybackViewState {
  /** Whether this run can call the Rust module (pure headless, targets skipped). */
  available: boolean;
  /** The session the panel shows. */
  sessionId: string | null;
  snapshot: ViewPlaybackSnapshot | null;
  catalog: ViewPlaybackCatalog | null;
  /** The copy groups Paste carries. */
  copyGroups: string[];
  /** Whether a payload has been copied. */
  copied: boolean;
  lastCommands: string[];
  notice: string | null;
  note: string | null;
}
