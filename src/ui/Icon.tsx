import { Image, token } from "nsh";
import chevronDown from "../assets/icons/chevron-down.svg";
import moon from "../assets/icons/moon.svg";
import sun from "../assets/icons/sun.svg";

/** The icon family the app draws (`src/assets/icons/*.svg`). */
const icons = {
  sun,
  moon,
  "chevron-down": chevronDown,
} as const;

/** An icon of the family. */
export type IconName = keyof typeof icons;

/** The semantic token an icon is drawn in. */
export type IconTone =
  | "foreground"
  | "muted-foreground"
  | "primary"
  | "primary-foreground"
  | "overlay-text"
  | "overlay-accent";

/** The style of an `Icon`, from its current props. Called inside the JSX
 * `style` expression so a bound `tone`/`size` restyles the icon reactively
 * (a value read in a component body would be a stale snapshot). */
function iconStyle(props: IconProps): { width: number; height: number; tintColor: string } {
  const size = props.size ?? 16;
  return { width: size, height: size, tintColor: token(props.tone ?? "foreground") };
}

export interface IconProps {
  /** Which icon of the family to draw. */
  name: IconName;
  /** Its size in points (default 16). */
  size?: number;
  /** The semantic color it draws in (default `foreground`). */
  tone?: IconTone;
  /** The caller's layout classes. */
  class?: string;
  /** A stable id for tests. */
  testID?: string;
}

/**
 * An icon of the app's single SVG family, recolored from a semantic token.
 * Never a text glyph or an emoji. Decorative inside a labelled control;
 * an icon-only button carries its own `accessibilityLabel`.
 */
export function Icon(props: IconProps) {
  return (
    <Image src={icons[props.name]} style={iconStyle(props)} class={props.class} testID={props.testID} />
  );
}
