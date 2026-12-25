import type { JSX } from "nsh";
import { Switch as BaseSwitch } from "nsh/base";
import { motion } from "./motion";

export interface SwitchProps {
  /** On or off: the app owns the value and passes back what `onChange` asks. */
  checked: boolean;
  /** No presses; `disabled:` styles apply to the parts. */
  disabled?: boolean;
  /** What screen readers say: what the switch turns on. */
  accessibilityLabel?: string;
  /** A stable id for tests. */
  testID?: string;
  /** The caller's layout classes. */
  class?: string;
  /** A label after the track, which screen readers say too. */
  children?: JSX.Element;
  /** The switch asks for the opposite of `checked`. */
  onChange?: (event: { checked: boolean }) => void;
}

/**
 * The app's switch: a `nsh/base` `Switch` with the track and thumb drawn
 * (an unstyled switch is invisible). The thumb travels on a transform
 * transition; reduced motion makes it jump at once.
 */
export function Switch(props: SwitchProps) {
  return (
    <BaseSwitch
      checked={props.checked}
      disabled={props.disabled}
      accessibilityLabel={props.accessibilityLabel}
      testID={props.testID}
      onChange={props.onChange}
      class={`flex-row items-center gap-2 ${props.class ?? ""}`}
      trackClass={`h-6 w-10 items-start justify-center rounded-full p-0.5 bg-input transition-colors duration-[${motion.fast}ms] ease-out checked:bg-primary motion-reduce:transition-none`}
      thumbClass={`size-5 rounded-full bg-background shadow-sm transition-transform duration-[${motion.fast}ms] ease-in-out checked:translate-x-4 motion-reduce:transition-none disabled:opacity-50`}
    >
      {props.children}
    </BaseSwitch>
  );
}
