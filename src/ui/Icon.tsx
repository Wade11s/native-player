import { Image, token } from "nsh";
import moon from "../assets/icons/moon.svg";
import sun from "../assets/icons/sun.svg";

/** The icon family the app draws (`src/assets/icons/*.svg`). */
const icons = {
  sun,
  moon,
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

export interface IconProps {
  /** Which icon of the family to draw. */
  name: IconName;
  /** Its size in points (default 16). */
  size?: number;
  /** The semantic color it draws in (default `foreground`). */
  tone?: IconTone;
  /** The caller's layout classes. */
  class?: string;
}

/**
 * An icon of the app's single SVG family, recolored from a semantic token.
 * Never a text glyph or an emoji. Decorative inside a labelled control;
 * an icon-only button carries its own `accessibilityLabel`.
 */
export function Icon(props: IconProps) {
  const size = props.size ?? 16;
  return (
    <Image
      src={icons[props.name]}
      style={{
        width: size,
        height: size,
        tintColor: token(props.tone ?? "foreground"),
      }}
      class={props.class}
    />
  );
}
