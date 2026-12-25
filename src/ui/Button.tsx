import type { JSX } from "nsh";
import { Button as BaseButton } from "nsh/base";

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
  sm: "h-6 gap-1.5 px-2.5 text-xs",
  md: "h-8 gap-2 px-3.5 text-sm",
  icon: "size-8",
};

export interface ButtonProps {
  /** The button's meaning (default `secondary`). */
  variant?: ButtonVariant;
  /** Its size (default `md`; `icon` is for an icon-only button). */
  size?: ButtonSize;
  /** No presses, no press feedback. */
  disabled?: boolean;
  /** What screen readers say; required when the content is only an icon. */
  accessibilityLabel?: string;
  /** A stable id for tests. */
  testID?: string;
  /** The caller's layout classes (width, flex, margin). */
  class?: string;
  /** The content: `<Text>` children inherit the variant's color. */
  children?: JSX.Element;
  /** The button was pressed. */
  onPress?: () => void;
}

/**
 * The app's button: a `nsh/base` `Button` with the app's look, press
 * feedback, focus ring and disabled state built in. Features never style a
 * base button themselves.
 */
export function Button(props: ButtonProps) {
  const variant = props.variant ?? "secondary";
  const size = props.size ?? "md";
  return (
    <BaseButton
      disabled={props.disabled}
      accessibilityLabel={props.accessibilityLabel}
      testID={props.testID}
      onPress={props.onPress}
      class={`flex-row items-center justify-center rounded-(--radius) font-medium transition duration-[180ms] ease-out motion-reduce:transition-none active:scale-[0.97] focus-visible:outline-2 focus-visible:outline-ring disabled:opacity-50 ${variants[variant]} ${sizes[size]} ${props.class ?? ""}`}
    >
      {props.children}
    </BaseButton>
  );
}
