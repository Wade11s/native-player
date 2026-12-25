# NativePlayer Design System

The app's design standards, semantic tokens, motion tokens, and per-screen
motion inventories. Established in `P0.1` before the first screen; every later
issue extends this document before writing screen code (see `AGENTS.md` §5 and
`docs/SPEC.md` §9.1).

## Visual direction

- **Media-first dark canvas.** The window is a video wall first: the grid area
  (`video-bg`) is near-black in both appearances so letterboxed video reads the
  same in light and dark, and chrome (cards, menus, dialogs) floats above it.
- **Compact desktop density.** macOS-only, pointer + keyboard first: controls
  24–32 pt tall (32 default), rows 28–36 Pt, small radii (8 pt `--radius`),
  sharp cell edges (0 px on video cells; the grid is the content, not a card).
- **Native AppKit chrome.** The system title bar and traffic lights stay; the
  app's own surfaces (cards, popups, dialogs) follow `colorScheme` (`system`,
  user-toggleable), never custom window chrome.
- **One accent.** A calm blue-violet accent for the single primary action of a
  group (Open, Apply). Destructive stays for data loss only. No per-cell
  palette colors: a playing-cell highlight comes from `overlay-accent`, and any
  user data color (a video's `color` label) stays data.

## Targets

| Target | Density | Input |
|---|---|---|
| macOS desktop (only v1 target) | Compact: controls 24–32 pt, text `text-sm` base | Pointer + keyboard, hover everywhere, visible `focus-visible:` |

## Semantic theme tokens

Defined in `theme.json` (`nsh.json` `"theme"`), shadcn `cssVars` format with
`theme` / `light` / `dark` sections. Presentation code uses token classes
(`bg-background`) or `token("…")`; raw hex/RGB/HSL lives only here.

| Token | Role | Light | Dark |
|---|---|---|---|
| `background` | App/chrome surface | `oklch(0.985 0 0)` | `oklch(0.16 0 0)` |
| `foreground` | Chrome text | `oklch(0.205 0 0)` | `oklch(0.96 0 0)` |
| `card` / `card-foreground` | Cards, inspectors over the canvas | `oklch(1 0 0)` / `oklch(0.205 0 0)` | `oklch(0.205 0 0)` / `oklch(0.96 0 0)` |
| `popover` / `popover-foreground` | Menus, selects, combo popups | `oklch(1 0 0)` / `oklch(0.205 0 0)` | `oklch(0.205 0 0)` / `oklch(0.96 0 0)` |
| `primary` / `primary-foreground` | The one primary action | `oklch(0.55 0.19 258)` / `oklch(0.985 0 0)` | `oklch(0.68 0.15 258)` / `oklch(0.16 0 0)` |
| `secondary` / `secondary-foreground` | Quiet filled action | `oklch(0.96 0 0)` / `oklch(0.235 0 0)` | `oklch(0.24 0 0)` / `oklch(0.96 0 0)` |
| `muted` / `muted-foreground` | Disabled/secondary text, rails | `oklch(0.96 0 0)` / `oklch(0.52 0 0)` | `oklch(0.24 0 0)` / `oklch(0.68 0 0)` |
| `accent` / `accent-foreground` | Hover wash on rows/items | `oklch(0.94 0.01 258)` / `oklch(0.235 0 0)` | `oklch(0.28 0.02 258)` / `oklch(0.96 0 0)` |
| `destructive` / `destructive-foreground` | Data-loss actions | `oklch(0.577 0.245 27.3)` / `oklch(0.985 0 0)` | `oklch(0.704 0.191 22.2)` / `oklch(0.985 0 0)` |
| `border` / `input` | Hairlines, field borders | `oklch(0.91 0 0)` / `oklch(0.91 0 0)` | `oklch(1 0 0 / 10%)` / `oklch(1 0 0 / 15%)` |
| `ring` | Keyboard focus ring | `oklch(0.55 0.19 258)` | `oklch(0.6 0.13 258)` |
| `video-bg` | The video grid canvas (dark in both) | `oklch(0.13 0 0)` | `oklch(0.09 0 0)` |
| `overlay-surface` | Scrim/panel over video (tiers) | `oklch(0 0 0 / 55%)` | `oklch(0 0 0 / 55%)` |
| `overlay-text` | Text over video overlays | `oklch(0.98 0 0)` | `oklch(0.98 0 0)` |
| `overlay-accent` | Accent drawn over video overlays | `oklch(0.65 0.16 258)` | `oklch(0.68 0.15 258)` |

Geometry: `radius` = `0.5rem` (8 pt). Spacing/type use the Tailwind scale
(`p-2`, `gap-3`, `text-sm`) — never arbitrary point values.

## Typography and density

- Base text `text-sm` (14 pt) in chrome; `text-xs` for timestamps/meta;
  `text-base font-semibold` for the shell title. The user's text size
  (`fontScale()`) scales everything.
- Controls: 32 pt tall default (`h-8`), 24 pt small (`h-6`); icon buttons
  `size-8`, icons 16 pt (`size-4`).
- Video cells: edge-to-edge, `rounded` 0 (sharp), the grid fills the window.

## The `ui` layer (`src/ui/`)

One styled wrapper per `nsh/base` control; features import from `src/ui/`,
never raw `nsh/base`. Components take `variant`, `size`, states and slots —
never colors or radii.

- `Button` — `variant`: `primary | secondary | outline | ghost | destructive`;
  `size`: `sm | md | icon`. Press feedback and focus ring built in.
- `Switch` — styled `track`/`thumb` parts (an unstyled switch is invisible).
- `Slider` — styled `track`/`indicator`/`range`/`thumb` parts.
- `Field` — visible label above a styled `Input`, help/error line below.
- `Icon` — one SVG family (`src/assets/icons/*.svg`, black-fill originals,
  recolored with `tintColor`), never text glyphs or emoji.
- `motion.ts` — the motion tokens below, as the single source components use.

## Motion tokens

Defined in `src/ui/motion.ts`; Tailwind classes in `src/ui` hard-code the same
values via `duration-[...]`. Reduced motion: every token collapses to instant
(`motion-reduce:transition-none`, motions skipped with `reduceMotion()`).

| Token | Value | For |
|---|---|---|
| `instant` | 120 ms | Hover washes, color-only changes |
| `fast` | 180 ms | Press settle, control state changes |
| `base` | 240 ms | Glyph swaps, a selection sliding |
| `slow` | 360 ms | Reveals: the shell card, menus opening |
| Easings | ease-out entering, ease-in-out moving, soft settle `cubic-bezier(0.22, 1, 0.36, 1)` for presses | |
| Press scale | 0.97 (control), 0.95 (icon button) | |
| Enter distance | 8 pt rise, 0.97 scale | |

## Motion inventory — Bootstrap shell (`App.tsx`, `P0.1`)

Written before the shell code. Every line was verified in the off-screen native
host (`nsh test --target macos --headless`) plus screenshots in both schemes.

| Change | Motion | Reduced motion |
|---|---|---|
| Shell card appears (app launch) | `createMotion` enter: rise 8 pt + fade, `slow` (360 ms), ease-out | Skipped (`reduceMotion()`): card shows at once |
| Press on any `ui` Button | Whole-button scale 0.97, `fast` (180 ms), soft settle (`transition-transform active:scale-[0.97]`) | Instant: `motion-reduce:transition-none` |
| Hover on Buttons | Translucent wash in, `fast` (180 ms, the control's settle) ease-out (`transition-colors`) | Wash applies, no fade |
| Theme toggle: scheme flips | Card and controls cross-fade colors, `fast` (180 ms) (`transition-colors`) | Instant color swap |
| Theme toggle glyph (sun ↔ moon) | Cross-fade swap, `base` (240 ms) ease-in-out (`transition-opacity` between the two icons) | Instant icon swap |
| Switch thumb travel | `translate-x` on the thumb, `fast` (180 ms) ease-in-out (`transition-transform` on `thumbClass`) | Thumb jumps, no travel |
| Slider thumb / range | Follows the pointer 1:1 while dragging (set, never eased); no transition | Same (already 1:1) |
| Loading / streaming / live surfaces | None on this screen (no async work yet) | — |

## Finishing checklist status (`P0.1` shell)

Verified off-screen in light and dark: radius (8 pt card, 0 px canvas) ✓,
typography (text-sm base, font-semibold title) ✓, spacing (Tailwind scale
only) ✓, alignment (centered card, `items-center` rows) ✓, color (semantic
tokens only; no raw hex in `src/` or `App.tsx`) ✓, hover/pressed/focus-visible
on every control ✓, states (Switch on/off, Slider values) ✓, motion (inventory
above) ✓.
