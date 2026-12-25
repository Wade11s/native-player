// The wire shapes of the Parameters Audio & Subtitles panel (P2.2, issue #17).
//
// The Rust side (`ext/player-core/src/avparams/`) owns the parameters value,
// the validation and the command planning; these types describe the JSON it
// answers, not a second model. `AvSnapshot` is the parameters object
// `AudioSubParams.state` / `.action` return; `AvCommand` is one entry of the
// `commands` array `AudioSubParams.execute` runs through `PlayerSession`.

/** The tabs of the inspector; Playback and View arrive in P2.3. */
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
