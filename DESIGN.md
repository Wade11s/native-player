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
  `size`: `sm | md | icon`. Press feedback and focus ring built in; an
  icon-only button (`size: "icon"`) requires `accessibilityLabel` (enforced
  by the `ButtonProps` type union).
- `Switch` — styled `track`/`thumb` parts (an unstyled switch is invisible).
- `Slider` — styled `track`/`indicator`/`range`/`thumb` parts.
- `Select` — styled trigger (with chevron icon), popup, list, rows and group
  headers; the popup grows out of its trigger and leaves the same way
  (starting/ending classes), faster.
- `Dialog` — titled dialog with description, body and footer of actions;
  Escape and a backdrop press close it (base defaults), `open` kept in sync
  in `onOpenChange`.
- `Field` — visible label above a styled `Input`, help/error line below.
- `Icon` — one SVG family (`src/assets/icons/*.svg`, black-fill originals,
  recolored with `tintColor`), never text glyphs or emoji. **Approved
  exception**: SVG icon source files may use monochrome black or
  `currentColor` fills/strokes as tint masks; the rendered color always
  comes from a semantic `tintColor` token.
- `motion.ts` — the motion tokens below, as the single source every
  component consumes (class strings interpolate them; no contradicting
  literals).
- `gallery.tsx` — the debug screen the Design Guides ask for: every control
  in its variants and states, driven by `src/ui/gallery.test.tsx`.

## Motion tokens

Defined in `src/ui/motion.ts` and consumed by every `src/ui` component by
interpolation — the single source; no contradicting literals anywhere.
Reduced motion: every token collapses to instant
(`motion-reduce:transition-none`, motions skipped under `reducedMotion`).

| Token | Value | For |
|---|---|---|
| `instant` | 120 ms | Color-only changes: the Select trigger wash, the Field border |
| `fast` | 180 ms | Press settle, control state changes |
| `base` | 240 ms | Glyph swaps, the Select popup |
| `slow` | 360 ms | Reveals: the shell card entrance, dialogs opening |
| Easings | ease-out entering, ease-in-out moving, soft settle `cubic-bezier(0.22, 1, 0.36, 1)` for presses | |
| Press scale | 0.97 (control), 0.95 (icon button) | |
| Enter distance | 8 pt rise, 0.97 scale | |

## Motion inventory — Bootstrap shell (`App.tsx`, `P0.1`)

Written before the shell code. Rows are exercised by the cross-mode tests
(`nsh test` and `nsh test --target macos --headless`): each test step resolves
only after native animations settle. Rows marked ⌾ were additionally
confirmed visually in the curated screenshots (`docs/screenshots/p0.1/`),
captured off-screen through the app's own toggle — never the macOS system
appearance.

