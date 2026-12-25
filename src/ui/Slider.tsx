import { Slider as BaseSlider } from "nsh/base";

/** The value a `Slider` picks: one number, or a `[start, end]` range. */
export type SliderValue = number | [number, number];

export interface SliderProps {
  /** The value (controlled): the app owns it and sets what `onChange` reports. */
  value: SliderValue;
  /** The smallest value (default 0). */
  min?: number;
  /** The largest value (default 100). */
  max?: number;
  /** The step values snap to (default 1). */
  step?: number;
  /** No pointer, keyboard or screen reader changes. */
  disabled?: boolean;
  /** What screen readers say for the thumb. */
  accessibilityLabel?: string;
  /** A stable id for tests. */
  testID?: string;
  /** The caller's layout classes (width: give it `w-…`/`flex-1`). */
  class?: string;
  /** The user changed the value; the app sets it back on `value`. */
  onChange?: (event: { value: SliderValue }) => void;
  /** The change ended (pointer lifted, key step done). */
  onChangeEnd?: (event: { value: SliderValue }) => void;
}

/**
 * The app's slider: a `nsh/base` `Slider` with track, indicator, range and
 * thumb drawn (an unstyled slider is invisible). The thumb follows the
 * pointer 1:1 while dragging — no transition, by design.
 */
export function Slider(props: SliderProps) {
  return (
    <BaseSlider
      value={props.value}
      min={props.min}
      max={props.max}
      step={props.step}
      disabled={props.disabled}
      accessibilityLabel={props.accessibilityLabel}
      testID={props.testID}
      onChange={props.onChange}
      onChangeEnd={props.onChangeEnd}
      class={`w-full ${props.class ?? ""}`}
      trackClass="h-5 items-center justify-center"
      indicatorClass="h-1.5 w-full rounded-full bg-muted"
      rangeClass="rounded-full bg-primary"
      thumbClass="size-3.5 rounded-full bg-background border border-primary shadow-sm hover:bg-accent focus-visible:outline-2 focus-visible:outline-ring disabled:opacity-50"
    />
  );
}
