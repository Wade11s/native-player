// The overlay's user-visible text, translated (P3.4, issue #28).
//
// `src/features/overlay/` is owned by P1.6, so this file is the adapter seam it
// can adopt without an edit: the controls of a cell's overlay take their
// `accessibilityLabel`/`tooltip` from here, and every call translates at render
// time (never into a constant), so a language switch updates a mounted overlay.
//
// The sources are upstream's own overlay/action strings where they exist
// (`Play`, `Pause`, `Mute`, `Unmute`, `Volume` are in GridPlayer's catalogs), so
// German/Japanese/French show a real translation; a string upstream does not
// have (`Close Video`) renders as English, which is the fallback policy of
// issue #28's acceptance criterion 3.

import { tSource } from "./t";

/** The overlay controls whose label this build translates. */
export type OverlayLabel =
  | "play"
  | "pause"
  | "mute"
  | "unmute"
  | "volume"
  | "closeVideo"
  | "fullscreen"
  | "previousFile"
  | "nextFile"
  | "seekBackward"
  | "seekForward"
  | "loop";

/** The English source string of each overlay label. */
const OVERLAY_SOURCES: Record<OverlayLabel, string> = {
  play: "Play",
  pause: "Pause",
  mute: "Mute",
  unmute: "Unmute",
  volume: "Volume",
  closeVideo: "Close Video",
  fullscreen: "Fullscreen",
  previousFile: "Previous File",
  nextFile: "Next File",
  seekBackward: "Seek Backward",
  seekForward: "Seek Forward",
  loop: "Loop",
};

/** One overlay label's text, in the language the app shows. */
export function overlayLabel(label: OverlayLabel): string {
  return tSource(OVERLAY_SOURCES[label]);
}

/**
 * The play/pause control's label for the cell's state (upstream's overlay
 * shows `Pause` while playing and `Play` while paused).
 */
export function overlayPlaybackLabel(playing: boolean): string {
  return playing ? overlayLabel("pause") : overlayLabel("play");
}

/** The mute control's label for the cell's state. */
export function overlayMuteLabel(muted: boolean): string {
  return muted ? overlayLabel("unmute") : overlayLabel("mute");
}

/**
 * Every overlay label, translated now — for a screen that renders a whole
 * overlay at once. Call it in the render (or take single labels with
 * `overlayLabel`), never into a module-level constant.
 */
export function localizedOverlayLabels(): Record<OverlayLabel, string> {
  const labels = {} as Record<OverlayLabel, string>;
  for (const label of Object.keys(OVERLAY_SOURCES) as OverlayLabel[]) {
    labels[label] = overlayLabel(label);
  }
  return labels;
}

/** Any English source string as overlay text (`tooltip`/`accessibilityLabel`). */
export function overlayTooltipText(source: string): string {
  return tSource(source);
}
