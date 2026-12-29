import { Image, token } from "nsh";
import activity from "../assets/icons/activity.svg";
import bookmark from "../assets/icons/bookmark.svg";
import chevronDown from "../assets/icons/chevron-down.svg";
import circleX from "../assets/icons/circle-x.svg";
import close from "../assets/icons/close.svg";
import folderOpen from "../assets/icons/folder-open.svg";
import globe from "../assets/icons/globe.svg";
import keyboard from "../assets/icons/keyboard.svg";
import layoutGrid from "../assets/icons/layout-grid.svg";
import listVideo from "../assets/icons/list-video.svg";
import maximize from "../assets/icons/maximize.svg";
import moon from "../assets/icons/moon.svg";
import mousePointer from "../assets/icons/mouse-pointer.svg";
import pause from "../assets/icons/pause.svg";
import play from "../assets/icons/play.svg";
import plus from "../assets/icons/plus.svg";
import settings from "../assets/icons/settings.svg";
import skipBack from "../assets/icons/skip-back.svg";
import slidersHorizontal from "../assets/icons/sliders-horizontal.svg";
import skipForward from "../assets/icons/skip-forward.svg";
import sun from "../assets/icons/sun.svg";
import volume2 from "../assets/icons/volume-2.svg";
import volumeX from "../assets/icons/volume-x.svg";

/**
 * The icon family the app draws (`src/assets/icons/*.svg`).
 *
 * The outline vectors below are the official Lucide icons, extracted verbatim
 * from `nsh-icon-lucide` 0.2.6 (generated from Lucide 1.43.0, ISC License —
 * see `src/assets/icons/LICENSE-lucide.txt`) and kept as tint-mask SVG assets:
 * their strokes are black and `Icon`'s `tintColor` supplies the rendered
 * color, so every icon follows the theme. They are drawn here, through `ui`'s
 * single `<Image>` tint pipeline, because the native `nsh-icon` crate declares
 * an open `nsh-core >= 0.7` requirement that Cargo resolves as a second
 * `nsh-core` beside NSH 0.10.1 (ADR 0031); features keep importing only
 * `Icon` from `src/ui`, so moving to `nsh-icon` later is a one-file swap.
 */
const icons = {
  sun,
  moon,
  "chevron-down": chevronDown,
  play,
  pause,
  "volume-2": volume2,
  "volume-x": volumeX,
  close,
  "skip-back": skipBack,
  "skip-forward": skipForward,
  maximize,
  plus,
  "folder-open": folderOpen,
  "list-video": listVideo,
  settings,
  activity,
  bookmark,
  "layout-grid": layoutGrid,
  keyboard,
  "circle-x": circleX,
  "sliders-horizontal": slidersHorizontal,
  globe,
  "mouse-pointer": mousePointer,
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
