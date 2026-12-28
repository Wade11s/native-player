import { type JSX, Text } from "nsh";
import { Button as BaseButton, Tooltip } from "nsh/base";
import { motion } from "./motion";

/** What a `Button` means, not how it looks. */
export type ButtonVariant =
  | "primary"
  | "secondary"
  | "outline"
  | "ghost"
  | "destructive";

/** How big a `Button` is. `icon` is square, for an icon-only button. */
export type ButtonSize = "sm" | "md" | "icon";

const variants: Record<ButtonVariant, string> = {
  primary: "bg-primary text-primary-foreground hover:bg-primary/90 active:bg-primary/80",
  secondary:
    "bg-secondary text-secondary-foreground hover:bg-secondary/80 active:bg-secondary/70",
  outline:
    "border border-input bg-background text-foreground hover:bg-accent active:bg-accent/80",
  ghost: "bg-transparent text-foreground hover:bg-accent active:bg-accent/70",
  destructive:
    "bg-destructive text-destructive-foreground hover:bg-destructive/90 active:bg-destructive/80",
};

const sizes: Record<ButtonSize, string> = {
  sm: `h-6 gap-1.5 px-2.5 text-xs active:scale-[${motion.pressScale}]`,
  md: `h-8 gap-2 px-3.5 text-sm active:scale-[${motion.pressScale}]`,
  // An icon button presses deeper than a labelled control (DESIGN.md).
  icon: `size-8 active:scale-[${motion.pressScaleIcon}]`,
};

/** The whole class of a `Button`, from its current props. Called inside the
 * JSX `class` expression so a prop the caller bound to a signal restyles the
 * button (a value read in a component body would be a stale snapshot). */
function buttonClass(props: ButtonProps): string {
  const variant = props.variant ?? "secondary";
  const size = props.size ?? "md";
  return `flex-row items-center justify-center rounded-(--radius) font-medium transition duration-[${motion.fast}ms] ease-[cubic-bezier(${motion.settle.join(",")})] motion-reduce:transition-none focus-visible:outline-2 focus-visible:outline-ring disabled:opacity-50 ${variants[variant]} ${sizes[size]} ${props.class ?? ""}`;
}

/**
 * The app's button: a `nsh/base` `Button` with the app's look, press
 * feedback, focus ring and disabled state built in. Features never style a
 * base button themselves.
 *
 * An icon-only button (`size: "icon"`) must say what it does: its
 * `accessibilityLabel` is required, enforced by the type.
 */
export type ButtonProps = {
  /** The button's meaning (default `secondary`). */
  variant?: ButtonVariant;
  /** No presses, no press feedback. */
  disabled?: boolean;
  /** A stable id for tests. */
  testID?: string;
  /** The caller's layout classes (width, flex, margin). */
  class?: string;
  /** The content: `<Text>` children inherit the variant's color. */
  children?: JSX.Element;
  /** The button was pressed. */
  onPress?: () => void;
  /** A hover hint for the desktop pointer, especially useful on an
   * icon-only button whose glyph may need a word. */
  tooltip?: string;
} & (
  | {
      /** Its size (default `md`). */
      size?: Exclude<ButtonSize, "icon">;
      /** What screen readers say, when its content is not enough. */
      accessibilityLabel?: string;
    }
  | {
      /** An icon-only button. */
      size: "icon";
      /** What screen readers say; required when the content is only an icon. */
      accessibilityLabel: string;
    }
);

/** The hint an element's `tooltip` shows: a `nsh/base` `Tooltip` element,
 * because the host takes an element and never text (text would show nothing).
 * Called inside the JSX expression so a bound `tooltip` updates it. */
function tooltipElement(props: ButtonProps): JSX.Element | undefined {
  if (props.tooltip === undefined) return undefined;
  return (
    <Tooltip class="rounded-(--radius) border border-border bg-popover px-2 py-1 text-xs text-popover-foreground shadow-lg">
      <Text>{props.tooltip}</Text>
    </Tooltip>
  );
}

export function Button(props: ButtonProps) {
  return (
    <BaseButton
      disabled={props.disabled}
      accessibilityLabel={props.accessibilityLabel}
      testID={props.testID}
      onPress={props.onPress}
      tooltip={tooltipElement(props)}
      class={buttonClass(props)}
    >
      {props.children}
    </BaseButton>
  );
}