| Change | Motion | Reduced motion | Verified |
|---|---|---|---|
| Shell card appears (app launch) | `createMotion` enter: rise 8 pt, fade, from 0.97 scale, `slow` (360 ms), ease-out | Skipped: NSH lands the motion at its end values at once | ⌾ screenshots (end state); `reducedMotion: true` test |
| Press on any `ui` Button | Whole-button scale 0.97 (`icon`: 0.95), `fast` (180 ms), soft settle (`transition` + `ease-[cubic-bezier(0.22,1,0.36,1)]`) | Instant: `motion-reduce:transition-none` | Test steps settle after presses (headless + target) |
| Hover on Buttons / Select trigger | Translucent wash in, `fast` (180 ms, the control's settle) ease-out (`transition-colors`) | Wash applies, no fade | Not separately asserted (no hover verification off-screen) |
| Theme toggle: scheme flips | Card and controls cross-fade colors, `fast` (180 ms) (`transition-colors`) | Instant color swap | ⌾ light and dark screenshots |
| Theme toggle glyph (sun ↔ moon) | Cross-fade swap, `base` (240 ms) ease-in-out (`transition-opacity` between the two icons) | Instant icon swap | ⌾ screenshots show both glyphs |
| Switch thumb travel | `translate-x` on the thumb, `fast` (180 ms) ease-in-out (`transition-transform` on `thumbClass`) | Thumb jumps, no travel | Mute-switch tests flip state (headless + target) |
| Slider thumb / range | Follows the pointer 1:1 while dragging (set, never eased); no transition | Same (already 1:1) | Drag test (headless + target) |
| Select popup opens / closes | Grows from its trigger (`origin-top`, 0.97 scale) and fades in, `base` (240 ms) ease-out; leaves the same way | Appears at once | Gallery test chooses options (headless + target) |
| Dialog opens / closes | Fade (`animation="fade"`), the platform's own timing | The platform's reduced-motion behavior | Gallery test opens, cancel- and Escape-closes (headless + target) |
| Field focus / error border | Border color transition, `instant` (120 ms) ease-out | Instant | Gallery test types and submits (headless + target) |
| Loading / streaming / live surfaces | None on these screens (no async work yet) | — | — |

## Finishing checklist status (`P0.1` shell)

Verified off-screen in light and dark (curated screenshots in
`docs/screenshots/p0.1/`, captured through the app's own toggle — the macOS
system appearance is never touched by tests): radius (8 pt card, 0 px canvas)
✓, typography (text-sm base, font-semibold title) ✓, spacing (Tailwind scale
only) ✓, alignment (centered card, `items-center` rows) ✓, color (semantic
tokens only; the SVG tint-mask exception is the one approved raw-color use,
in icon sources) ✓, hover/pressed/focus-visible on every control ✓, states
(Switch on/off, Slider values, Select choice, Dialog open/closed) ✓, motion
(inventory above, per-row verification status) ✓, reduced motion
(`reducedMotion: true` test: entrance lands at once, every control still
works) ✓.

## Motion inventory — Actions & menus (P1.7)

Written before the screen code (`src/features/actions/`). Every row is
implemented with NSH's own tools; the native menu bar and context menus are
AppKit's and carry the platform's motion.

| Change | Motion | Reduced motion | Verified |
|---|---|---|---|
| Active Cell changes (press, load, close fallback) | Active-cell border colour cross-fades `border-border → border-primary`, 150 ms ease-out (`transition-colors`) on the cell frame; no size, position or shadow change (the media never shifts) | Instant colour swap: `motion-reduce:transition-none` | `Actions.test.tsx`: press A → B swaps the reported border colours; light/dark tokens asserted |
| Show Overlay Border toggled off | No motion: the border class leaves with the setting; the frame keeps `border-border` so the grid does not reflow | Same (no motion to reduce) | `Actions.test.tsx`: cell A and B report the same border colour after the toggle |
| Application menu checkmarks / enabled state follow the Active Cell | Native menu-bar update by replacing the item list inside an `effect`; the platform owns any menu animation | Native | Pure builder tests assert checked/disabled/labels per state; `mod+s` dispatch proves the bar is installed |
| Context menu opens / closes | Native `NSMenu.popup` at the pointer (AppKit's own track-in/fade-out) | Native | `Actions.test.tsx`: right-click B, read entries, choose Mute, menu closes |
| Toggle titles (Play ↔ Pause, Mute ↔ Unmute) | No motion: the label text changes with the state, so scanning the menu says what the action will do | Same | Pure builder tests: A playing → "Pause"/"Unmute"; B paused → "Play"/"Mute" |
| Disabled menu item / disabled shortcut | Native dimming; the dispatch guard refuses the action after the click with no visual change elsewhere | Native | `Actions.test.tsx`: disabled context item rejects; disabled Space dispatches nothing |
| Keyboard shortcut fires | No app motion; the action's own motion (e.g. a seek) is the only feedback | Same | Single-dispatch tests (`dispatch=1` per press) |
| Seek/volume/rate key auto-repeat | No app motion between repeats; each repeat is one bounded step (`+5 s`, 5 %, 0.1×) | Same | Binding `repeat` assertion + five presses → five dispatches, last step unchanged |
| Border setting / theme change | Menu-driven, instant token swap; the active ring uses the new `primary` token | Instant | Light/dark border colours asserted headlessly |

Finishing checklist (P1.7 surfaces): radius (cells keep `--radius`; the 2 pt
ring does not alter it) ✓, typography (menu labels are native; the preview's
diagnostics are 10 px `muted-foreground`) ✓, spacing (8 pt rows in the
preview; menus are native) ✓, alignment (the ring is inside the cell frame,
nothing shifts) ✓, colour (semantic `border-primary`/`border-border` only; no
raw hex) ✓, hover/pressed/focus (menus and key commands are native; the
preview's `src/ui` controls keep their states) ✓, disabled (dimmed item + guard
refuses dispatch) ✓, motion (this inventory; no decorative motion added) ✓,
reduced motion (`motion-reduce:transition-none` on the only transition) ✓.
Screenshots are deferred to the cloud CI native VM under the temporary local
headless-only rule (see `docs/spike/p1.7-actions-verification.md`); no image is
fabricated.

## Motion inventory — Parameters Audio & Subtitles (P2.2)

Written before the tab code (`src/features/parameters/`, issue #17). The
panel's styled layer is the **existing project `src/ui`** (`Button`, `Select`,
`Switch`, `Slider`, `Field`): it is the coherent non-`nsh-longbridge` choice the
issue describes ("build `src/ui/` form wrappers on `nsh/base` controls before
writing the tabs"), and those wrappers already exist from P0.1. No new styled
layer, no `nsh add`, no `nsh-longbridge`. The tab strip is a labeled row of
`src/ui` `Button`s because `src/ui` has no `Tabs` wrapper and `src/ui` is owned
elsewhere; each tab button carries its own `accessibilityLabel` and `testID`.

| Change | Motion | Reduced motion | Verified |
|---|---|---|---|
| Parameters window opens / closes | The window is a non-modal `Window` of kind `panel`: the platform's own panel show/hide. No in-app entrance animation and no layout change in the grid | Platform's | Mounted checks open on Audio and switch tabs; the window itself is deferred to the cloud native VM (`docs/spike/p2.2-audio-sub-verification.md`) |
| Tab switch (Playback / Audio / Subtitles / View) | No slide: the content is replaced, the selected tab's button takes `primary` and the others `ghost`, `transition-colors` `fast` (180 ms) | Instant token swap (`motion-reduce:transition-none` through the `src/ui` Button) | `Parameters.test.tsx`: every tab pressed by its label, Playback/View placeholders asserted |
| Scope switch (This cell / All open cells) | Same `Button` variant cross-fade; the scope text updates in place | Instant | `Parameters.test.tsx`: scope text `cell` → `all` → paste routes to both sessions |
| Copy / Paste press | `src/ui` Button press scale (`motion.pressScale`, `fast`), no other motion; Paste stays disabled until a subset is copied | Press feedback instant | `Parameters.test.tsx`: Paste `enabled()` is false, then true after Copy; notice line appears |
| Audio/subtitle delay step buttons | No motion: the value text changes and the command goes out at once (a delay is judged by ear/eye, not by a transition) | Same | `Parameters.test.tsx`: −500/−50/+50/+500 press → exact seconds command and clamp at ±60000 / ±300000 ms |
| Slider drag (volume, preamp, ten EQ bands, size, raise) | Thumb follows the pointer 1:1 (no easing); the `af`/`sub-*` update is coalesced to ≤30 Hz by the Rust planner and flushed on release (`onChangeEnd`) | Same (already 1:1) | Slider presence asserted; the commands are proved by probe buttons and by `cargo test`'s coalescing test (10 identical ticks → 0 commands, one change → 1 `af`) |
| Switch toggle (Mute, Night mode, Bold, Shadow, Background box) | `src/ui` Switch thumb travel `fast` (180 ms) ease-in-out; the effect rebuild is immediate | Thumb jumps | `Parameters.test.tsx`: mute/night/bold/shadow/background pressed, command and style summary asserted |
| Select popup (track, EQ preset, levelling, channel mode, encoding, outline, volume cap) | Grows from its trigger and fades (`motion.base`, 240 ms), leaves the same way — `src/ui` Select's own motion | Appears at once | `Parameters.test.tsx`: track, preset, levelling, channel, encoding and volume-cap selects opened and an option pressed by label |
| Degraded Headphones hint | Appears with the rest of the card, no animation: a static `text-xs text-muted-foreground` line (semantic tokens only) | Same | `Parameters.test.tsx`: with `sofalizer: false`, the note appears and no `sofalizer` filter is sent |
| External audio/subtitle row removal | The row leaves at once; no collapse animation (a long list would jump) | Same | `Parameters.test.tsx`: add → row, `audio-add`/`sub-add` once; Remove → `audio-remove`/`sub-remove` by track id |
| Window close | Platform panel dismissal; the controller keeps each cell's parameters value, so reopening restores it | Platform's | Not run locally (no native window); deferred to the cloud native VM |
| Invalid color / font field | Field keeps the typed draft; Apply commits and the Rust validator normalises (`#RRGGBB` lower case, invalid → field default) with no visual flash | Same | Style probes assert `#00FF88` → `#00ff88` and the reset summary |

Finishing checklist (P2.2 surfaces): radius (`--radius` on every control and
the panel card) ✓, typography (`text-sm` labels, `text-xs` meta, one
`font-semibold` section heading) ✓, spacing (Tailwind scale, `gap-2`/`gap-5`,
`p-4`) ✓, alignment (label-left/control-right rows, stable widths so a value
change never reflows the tab) ✓, colour (semantic tokens only:
`text-foreground`, `text-muted-foreground`, `border-border`, `border-input`,
`bg-card`, `bg-background`; no raw hex in presentation code — colour *values*
the user edits are data, not styling) ✓, hover/pressed/focus (all inherited
from `src/ui`, `focus-visible:` included) ✓, states (selected tab, disabled
Paste, switch on/off, slider value, degraded note, error notice) ✓, motion
(this inventory) ✓, reduced motion (`motion-reduce:transition-none` through the
`src/ui` wrappers; no decorative motion added) ✓.

**Native visual evidence is deferred, not fabricated.** Light/dark screenshots
of the Audio and Subtitles tabs, and the Retina 1×/2× `fit` vs `fill`/zoom
subtitle-consistency captures the issue's acceptance criteria ask for, need a
real macOS host window. Local verification is pure headless only (the owner's
Mac must not be taken over), so those images are captured by the orchestrator's
cloud `native-cloud` `workflow_dispatch` run on a GitHub macOS VM. No PNG is
checked in for this issue and none is invented; `docs/spike/p2.2-audio-sub-verification.md`
records exactly what remains.


## Motion inventory — View & Playback parameters (P2.3)

The two remaining Parameters tabs reuse the P2.2 panel's tokens and the
`src/ui` controls, so their motion is the layer's own; this section records
what each new control does on the reference Mac and what the cloud
`native-cloud` screenshots must show (native captures are deferred there; this
branch makes none — ADR `0014`).

| element | motion / state | token |
|---|---|---|
| tab strip (Playback / View) | the chosen tab's button recolours; no layout motion | `motion.instant` colour, `focus-visible` ring |
| Select (view mode, shape preset, scaling, transform, crop ratio, deinterlace, start state, end action, folder kinds, list end/fail, seek precision) | trigger recolours on hover; the popup grows from its trigger and leaves faster; a disabled item (an unavailable deinterlace mode) is dimmed and passes focus by | `motion.base` in, `motion.fast` out, `motion.enterScale` |
| Slider (zoom, zoom step, brightness/contrast/saturation/hue/gamma, effect amounts, speed, failure wait) | the thumb follows the pointer 1:1 while dragging with no transition; the range fills; the thumb's hover wash and focus ring are the layer's | no transition while dragging; `motion.instant` hover |
| Switch (zoom proportional, zoom to cursor, shift past edges, effects, loop, random start, include subfolders, copy groups, copy-to-all) | the thumb travels on a transform transition; reduced motion makes it jump | `motion.fast`, `motion-reduce:transition-none` |
| 3 × 3 anchor grid | the chosen anchor's button recolours to `primary`; the other eight return to `outline`; presses take the button's press scale | `motion.fast`, `motion.pressScale` |
| turn/flip buttons | a press shows the press scale, then the transform Select and the summary update; no picture animation on the video itself (placement is the renderer's) | `motion.pressScale` |
| Crop Ratio Dialog | fades in over the panel; Escape and a backdrop press close it the same way; the preview line updates as presets are chosen | `animation="fade"`, `motion.fast` |
| field errors (aspect ratio, loop time) | the error line appears under the field; nothing animates | static, `text-destructive` |
| diagnostics / notices | the last command and notes replace in place | static |

Semantic tokens only in every new file (`bg-card`, `bg-background`,
`text-foreground`, `text-muted-foreground`, `border-border`, `border-input`,
`bg-primary`, `text-primary-foreground`, `bg-secondary`, `bg-accent`,
`text-destructive`, `ring`); no hex or palette classes. Every control has a
visible label and an `accessibilityLabel`; the anchor buttons and the picture
switches are labelled per value, not per position. Reduced motion collapses the
popup and switch transitions to none.

Cloud screenshot checklist (deferred): View tab light/dark (fitting, crop,
zoom, anchor grid, picture and deinterlace cards), Playback tab light/dark
(speed, loop, source and seek cards), and the Crop Ratio dialog open over the
View tab with a 2.35:1 preview.
