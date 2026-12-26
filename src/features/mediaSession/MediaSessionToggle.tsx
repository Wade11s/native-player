// The media keys setting's row (P2.7, issue #22): upstream's
// "Control playback with media keys globally" switch, as a controlled
// component.
//
// It owns no state: the shell (or the preview) passes `enabled` and receives
// `onChange`, so the controller's signal is the only owner — the reactivity
// rule this repo holds to. The label is the switch's `accessibilityLabel` too,
// so the control is reachable by name from a screen reader and from a headless
// test (`app.press("label:…")`).
//
// The setting it stands for is persisted by the controller through the port, in
// this feature's own `media-session.json` (never `settings.json`), and only when
// the session was created with a data directory (ADR 0018).

import { Text, View } from "nsh";

import { Switch } from "../../ui";

import { MEDIA_KEYS_LABEL } from "./types";

/** What the toggle needs. */
export interface MediaSessionToggleProps {
  /** The setting's value (the shell owns it). */
  enabled: boolean;
  /** The user flipped the switch. */
  onChange: (event: { checked: boolean }) => void;
  /** No presses (e.g. while the session is being created). */
  disabled?: boolean;
  /** The switch's stable id; defaults to `media-session-background-switch`. */
  switchTestID?: string;
  /** The row's stable id; defaults to `media-session-toggle`. */
  testID?: string;
  /** The label, when a caller wants its own (defaults to upstream's). */
  label?: string;
  /** The caller's layout classes. */
  class?: string;
}

/**
 * A labelled switch row: the upstream label, the switch, and a muted line that
 * says what it does while it is on (the Control Center widget and the media
 * keys) — text, never an icon or an emoji glyph.
 */
export function MediaSessionToggle(props: MediaSessionToggleProps) {
  const label = props.label ?? MEDIA_KEYS_LABEL;
  return (
    <View testID={props.testID ?? "media-session-toggle"} class={`flex-col gap-1 ${props.class ?? ""}`}>
      <Switch
        checked={props.enabled}
        disabled={props.disabled}
        accessibilityLabel={label}
        testID={props.switchTestID ?? "media-session-background-switch"}
        onChange={props.onChange}
      >
        <Text class="text-sm text-foreground">{label}</Text>
      </Switch>
      <Text class="text-xs text-muted-foreground">
        {props.enabled
          ? "This app answers the keyboard's media keys and the Control Center widget."
          : "Media keys go to whichever app the system plays."}
      </Text>
    </View>
  );
}
