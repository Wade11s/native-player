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

## Motion inventory — Settings & dialogs (P1.9)

Written before the screen code (`src/features/settings/SettingsDialog.tsx`).
The dialog is the `ui` layer's `Dialog` (a `nsh/base` `Dialog`) and every
control in it is a `ui` control, so **no new motion token or curve is
introduced**: each row below names the existing token it uses, or says that the
change has no motion by design.

| Change | Motion | Reduced motion | Verified |
|---|---|---|---|
| Settings dialog opens | `ui` `Dialog`'s `animation="fade"`, the platform's own fade (NSH owns its duration) | The platform's reduced-motion behavior | `SettingsDialog.test.tsx`: opens by label press, every section reachable |
| Settings dialog closes (Done, Escape) | The same fade out; Done flushes a pending write first, so no row flickers back | The platform's | `SettingsDialog.test.tsx`: Done closes; Escape closes and reopens |
| Section changes (General → Playback → …) | None: the section body is replaced and the pressed section button swaps from `ghost` to `secondary` with a `transition-colors`, `fast` (180 ms) ease-out — the token `ui` `Button` already carries | Instant color swap: `motion-reduce:transition-none` | Every section is opened in the test; the controls of each are asserted by label |
| Switch on/off (mute, save flags, overlay on load) | The thumb travels and the track colors cross-fade, `fast` (180 ms) ease-in-out, from `ui` `Switch` | The thumb jumps, the color swaps at once | The muted and unsaved-mode tests press the controls and read the published value |
| Select popup (language, appearance, fit, end action, grid mode, unsaved mode) | Grows from its trigger (`origin-top`, 0.97 scale) and fades in, `base` (240 ms) ease-out; leaves the same way, from `ui` `Select` | Appears and leaves at once | Language, volume-limit and unsaved-mode selects are opened and chosen in the test |
| Slider drag (rate, volume, overlay timing, seek steps) | The thumb and range follow the pointer 1:1 (set, never eased) from `ui` `Slider`; the row's value text changes with the same frame | Same (already 1:1) | Slider rows are asserted to show their stored value (`Playback rate — 1.0`) |
| Playlist override marker appears / Reset pressed | None: the marker is one line of text and the Reset button appears where the row already is, so the rows below never move; the button's own press scale is `fast` (180 ms) | No motion to reduce | `SettingsDialog.test.tsx`: the playlist scope shows the marker and Reset clears it |
| Field focus / error (screenshot folder) | Border color transition, `instant` (120 ms) ease-out, from `ui` `Field` | Instant | Field is present by label in the general section |
| Settings dialog reopened after a write | None: the values are read from the store's snapshot, so the dialog opens on them | Same | The switch test closes, reopens and reads the published value |

Finishing checklist (P1.9 surface): radius (`--radius` on the dialog, every
`ui` control) ✓, typography (`text-sm` rows, `font-medium` labels, `text-xs`
help) ✓, spacing (Tailwind scale only: `gap-4` rows, `gap-1.5` label/control) ✓,
alignment (label left, control under it, Reset right) ✓, color (semantic tokens
only: `text-foreground`, `text-muted-foreground`, `border-input`,
`bg-background`, `text-destructive`; no raw hex) ✓, hover/pressed/focus-visible
(the `ui` controls carry them; every control has a role and a name) ✓, states
(Switch on/off, Select chosen, Slider value, override marker, Reset) ✓, motion
(this inventory; no decorative motion added) ✓, reduced motion
(`motion-reduce:transition-none` on every transition; the dialog is the
platform's) ✓. Light/dark screenshots are deferred to the cloud CI native VM
under the temporary local headless-only rule (see
`docs/spike/p1.9-settings-verification.md`); no image is fabricated.

## Motion inventory — Loop & seek bar (P2.1)

Written before the screen code (`src/features/loop/LoopSeekBar.tsx`). Every part
is a `ui` control or a plain `View` with semantic tokens, so **no new motion
token or curve is introduced**: each row names the existing token it uses, or
says that the change has no motion by design (a scrubber that eased would lag
the pointer, which is the defect this feature exists to avoid).

| Change | Motion | Reduced motion | Verified |
|---|---|---|---|
| Loop set (Set A / Set B) | None on the highlight: the segment is three flex weights, and the platform lays the row out in the same frame as the press. The `ui` `Button`'s own press scale is `fast` (180 ms) | The button's scale is instant (`motion-reduce:transition-none`) | `LoopSeekBar.test.tsx`: the labels and the measured highlight width follow the press |
| Loop cleared | None: the weights go back to `0 / 1` and the full track shows again | No motion to reduce | `LoopSeekBar.test.tsx`: the highlight covers the track again |
| Thumb dragged | Set, never eased, 1:1 with the pointer (`ui` `Slider`): the display value is the drag's own, so no intermediate frame is interpolated | Same (already 1:1) | `loopController.test.ts`: 50 engine reports mid-drag move nothing; `LoopSeekBar.test.tsx`: a drag moves the display and releases to one seek |
| Engine position report while not dragging | None: the value is set, so the thumb jumps to the new position with the frame (a 5 Hz report must not animate or it would always lag behind playback) | Same | `LoopSeekBar.test.tsx`: Tick and Burst move the displayed position |
| Release (seek) | None on the bar: the position is where the pointer left it and stays there while the seek lands | No motion to reduce | `LoopSeekBar.test.tsx`: exactly one `HAND` seek at the dropped position |
| Loop timer jump between reports | None: the bar adopts the jump's target from `LoopSeek.observe` in the frame that reports it; the pictures are the platform's (`gpuView`) | Same | `loop_seek_session::the_loop_timer_jumps_to_the_start_between_reports`; the visual pass is cloud-deferred |
| Buttons' hover / focus-visible | `ui` `Button`'s existing `transition-colors`, `fast` (180 ms) ease-out, and its focus ring | `motion-reduce:transition-none` | Buttons are pressed by testID and label in the headless suite |

Finishing checklist (P2.1 surface): radius (`rounded-full` on the track and the
highlight, `--radius` on the buttons) ✓, typography (`text-xs` for the bounds and
the state line, `text-sm` for the label) ✓, spacing (Tailwind scale only: `gap-2`
between track, slider and buttons, `p-4` around the stage) ✓, alignment (A left,
B right, the buttons in one row under the slider) ✓, color (semantic tokens
only: `bg-muted`, `bg-primary`, `text-muted-foreground`, `text-foreground`; no
raw hex) ✓, hover / pressed / focus-visible (the `ui` controls carry them; the
slider and every button have a role and a name) ✓, states (no loop, a loop, a
single-sided loop, scrubbing, ready, random) ✓, motion (this inventory; none
added) ✓, reduced motion (`motion-reduce:transition-none` on the buttons; the
slider is 1:1 by design) ✓. Light/dark screenshots of the bar are deferred to the
cloud CI native VM under the temporary local headless-only rule (see
`docs/spike/p2.1-seek-and-loops-verification.md`); no image is fabricated.

## Motion inventory — Sync offset & sync controls (P2.4)

Written before the screen code (`src/features/sync/SyncOffsetDialog.tsx`,
`src/features/sync/SyncModeControls.tsx`). Both surfaces are `src/ui` controls
inside the `ui` `Dialog`; **no new motion token or curve is introduced**, and the
only motion is what those controls already carry. Every row names the token or
says there is none by design.

| Change | Motion | Reduced motion | Verified |
|---|---|---|---|
| Sync Offset dialog opens / closes | `ui` `Dialog`'s existing `animation="fade"` with its own base duration (240 ms) and easing; the dialog is the platform's overlay | `motion-reduce:transition-none` on the dialog's own transition | `SyncOffsetDialog.test.tsx`: opens for a cell, Escape closes it, it reopens (the `open` signal stayed in sync) |
| Offset value changes (typed, ±frame, ±0.1 s, ±1 s, Reset) | None: the readout is text set from the coordinator's answer in the same frame; an eased number would hide the frame's real value, which is what the user is aligning | No motion to reduce | `SyncOffsetDialog.test.tsx`: ±1 frame is 20 ms at 50 fps, ±0.1 s/±1 s are exact, Reset is `0:00` |
| A timecode offset step moves the cell (the immediate `go_to`) | None on the dialog: the "Moved to 0:07.020" line and the "This cell" readout update from the coordinator's command; the **picture's** jump is the engine's seek (issue #16's precision seek), not an animation | Same | `SyncOffsetDialog.test.tsx` "in timecode mode an offset step moves the cell at once": the seek command and the readout |
| Frame comparison readout | None: two text lines ("Shared moment" / "This cell") to the millisecond | Same | `SyncOffsetDialog.test.tsx`: `0:10.000` / `0:07.000` |
| Seek-sync Select open / choose | `ui` `Select`'s popup `base` (240 ms) grow/fade out of its trigger, `motion-reduce:transition-none` | Instant | `SyncOffsetDialog.test.tsx`: the three upstream modes are offered and one is set |
| Switches (Play/pause, Speed, Zoom and position) | `ui` `Switch`: thumb transform `fast` (180 ms) ease-in-out, track colour `fast` ease-out | `motion-reduce:transition-none` on both | `SyncOffsetDialog.test.tsx`: each switch toggles and the state follows |
| Quick-step buttons and Apply/Close | `ui` `Button`: hover colour wash `fast`, press scale `pressScale` (0.97) with `settle`, focus ring | `motion-reduce:transition-none` | Every button is pressed by `testID` in the headless suite |

Finishing checklist (P2.4 surfaces): radius (`--radius` on the dialog, fields,
buttons and the comparison panel; `rounded-full` only on nothing here) ✓,
typography (`text-base` dialog title from `ui` `Dialog`, `text-sm` for controls
and values, `text-xs` for the readout and help lines) ✓, spacing (Tailwind scale
only: `gap-3` between sections, `gap-2` in the button row, `p-2` on the
comparison panel) ✓, alignment (the offset value is right-aligned against the
cell name, the steps are one wrapped row, the comparison's two lines are left
aligned) ✓, colour (semantic tokens only: `text-foreground`,
`text-muted-foreground`, `border-border`, `bg-muted`, `text-popover-foreground`
from the dialog; **no raw hex or palette class**) ✓, hover / pressed /
focus-visible (the `ui` controls carry them; every icon-free control still has a
visible label and an `accessibilityLabel`) ✓, states (dialog closed/open, offset
`0:00`/positive/negative, invalid typed value, held `WAITING`/`ENDED` in the
state snapshot, each mode, each switch on/off) ✓, motion (this inventory; none
added) ✓, reduced motion (`motion-reduce:transition-none` on the dialog, select,
switch and buttons) ✓.

Light and dark screenshots of the Sync Offset dialog, and the windowed
four-clip alignment scenario, are **deferred to the cloud `native-cloud` runs**
under the temporary local headless-only rule (`AGENTS.md` §4, owner policy); no
image or measurement is fabricated locally. The deferral and the checklist items
it covers are recorded in `docs/spike/p2.4-sync-verification.md` and
`tests/scenarios/sync.md`.
