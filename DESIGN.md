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
- **Hidden macOS title bar over the dark canvas (ADR 0036).** The window uses
  a hidden native title bar (`titleBar={{ style: "hidden", height: 28 }}`) so
  the dark video canvas reaches the top edge while the system traffic lights
  stay overlaid; the app's own surfaces (cards, popups, dialogs) follow
  `colorScheme` (`system`, user-toggleable).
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

## Motion inventory — Window & cursor (P1.8)

Appended for issue #14 (`P1.8`), after `src/features/window/` was added. Rows
are exercised by the cross-mode tests: `windowCursorTiming.test.tsx` (manual
clock, pure headless) for the cursor's timing, `Window.native.test.tsx` (the
off-screen host) for the window's own transitions, and
`windowController.test.tsx` for the mode bookkeeping. `⌾` marks a row also
confirmed in the curated screenshots (`docs/screenshots/p1.8/`, captured
off-screen through the app's own `setColorScheme` — never the macOS system
appearance).

| Change | Motion | Reduced motion | Verified |
|---|---|---|---|
| Enter / leave full screen (`toggleFullscreen`, the green light, the Dock) | **None the app drives**: AppKit animates the Space transition itself; the app only asks for the mode. Leaving returns to the mode it came from (`maximized` or `normal`), including a playlist's saved `is_maximized` + `is_fullscreen` | The system honors its own Reduce Motion setting; the app adds nothing to suppress | `windowController.test.tsx`: both round trips, the system's own change, the playlist's note **surviving the fullscreen event**, a rapid double toggle, and a stale note cleared by an unrelated mode change; native run applies only a windowed state, never a Space |
| Minimize / restore | **None the app drives**: the platform's own genie/scale. The app's return trip runs on the controller's tracked timer (`scheduleRestore`), never an uncancelled `setTimeout` | Platform's own | Native run: `minimized: yes → no` read off the real window, in the session test and in "every control on the screen acts when it is pressed" |
| Cursor hide / show | **None**: `NSCursor.hide()`/`unhide()` are instant, as upstream (`mouse_hide.py`) — no fade, no delay. The idle deadline is armed on an ineligible→eligible edge or by activity, never restarted by an unchanged roster tick | Same (no motion to reduce) | `windowCursorTiming.test.tsx` (7 tests: < timeout visible, ≥ timeout hidden, every re-arm edge, and the two review-N2 cases — unchanged 200 ms ticks do not move the deadline, an ineligible→eligible edge starts a fresh one); native run asserts the AppKit call on the main thread and a balanced count |
| Window title change | **None**: the title string changes in place (and only when it changed) | Same | Native run: title traces through cells, playlist and the `*` marker |
| Always on Top level change (`floating` / `normal`) | **None**: the window's level is set | Same | `windowController.test.tsx` + native run (levels requested and read back) |
| Cell hidden by the layout or the window (visibility change) | **None**: the cell stops drawing (`skip_rendering`); it owes a frame at once on the way back (every measured sample 1–5.1 ms across runs, policy 50 ms — not an animation) | Same | `windowing_hidden_cells.rs` (real libmpv counters: 3 window-path + 3 layout-path hide/show cycles, **every** sample asserted `< 50 ms`) + native run: a real `gpuView` mounts the opened source with `visible={controller.cellVisible(id)}` and the counters stop/resume when the controller changes it |
| Display-sleep assertion changes | **No visual motion**: an IOKit assertion is taken or released; nothing on screen | Same | `windowing_behavior.rs` matrix, the live `pmset` test, and the real-session bridge test (`windowing_sessions.rs`, two windows owning one session each) |
| Cleanup after a test or on quit (window restored, cursor shown, per-window state forgotten) | **None**: instant state restoration, timers cancelled, `dispose()` synchronous | Same | Native run's `finally` reads `cleanup: cursor visible · appkit visible · minimized no · owned sessions 0 · tracked N · in roster 0 · window in bridge no · power none`: `tracked` counts **every** session id the preview opened (never cleared) and `in roster 0` filters the engine's roster by them, so the absence check is not an emptied array and survives a second cleanup; `window in bridge no` is `Windowing.windowIds()` after `dispose()`, and the close path disposes through the component's `cleanup(...)` hook. `windowController.test.tsx` asserts `dispose`/`shutdown` remove the window from `Windowing.windowIds()` |

Finishing checklist for this screen (`WindowPreview.tsx`), verified rather than
claimed:

- **Controls are semantic and labelled**: every control is a `ui` `Button` /
  `Switch` (the `ui` layer's focus-visible styling and platform activation) and
  every one carries an `accessibilityLabel`; the two headings use
  `role="header"`. `Window.native.test.tsx` ("every control on the screen acts
  when it is pressed") presses **each visible control by that label** — the
  accessible name — and asserts the state change it causes, from the title
  controls through Always on Top, the playlist window state, the
  minimize/restore round trip, the display-sleep refresh and away/back, both
  session loads, both `pause_minimized` states, the manual pause, the preview's
  own session close, the render source with every visibility control, both
  cursor switches and all six cursor buttons, and the appearance toggle. The
  cursor controls are asserted **from a precondition that makes the press
  observable**, not from an already-visible pointer: the screen shows
  `timer: armed|off` and `modal: yes|no` beside the hide/unhide counts, so
  "Show cursor" and "Activity" each prove one balanced unhide from a hidden
  pointer, "Blur" proves visible plus a disarmed timer, "Focus" a fresh armed
  deadline, "Modal" `modal: yes` with the timer off, "No modal" `modal: no`
  with it armed again, and each pointer/playback switch proves the timer's
  armed↔off flip in both directions. A no-op handler leaves the previous line
  intact and fails the wait.
- **Keyboard activation is not claimed as measured**: NSH's test API sends keys
  to `onKeyCommand`, the menu or a focused *input* (`test.d.ts`
  `Keyboard.press`) and exposes no focused-element query, so this screen's
  evidence is the press-by-accessible-name coverage above; it is not a
  keyboard/focus-traversal assertion. (The two controls a minimized window's
  own event queue cannot reach — "Minimize the window" and "Restore the
  window" — are exercised through "Minimize and restore the window", and the
  test says so.)
- **Larger text and minimum window size**: the preview lays out with the
  theme's semantic text sizes and wraps (`flex-wrap`) rows inside one scroll
  view, so a larger text size reflows rather than clips and the
  `nsh.json` `minSize` scrolls instead of losing content. Verified natively
  (`Window.native.test.tsx`, "the preview stays usable at larger text and the
  minimum window size": 640 × 420 with `fontScale: 1.6`, title sync, scroll to
  the bottom, appearance toggle asserted **exactly** — `Appearance: Light`
  before, `Appearance: Dark` after, `Appearance: Light` after the second press,
  through the app's own `setColorScheme` — and back to the top's cleanup
  control).
- **Reduced motion**: the app's own `reducedMotion` launch option is the proven
  API (`App.test.tsx`) and is exercised for this screen too
  (`Window.native.test.tsx`, "the preview keeps working with reduced motion":
  title sync, Always on Top both ways, and the cursor's hide → show
  transition all reach their exact end states with Reduce Motion on). The
  screen drives no animated transition of its own to suppress (table above);
  no duration is measured or claimed here.
- **Color**: semantic tokens only (`bg-background`, `bg-card`, `border-border`,
  `text-foreground`, `text-muted-foreground`); no raw hex. ⌾ both appearances,
  themselves asserted exactly in the larger-text test and in the screenshot
  test.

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

## Bookmarks manager, name dialog and seek-bar marks (P2.5)

Written before the screen code (`src/features/bookmarks/BookmarksDialog.tsx`,
`BookmarkNameDialog.tsx`, `SeekBarMarks.tsx`). Everything is built from
`src/ui` (`Dialog`, `Field`, `Button`, `Switch`, `Select`, `Slider`) or a plain
`View`/`Text` with semantic tokens, so **no new token, curve or motion token is
introduced**; each row names the existing one it uses, or says that the change
has no motion by design.

| Change | Motion | Reduced motion | Verified |
|---|---|---|---|
| Manager opens (`Manage Bookmarks…`) | `ui` `Dialog`'s own: `animation="fade"`, its backdrop is `bg-transparent` on desktop (the border and shadow set it apart) | The base dialog honours the system setting | `BookmarksDialog.test.tsx`: the manager opens and lists its rows |
| Manager closes (Done / Escape / backdrop) | Same `fade`, reversed | Same | `BookmarksDialog.test.tsx`: Done closes it |
| Rename opens the name dialog | No motion on the second dialog: it appears in the frame that mounts it (`If when={renaming() !== null}`), which is what keeps its field starting from the bookmark's own name | No motion to reduce | `BookmarksDialog.test.tsx`: the field is prefilled and Save writes it |
| Search filters the list | None: the virtualized `List` is handed a new array and lays the visible rows out in the same frame. Rows are recycled by `fileKey:timeMs`, so a filtered-out row takes none of its neighbour's state | No motion to reduce | `BookmarksDialog.test.tsx`: a search that matches nothing shows no row |
| Sort changes the order (`Select`) | The `ui` `Select` popup's own `base`-ms enter/exit (scale + opacity); the rows themselves re-order with no animation, so nothing slides under the pointer | The popup carries `motion-reduce:transition-none` | `bookmarkMenus.test.ts` / controller tests prove the orders; the popup is the `ui` control's own |
| Delete removes a row; Undo restores it | None on the list: the row is gone and back in the frame that changes the data. The `Undo` button appears in the dialog's footer, so the offer never covers a row | No motion to reduce | `BookmarksDialog.test.tsx`: delete removes it and Undo restores the exact bookmark |
| Sharing is toggled (`Switch`) | The `ui` `Switch`'s thumb transform, `fast` (180 ms) ease-in-out | `motion-reduce:transition-none` | `BookmarksDialog.test.tsx`: Cancel leaves it shared, confirm stops it |
| The share question appears | The `ui` `Dialog`'s `fade`, the same as the manager's | Same | `BookmarksDialog.test.tsx`: the question's own buttons are pressed |
| A mark appears on the bar (a bookmark added) | None: the tick is a percentage-positioned `View` laid out with the frame the state changes in. A tick that eased in would read as moving the place it marks | No motion to reduce | `SeekBarMarks.test.tsx`: adding a bookmark adds its tick |
| The loop's band changes | None: `left`/`width` percentages are set, not animated. The band is a range, and a sliding band during a loop reset would suggest a stretch that is not there | No motion to reduce | `SeekBarMarks.test.tsx`: the band is laid out at 0–80 % of a 100 s file |
| The progress line follows the playhead | None: the width is the reported position, set each report (≤ 5 Hz). A transition would lag playback, the defect this feature avoids | Same | `SeekBarMarks.test.tsx`: the line is 5 % wide at 5 s |
| Dragging the seek bar through the marks | None added: the layer is `pointerEvents: "none"`, so the `ui` `Slider` underneath drags 1:1 as it always does | Same | `SeekBarMarks.test.tsx`: a drag through the band and ticks changes the value |
| Hover / focus-visible on the dialog's controls | `ui` `Button`'s `transition-colors`, `fast` (180 ms) ease-out, and its focus ring; `Field`'s border on focus-visible | `motion-reduce:transition-none` | Every control is pressed by testID or label in the headless suite |

Finishing checklist (P2.5 surfaces): radius (`rounded-(--radius)` on the dialog's
rows, the ticks and the band; `rounded-full` on a mark; the `ui` controls' own)
✓; typography (`text-base`/`text-sm` for the dialog and rows, `text-xs` for
times and file names, `font-medium` on labels) ✓; spacing (Tailwind scale only:
`gap-1`/`gap-2`/`gap-3`, `p-3`/`p-4`/`p-5`) ✓; alignment (time, colour, name,
file and the three actions in one row; the times right-aligned by a fixed width
so a column of them lines up) ✓; color (semantic tokens only: `bg-background`,
`bg-popover`, `bg-border`, `bg-primary/25`, `bg-muted-foreground/70`,
`text-foreground`, `text-muted-foreground`, `text-destructive`; a bookmark's own
`#rrggbb` is **data** the viewer chose and is applied through `style`, never as a
class or a token) ✓; hover / pressed / focus-visible (the `ui` controls carry
them; every icon-only or unlabelled control has `accessibilityLabel`) ✓; states
(empty list, any number of rows, a corrupt library's warning, a shared or
per-cell scope, a pending question, Undo offered and taken, a file open and a
file closed) ✓; motion (this inventory; nothing added) ✓; reduced motion
(`motion-reduce:` on the controls that move; nothing here animates by design) ✓.
Light/dark screenshots of the manager and of a cell's bar with marks need a real
macOS host window and are deferred to the cloud CI native VM under the
temporary local headless-only rule; no image is fabricated
(`docs/spike/p2.5-bookmarks-chapters-verification.md` records exactly what
remains).

## Motion inventory — Snapshot toast (P2.6)

Written before the screen code (`src/features/snapshot/SnapshotToasts.tsx`).
The toast is a new surface but **introduces no new motion token or curve**:
the stack reuses `src/ui/motion`'s `fast` (180 ms) duration and `settle`
curve, which are the values `ui` `Button` already carries, and it is drawn
over the grid in `absolute` placement so the layout beneath never moves.

| Change | Motion | Reduced motion | Verified |
|---|---|---|---|
| A toast appears (save, copy, folder, failure) | None: the stack's children are replaced, the new card is simply there in the same frame, so the picture and the pointer never hesitate under it | No motion to reduce | `SnapshotToasts.test.tsx`: every action presses a control and reads the new toast |
| The card's color/border change while it lives | Border and text colors transition, `fast` (180 ms) `settle` ease-out — the same token a `ui` `Button` state change uses; the error kind is `border-destructive`, info/warning `border-border` | Instant color swap: `motion-reduce:transition-none` | The success (info) and failure (error) toasts are both raised in the test |
| A toast leaves (Dismiss pressed) | None: the item is removed from the stack; no exit animation means nothing lingers over the video | No motion to reduce | The dismiss test presses the button and reads the message gone |
| A toast leaves (its 6 s lifetime) | None, same as Dismiss; the timer is cancelled on `dispose`, so a closed window can never see a late toast | No motion to reduce | `app.clock.runFor(6000)` removes it; the unit test proves `dispose` cancels every timer |
| "Show in Finder" pressed | The button's own press scale, `fast` (180 ms), from `ui` `Button`; the toast stays until its timer or a dismissal (the Finder window opening is another app's motion) | The platform's own reduced-motion behavior, instant scale | The test presses the action and reads the exact path the port recorded |
| The toast stack takes focus | Never: the stack is `pointerEvents: "none"` and nothing is focused when a toast appears, so the video keeps the keyboard; only the card's own buttons are pressable and reachable by Tab | Same | Every control is pressed by its `testID` in the test while playback state is untouched |

Finishing checklist (P2.6 surface): radius (`rounded-(--radius)` on the card) ✓,
typography (`text-sm` message, `text-xs` detail) ✓, spacing (Tailwind scale
only: `gap-3` card, `px-3 py-2`, `gap-2` stack) ✓, alignment (message left,
actions right, the whole stack centered at the bottom) ✓, color (semantic
tokens only: `bg-card`, `text-card-foreground`, `text-muted-foreground`,
`border-border`, `border-destructive`; no raw hex) ✓, hover/pressed/focus-visible
(the `ui` buttons carry them; every control has a role and a name) ✓, states
(info, warning/quiet, error; action present or absent) ✓, motion (this
inventory; no decorative motion added) ✓, reduced motion
(`motion-reduce:transition-none` on the only transition) ✓. Light/dark
screenshots are deferred to the cloud CI native VM under the temporary local
headless-only rule (see `docs/spike/p2.6-snapshot-verification.md`); no image
is fabricated. The non-modal, non-focus-stealing rule is tested: a toast can be
raised, its action pressed and dismissed while the app keeps working, with
nothing frozen behind a dialog.

### Capture timing: the toast is the whole feedback surface

The capture itself is asynchronous: `Snapshot.captureToFile` runs on NSH's
blocking pool, so the press returns at once and the picture keeps playing while
Rust grabs, encodes and writes the frame. That is a design decision, not an
implementation detail, and it must not grow a visual:

| Change | Motion | Reduced motion | Verified |
|---|---|---|---|
| A screenshot press starts | None: no spinner, no progress bar, no dimmed grid and no disabled cell — a capture takes tens of milliseconds and the picture must not look interrupted | No motion to reduce | `SnapshotToasts.test.tsx` presses `Take Screenshot` and reads the toast; the unit test proves nothing is announced before an asynchronous port answers (`an async capture port raises its toast when the worker answers`) |
| The capture answers | The toast appears exactly as it does for a synchronous port: the same card, the same `fast` (180 ms) border/color transition, no entrance animation | Instant color swap, `motion-reduce:transition-none` | The same tests, with both port shapes |
| The capture fails (permission, no frame, closed session) | The same card in its error kind with the failing path as its detail — never a dialog, never a modal alert | No motion to reduce | `a failed save is an error toast with the detail, never a throw` and `an async capture that rejects is a toast, never a throw` |

Nothing above adds a motion token: the asynchronous answer reuses the toast
surface and its transition, so the P2.6 motion inventory stays complete.

## Motion inventory — Legacy Settings Import (P2.9)

Written before the dialogs (`src/features/settingsImport/`, issue #24). Both
surfaces are built from the existing project `src/ui` layer — `Dialog`,
`Button`, `Text`, `View`, `Scroll` — so radius, typography, spacing, focus rings
and press feedback come from one place. No new styled control, no raw hex, no
emoji/glyph icon; the only colour classes are semantic tokens
(`text-foreground`, `text-muted-foreground`, `text-destructive`, `border-border`,
`border-input`, `bg-background`, `bg-card`, `bg-popover`).

| Change | Motion | Reduced motion | Verified |
|---|---|---|---|
| First-launch prompt appears (Escape/backdrop dismisses) | The `ui` `Dialog`'s fade (`animation="fade"`); no slide, so nothing moves behind it | The platform's/`motion-reduce` token fade | `LegacyImportDialogs.test.tsx`: prompt opens on the button, `start-fresh` and dismiss both close it |
| Import pressed on the prompt → summary | No staged animation: the prompt closes and the summary dialog's content is replaced in place (one scrollable body); the counts appear at once, because they are the store's answer, not an animation | Same | The prompt test waits for `legacy-import-summary-settings` and reads the imported patch |
| Manual dialog open → review → applying → done | Content swap only; while `applying` the primary button is disabled and says "Importing…", so the same control cannot be pressed twice. No spinner (the Rust call is one atomic write) | Same | Manual test presses the review `run`, waits for the summary, asserts the backup line |
| Skip/unmapped/summary lists | Plain `Scroll` (`max-h-*`) with `gap-1` lines; no expand/collapse animation, so the dialog's height never jumps mid-read | Same | Summary test asserts category lines, unmapped rows, dropped groups, unbound shortcuts and the collision row |
| Error state (unreadable file, refused write) | The error text replaces the review body; no shake, no flash — the destructive token carries the meaning | Same | Failure test asserts the error id, no summary and nothing applied |
| Choose-file / Cancel / Done / Close press | `src/ui` `Button` press scale (`motion.pressScale`, `fast` 180 ms) and `focus-visible` ring | Press feedback instant | Picker test presses *Choose*, reviews the chosen path, then *Cancel* |
| Long source path / key names | Wrapped text in the dialog body (no truncation that would hide which file or key is meant) | Same | The source path and `Ctrl+Hyper+Z` are asserted in the summary text |

Finishing checklist (P2.9 surfaces): radius (`--radius` on the dialog and every
`ui` button) ✓, typography (`text-sm` body, `text-xs` meta/lists, one
`font-semibold` heading per list) ✓, spacing (Tailwind scale: `gap-3` body,
`gap-1` list lines, `p-5` dialog) ✓, alignment (label-left/value-right stat
rows, lists full width, footer right) ✓, colour (semantic tokens only) ✓,
hover/pressed/focus-visible (all from `src/ui`; every button has a name and a
`testID`) ✓, states (review, applying/disabled, done summary, error, offered vs
not) ✓, motion (this inventory; nothing decorative) ✓, reduced motion
(`motion-reduce:transition-none` through `src/ui`) ✓. Light/dark screenshots are
deferred to the cloud `native-cloud` VM under the temporary local headless-only
rule (see `docs/spike/p2.9-legacy-import-verification.md`); no image is
fabricated and no native `--target` run happened on this Mac.

## Motion inventory — Now Playing & media keys (P2.7)

Written before the component code (`src/features/mediaSession/MediaSessionToggle.tsx`).
The feature's only visible surface is one settings row, built from the `ui`
`Switch` and `Text`; **no new motion token or curve is introduced**, and the
stage (`MediaSessionPreview.tsx`) adds no motion at all — it exists so the tests
and a future cloud capture can see the row's states.

| Change | Motion | Reduced motion | Verified |
|---|---|---|---|
| The setting is turned on / off | The `ui` `Switch`'s own thumb transform, `fast` (180 ms) ease-in-out, and its track's `transition-colors`, `fast` ease-out — the component the whole app's switches already use | `motion-reduce:transition-none` on both parts (inherited from `ui/Switch`) | `MediaSessionToggle.test.tsx`: the switch is pressed by label, its accessibility state and the stage's `enabled=` line follow both ways |
| The session answers a media key (title, elapsed, state) | None on this row: the snapshot's values are set, so a label that changed (a new active cell's title) paints in the frame that reports it | No motion to reduce | `mediaSessionController.test.ts::tick drains the system's commands and applies their effects`; the Rust dictionary writes are `media_session_production` tests |
| The scrubber's seek ("Scrub" on the stage) | None: the effect is a value, and the shell seeks; a scrubber that eased would lag the pointer | No motion to reduce | `MediaSessionToggle.test.tsx`: `effect=` carries `seekAbsolute` and `status=0`; the conversion is a Rust unit test |
| The 1 Hz pump's elapsed refresh | None: the dictionary's `elapsedSeconds` is set once per second, which is the system widget's own interpolation source, not a local animation | No motion to reduce | `media_session_production::one_hertz_ticks_advance_elapsed_while_unchanged_inputs_write_nothing` |
| The refusal (no Now Playing center) | None: the row's description line says where the keys go; the shell shows its Toast | Toast motion belongs to the shell's Toast (not built here) | `mediaSessionController.test.ts::a refused creation leaves a controller with a notice, never an exception` |

Finishing checklist (P2.7 surface): radius (`rounded-full` on the switch's
track and thumb, inherited) ✓, typography (`text-sm` for the label, `text-xs`
and `text-muted-foreground` for the description) ✓, spacing (`gap-1` inside the
row, the caller's padding) ✓, alignment (label beside the switch, description
under both) ✓, color (semantic tokens only: `text-foreground`,
`text-muted-foreground`, `bg-input`, `bg-primary`, `bg-background`; no raw
hex/RGB) ✓, hover / pressed / focus-visible (the `ui` `Switch` carries them;
role and name come from `accessibilityLabel`, which is also the visible label)
✓, states (on, off, disabled, refused-with-notice) ✓, motion (this inventory;
none added) ✓, reduced motion (`motion-reduce:transition-none` inherited) ✓.
No screenshot is captured on this machine: light/dark images of the row and the
Control Center widget are cloud-deferred under the owner's headless-only rule
(see `docs/spike/p2.7-now-playing-verification.md`), and none is invented.

## Motion inventory — Keyboard shortcuts & gestures (P3.3)

Written before the screen code (`src/features/shortcuts/KeymapEditor.tsx`,
`KeyRecorderDialog.tsx`). The editor is `src/ui` controls and plain `View`s with
semantic tokens: **no new motion token or curve**, each row naming the existing
token it uses or saying that the change has no motion by design.

Screen: one dialog (the app's `ui` `Dialog`) titled **Keyboard Shortcuts** —
search field, category `Select`, the "Only overridden" `Switch`, three tabs
(All / Shortcuts / Mouse & Gestures), a virtualized `List` of rows (title, its
bindings as badges, a conflict line, Change / Add / Reset, and for a gesture a
`Select` of what it can be), the Mouse & Wheel panel (a chord per row with an
action `Select` and a search field), the two destructive Reset buttons, Export /
Import, and the notice / error lines. The recorder replaces the dialog while it
is open (one modal at a time): a dashed capture surface with the live preview
and hint, the action's current bindings, and Cancel / Bind Escape / Save.

| Change | Motion | Reduced motion | Verified |
|---|---|---|---|
| Editor opens / closes | `ui` `Dialog`: `animation="fade"`, content `transition-colors` `fast` (180 ms) ease-out | `motion-reduce:transition-none` on the dialog's own class | `KeymapEditor.test.tsx`: opens, lists rows, closes with Done |
| Tab chosen | Background and text colour only, `instant` (120 ms) ease-out | `motion-reduce:transition-none` | `KeymapEditor.test.tsx`: the tabs select the rows |
| Category / only-overridden filter | None: the list's data changes in the same frame, so nothing is animated between item sets | No motion to reduce | `KeymapEditor.test.tsx`: the filters select the rows |
| Row appears / disappears | None by design: a `List` cell is recycled, so animating an insertion would animate the *cell* rather than the row | Same | `KeymapEditor.test.tsx`: "Only overridden" narrows the list to one row |
| Binding badge added / removed | None: the badge is plain text in a row that re-renders from data | Same | `KeymapEditor.test.tsx`: recording shows the new badge and Reset enables |
| Recorder opens | The `ui` `Dialog` fade above; the capture surface's border is a token colour with `fast` (180 ms) on focus | `motion-reduce:transition-none` | `KeymapEditor.test.tsx`: the recorder opens from Change and from Add |
| Recorded key held / released | None: the preview text is set from the recorder's state, so it changes in the frame the key arrives (an eased preview would lag the finger) | No motion to reduce | `shortcutRecorder.test.ts` (the state machine); `KeymapEditor.test.tsx` (the preview) |
| Escape arms the escape binding | None: the hint text and the Save button's disabled state change at once | Same | `KeymapEditor.test.tsx`: one Escape disables Save, the second enables it |
| Conflict panel appears | None: it replaces the recorder in the same commit (a modal closing and a panel appearing are one step) | Same | `KeymapEditor.test.tsx`: the conflict panel shows the three choices |
| Reset confirmation | The system alert (`ui` `showAlert` → `NSAlert`): the platform's own presentation; the app adds no animation | The platform's | `KeymapEditor.test.tsx`: Reset, Cancel and a dismissal (`null`) |
| Mouse chord owner changed | None: the row's `Select` closes (the `ui` `Select`'s `base` transition) and the panel's data changes in the same frame | `motion-reduce:transition-none` on the select's popup | `KeymapEditor.test.tsx`: the panel moves a wheel chord and the notice names the new owner |
| Buttons' hover / press / focus-visible | `ui` `Button`'s existing `duration-fast` ease and `active:scale-*` press | `motion-reduce:transition-none` | Every button is pressed by testID in the headless suite |

Finishing checklist (P3.3 surface): radius (`--radius` on the dialog, rows'
badges, the capture surface and the pickers; `rounded-full` on the switch's
track) ✓, typography (`text-sm` for titles and the capture preview, `text-xs` for
hints, categories, badges, notices and errors) ✓, spacing (Tailwind scale only:
`gap-3` between the dialog's blocks, `gap-1.5`/`gap-2` inside rows, `p-2`/`p-4`
on panels) ✓, alignment (title left, bindings left as badges, buttons in one
trailing row, the recorder's preview centred) ✓, colour (semantic tokens only:
`bg-background`, `bg-secondary`, `bg-muted`, `bg-popover`, `text-foreground`,
`text-muted-foreground`, `text-destructive`, `border-input`, `border-border`,
`bg-primary`/`text-primary-foreground`; **no raw hex and no palette class**;
conflict and error text use `text-destructive`) ✓, hover / pressed /
focus-visible (`ui` controls carry them; the capture surface shows
`focus-visible:border-ring`; every icon-less control is a labelled `Button`, and
the icon-free rows carry text) ✓, states (unassigned, one binding, several
bindings, overridden, menu-owned, conflict, recording waiting / candidate /
escape-armed, no match, import error, write failure) ✓, motion (this inventory;
none added) ✓, reduced motion (`motion-reduce:transition-none` on every
transition above; nothing else animates) ✓. Light/dark screenshots of the editor
are deferred to the cloud CI native VM under the temporary local headless-only
rule (see `docs/spike/p3.3-shortcuts-verification.md` §5); no image is
fabricated.

## Language selector and translation credits (P3.4, issue #28)

Two surfaces, both built from the existing `ui` layer and semantic tokens, so
**no new visual token, radius or curve is introduced**. Written before the
screen code (`src/features/i18n/LanguageSelector.tsx`,
`TranslationsCredits.tsx`, `I18nSettingsSection.tsx`).

**Language selector.** A visible label (`text-sm font-medium text-foreground`:
`tSource("Language")`) above a full-width `ui` `Select` (`h-8`,
`rounded-(--radius)`, `border-input`, `bg-background`, the `chevron-down` icon
at 14 pt in `muted-foreground`), inside the Settings section's `gap-4` column
(`I18nSettingsSection`: selector `flex-1`, credits button `sm`/`outline` to its
right, `gap-3` between the row and the credits entry). Each option's title is the
language's own name, an em dash and its English name, then the transparency
figures — `Deutsch — German · 9% checked, 91% AI translated` — with English in
the metadata only (the words are source strings the app does not translate yet).
No flag emoji: a flag is a country, not a language, and the issue forbids it.
Rows are read by screen readers as the select's options; the select carries
`accessibilityLabel={tSource("Language")}`.

**Translation credits.** A `ui` `Dialog` (`w-96`, `rounded-(--radius)`,
`border-border`, `bg-popover`, `p-5`, `shadow-lg`) whose body is a `gap-3` column:
the licence note (`text-xs text-muted-foreground`), the Crowdin button (`sm`,
`outline`) beside the project URL as text, the upstream repository URL as text,
and a `Scroll` of `h-56` holding one `gap-0.5` block per language: native name +
English name (`text-sm font-medium text-foreground`), the checked/AI share
(`text-xs text-muted-foreground`), the translator names (`text-xs
text-muted-foreground`, wrapping). The footer is the dialog's `Done` action
(`ui` `Button`, `primary`).

| Change | Motion | Reduced motion | Verified |
|---|---|---|---|
| Select popup open/close | `ui` `Select`'s own: `popupClass` `transition-[opacity,transform]`, `base` (240 ms) ease-out, scale from `motion.enterScale` (0.97) | `motion-reduce:transition-none` on the popup | `i18nReactive.test.tsx` presses the trigger by label and the option by text |
| Trigger hover | `transition-colors`, `instant` (120 ms) ease-out, `hover:bg-accent` | `motion-reduce:transition-none` | pressed in the same tests |
| Credits dialog open/close | `ui` `Dialog`'s `fade` animation | the base dialog's reduced-motion path | `i18nReactive.test.tsx` opens it by testID and waits for its title |
| Credits button, Crowdin button | `ui` `Button`'s press scale, `fast` (180 ms) with `motion.settle` | `motion-reduce:transition-none` | pressed by label/testID |
| Language switch itself | **None on the layout**: text changes in place, no cross-fade, no relayout of the dialog (the label component mounts once; five languages shown by the same mount) | No motion to reduce | `i18nReactive.test.tsx` "a language switch re-renders mounted text without remounting it"; `i18nSettings.test.tsx` keeps the dialog open across zh → de → en |

Finishing checklist: radius (`--radius` on the select, the dialog and the
buttons) ✓; typography (`text-sm` labels and names, `text-xs` metadata) ✓;
spacing (Tailwind scale only: `gap-1.5`/`gap-3`, `p-4`/`p-5`, `h-56` scroll) ✓;
alignment (label, control and credits button share the section's row and start
edge) ✓; color (semantic tokens only: `text-foreground`,
`text-muted-foreground`, `border-input`, `bg-background`, `bg-popover`; no raw
hex) ✓; hover / pressed / focus-visible (the `ui` controls carry them; every
control has a role and a name) ✓; states (system choice, 18 languages + English,
progress figures, no translators credited) ✓; motion (this inventory) ✓;
reduced motion ✓. Native (non-English) screenshots in light and dark are
**deferred to the cloud `native-cloud` workflow** under the owner's
local-headless-only rule; no image is fabricated.

## Free Tiles, Mosaic and Fit Shapes (P3.1, issue #25)

The two tiled modes share one surface: the page is the whole area, each video
is a tile at its own rect, and the toolbar above it carries the mode, Arrange,
Undo and the lock commands. Tiles are drawn on `bg-video-bg` (the page) with a
`border-border` hairline, the selected one a 2 pt `primary` outline, its handles
`primary` squares of 10 pt (four corners, four edge middles), the lock badge a
`primary` chip reading **Locked**, and a snap guide a 1 pt `primary` line at
0.8 opacity. Mosaic is the same surface with the arranged layout; Fit Shapes has
no surface of its own (it is a flow mode), but its Grid Mode entry and the cell
size step belong to the same control set.

The six Grid Modes keep upstream's labels and order in both places they appear
— the Grid Mode menu (`buildGridModeMenuItems`) and `<GridModeSelect>` — so the
two can never disagree: Auto (Rows First), Auto (Columns First), Auto (Fit
Shapes), Fixed Grid, Free Tiles, Mosaic.

| element | motion / state | token |
|---|---|---|
| tile moved, sized, arranged, undone | the tile's `left`/`top`/size animate from where it was to where Rust put it, on a layout animation; reduced motion (or `tile_animate` off) lands it at once | `motion.base` (240 ms), `easeInEaseOut`, `motion-reduce:` collapses to none |
| tile selected | the outline thickens to 2 pt `primary` and the eight handles appear; no movement, no fade | `motion.fast` colour/width |
| tile pressed | the surface's own press; no press scale on the tile (it is a video, not a button) | — |
| handle hover (pointer over a handle) | the handle is a `primary` square throughout; its cursor says the direction (`nwse-resize`, `ew-resize`, …) | `motion.instant` cursor |
| snap guide | the 1 pt `primary` line appears while the edge is in line and goes with the drag; it never animates in or out | static while aligned |
| lock badge | the `Locked` chip appears in place, with the tile's restack to the front following the layout animation | `motion.base` |
| toolbar buttons (Arrange, Undo, Lock, Unlock All) | the shared `Button` press scale and hover wash; Undo and Lock are dimmed when there is nothing to undo or no tile selected | `motion.pressScale`, `motion.fast` |
| Grid Mode select | the `src/ui` `Select`'s popup grows from its trigger and leaves faster; the trigger shows the chosen mode's label | `motion.base` in, `motion.fast` out, `motion.enterScale` |
| notice line | appears at the surface's bottom left; replaced in place, no animation | static |
| reduced motion | every one of the above that moves or fades is off: the predicate `shouldAnimateTiles(tile_animate, reduceMotion)` gates the layout animation and the `src/ui` controls carry `motion-reduce:transition-none` | `motion-reduce:` |

Semantic tokens only (`bg-video-bg`, `bg-background`, `bg-overlay-surface`,
`bg-primary`, `text-primary-foreground`, `text-overlay-text`,
`text-muted-foreground`, `border-border`, `primary`, `radius` via the
`rounded-(--radius)` class); no hex or palette classes in any new file. Every
interactive element is labelled: tiles `Tile <id>` (plus `, locked`), handles
`Resize tile <id>, <corner>`, the select `Grid Mode`, the icon-free toolbar
buttons by their text. The surface is keyboard-reachable through the toolbar's
buttons; moving a tile with the keyboard is not offered (upstream has no such
gesture either), which the ADR records.

Cloud screenshot checklist (deferred to `native-cloud`): Free Tiles light/dark
with two tiles locked and one selected (handles visible), Mosaic light/dark
after an Arrange, the Grid Mode select open showing all six labels, and a drag
in progress showing a snap guide.

Review round 1 additions (still only semantic tokens, no new surfaces): a Fit
Shapes size step is offered as a control only when the engine's search says it
changes the tile (`canStepCellSize`), so a disabled step is a real "nothing
would happen" and never a dead press; the system's reduced-motion preference is
read at call time through `nsh`'s `reduceMotion()` (the same accessor
`src/ui`'s motion helpers use), not sampled once at startup; and the tile
surface's drag defaults (all seven snaps, overlap `off` in Free Tiles / `on` in
Mosaic) are the preview's, with the `playlist/tile_snaps` and
`playlist/tile_overlap` settings owned by the shell integration (ADR 0022 §11).

## Decoding (P2.8, issue #23)

The Decoding section is one small panel: a Mode Select, its one-line
description, the live decoder row, and a Reload All button with a status line.
It reuses the layer's controls and tokens exactly (`src/ui` `Select` and
`Button`, semantic colours only), so the motion is the layer's own; this
section records what the section does on the reference Mac and what the
deferred cloud screenshots must show (native captures are deferred to the
native-cloud workflow; this branch makes none — ADR `0023`).

| element | motion / state | token |
|---|---|---|
| Decode Mode Select (`Auto` / `Software`) | trigger recolours on hover; the popup grows from its trigger and leaves faster; the chosen item shows `selected:` | `motion.base` in, `motion.fast` out, `motion.enterScale` |
| mode description | the line replaces in place when the mode changes; nothing animates | static, `text-muted-foreground` |
| decoder row (`Decoder: videotoolbox-copy` / `no`) | appears when mpv reports a decoder; the text replaces in place | static, `text-foreground` |
| notice row (a request that could not be honored) | appears once per episode as one line; never a dialog, never a toast, never a modal | static, `text-muted-foreground` |
| Reload All button | hover recolours, press takes the button's press scale, disabled dims to 50 % while a reload is in flight | `motion.fast`, `motion.pressScale` |
| reload status line | `Reloading every cell…` → `Reloaded N cells` / `… N still loading` / `… M failed`; the text replaces in place, no spinner and no layout jump | static, `text-muted-foreground` |
| hardware row | `Hardware decoding active` / `Software decoding`; replaces in place | static, `text-muted-foreground` |

Semantic tokens only in every file of the feature (`bg-background`,
`text-foreground`, `text-muted-foreground`, `border-input`, `bg-primary`,
`text-primary-foreground`, `bg-accent`, `ring`); no hex or palette classes. The
Select's `accessibilityLabel` is its visible label ("Decode Mode"), the button's
label is its own text, and both are reachable and operable by keyboard with the
layer's `focus-visible` ring. Reduced motion collapses the popup transition to
none, as the layer already does.

Motion inventory for the section: **no** new animation is introduced. Nothing
pulses, spins or slides; progress is text (DESIGN.md's status rule), and the only
motion is the shared Select popup and the button's press scale.

Cloud screenshot checklist (deferred): the section in light and dark with
`decode_mode = auto` and a decoder row showing `videotoolbox-copy`, then with
`decode_mode = software` and the row showing `no`, and one frame with the
reload status line mid-reload (`… still loading`). Copy-back flicker during a
divider drag is a deferred visual check.

## Release packaging icon (P3.7, issue #31)

The app icon is an original NativePlayer mark, not GridPlayer's logo: a
full-bleed `#1e293b` square (slate-800) holds an inset `#233046` rounded panel
(radius 184 at 1024 px), a 2×2 video grid of `#334155` tiles (radius 64, gap
48) and a mint `#5eead4` play triangle on the first tile with a rounded join.
The fourth tile carries three `#94a3b8` progress bars. The palette is the same
slate/mint family the shell uses, applied as fixed icon artwork rather than as
theme tokens, because a Finder/Dock icon is rendered outside the app's theme
context and must look identical in light and dark.

Source art is `packaging/icon.svg` (1024×1024 viewBox, pure geometry, no text,
no gradients, no external assets). `packaging/icon.png` is the 1024×1024 PNG
rendered from it and referenced by `nsh.json` `"icon"`; NSH converts it into
`Contents/Resources/AppIcon.icns`, and `scripts/package_macos.sh` regenerates
the `.icns` with an `sips` iconset + `iconutil` if a bundle ever lacks it. The
icon has no motion and no appearance variants: reduced motion, light/dark and
accent-color settings do not change it.

Checks run locally: PNG is exactly 1024×1024 with an opaque full-bleed
background (no white corners from rasterisation), the generated `.icns` is a
valid `Mac OS X icon`, the packaged bundle's `CFBundleIconFile` names an
`.icns` that exists, and the DMG-installed copy keeps it. Dock/Dock-magnification
rendering and the Finder Get Info preview are **N** (native-cloud only) because
this policy does not launch apps or show windows.

## Update check (P3.8, issue #32)

The update UI has three surfaces, all built from the existing `src/ui` layer
and the semantic theme tokens (no raw colors, no native alert):

- **The settings section** (`UpdateSettingsSection`): a `Switch` labelled
  "Check for updates automatically", an interval `Select` (Daily / Weekly /
  Monthly), a `Current version: X.Y.Z` line in `text-xs
text-muted-foreground`, and a `Check for Updates…` outline `Button` that is
disabled and reads "Checking..." while a check runs. Layout: `gap-3 p-4`, the
same rhythm as the Decoding section; the label column is `w-28` so the select
aligns with the other settings rows.
- **The automatic notice** (`UpdateAvailableBanner`): a `role="status"` row in
  `bg-card` with `border-border`, `shadow-sm`, `px-3 py-2` and `gap-3`; text
  `"NativePlayer <version> is available"` in `text-sm text-foreground`, then
  three small buttons (primary "View Update", ghost "Skip This Version", ghost
  "Dismiss"). It is deliberately **not** a dialog: an automatic check never
  covers the videos, never steals focus and never blocks playback.
- **The details dialog** (`UpdateNoticeDialog`): the shared `Dialog` (fade,
  `bg-popover`, `border-border`, `rounded-(--radius)`, `shadow-lg`), title in
  `text-base font-semibold text-popover-foreground`, body lines in `text-sm`
  and `text-xs text-muted-foreground`, and the three actions in one row:
  ghost "Later", outline "Skip This Version", primary "Open Download Page"
  (Cancel first, primary last, as the dialog rules ask). The notes excerpt is
  plain text (no markdown renderer): the release page has the formatted notes.

**Motion inventory:** no new animation is introduced. The banner appears and
disappears instantly (a notice must not slide into the video area), the dialog
uses the shared `Dialog` fade (`motion.fast`), the `Select` popup and the
button press scale are the existing shared motions, and every transition is
disabled under reduced motion by the shared controls. Nothing pulses, spins or
auto-dismisses.

**Accessibility and keyboard:** the switch has an `accessibilityLabel`
("Check for updates automatically"), the interval select one ("Check
interval"), the banner is announced as a status region, and all buttons carry
their visible labels (no icon-only control here). Tab order follows the DOM
order of the section, and the dialog's buttons are reachable and operable by
keyboard with the layer's `focus-visible` ring; Escape and the backdrop close
it through the shared `Dialog`.

**Copy:** "Check for Updates…" uses the U+2026 ellipsis; failures are one
polite line plus a sanitized reason (≤ 300 characters, single line); the
"Skip This Version" wording matches upstream GridPlayer.

**Verification (headless):** `src/features/updates/Updates.test.tsx` asserts the
section's texts, the non-modal banner (dialog closed), the dialog's notes and
buttons, the skip/later/open routing, the silent automatic failure and the
stale-response guard; `updateController.test.ts` covers the timer, due and
settings rules; `fetcher.test.ts` covers the 15 s abort. Native light/dark
screenshots of the section, banner and dialog, and the dialog over playing
videos, are **N** (native-cloud only) under the owner's headless-only policy;
their checklist is deferred with the release dry run, not fabricated here.

## Grid templates and structure editing (P3.2, issue #26)

The manager and the editing bar are dialogs and controls, not new surfaces: the
template dialog is `src/ui`'s `Dialog` with a `List` of the user's templates and
a `Field` for the name, and the bar is a bordered `bg-popover` panel of `Button`s,
`Switch`es and two `Slider`s. Every colour, radius, spacing, focus ring and
transition comes from the tokens and the `motion` helper; no raw colour and no
emoji or text glyph icon is introduced (the preset icons are the shell's own
SVG names, `grid-template-1-5` and friends).

Semantic controls only: `Button` for every command, `Switch` for the three
toggles (each with an `accessibilityLabel`), `Field` for the two name fields
(visible label = accessibility label, error line linked through
`accessibilityDescribedBy`), and `Slider` for the two crop percentages. Every
button works by keyboard with a visible focus ring; the dialog's Escape and its
`Done`/`Cancel` buttons both close it, and the confirmations are the app's own
system alert (`showAlert`), which the platform draws.

Motion inventory (each verified against the code):

| motion | token | where |
|---|---|---|
| dialog fade in/out | `motion.fast` (160 ms), `ease-out` | `src/ui`'s `Dialog` (unchanged) |
| button press scale | `motion.pressScale` / `pressScaleIcon` | `src/ui`'s `Button` (unchanged) |
| the name form appearing | layout only, no transition | `GridTemplateManagerDialog`'s `If` |
| the cells rearranging after a template | `TEMPLATE_MOVE_MS` = 240 ms (`base`), and **0** when `reduceMotion()` says so | `templateAnimation()`, read at call time |
| a disabled step / merge | no motion at all | `Button`'s `disabled:opacity-50` |

The cells' rearrangement is the grid surface's own animation (issue #10's
`LayoutAnimation` on the grid's boxes); `templateAnimation()` is what the surface
passes as its duration, so reduce-motion makes a template application land
instantly rather than sliding. Nothing animates in the manager itself.

States: a template row shows its name and its summary (`3×3, 1 big (9 videos)`);
the grid that is a preset gets a checkmark in the menu builder, and only then;
every step button is disabled exactly when the grid's own search says there is
no room, so a disabled button is "nothing would happen" and never a dead press;
`Save Current Grid…` is disabled when the grid is no template at all, and the
name field's `Save` is disabled while the name is blank or too long, with the
reason under the field.

Cloud screenshot checklist (deferred to `native-cloud`, nothing captured here):
the manager light and dark with two saved templates, a preset applied to four
videos, the overflow alert with `Close Videos`, the editing bar with a merged
cell selected, and the same bar with every step disabled in a 1×1 grid.

## P3.5 — Bookmark library, cell playlist, local list transfer and Move to Trash

Surfaces: `BookmarkLibraryDialog` (the cross-file manager), `CellPlaylistDialog`
(one cell's list), `PlaylistTransferDialog` (`.m3u` import/export beside
`.gpls`), and the platform Move to Trash alert. All four are `src/ui` `Dialog`s
over the existing tokens; nothing here introduces a new palette entry, radius or
type size.

| Surface / event | Motion | Reduced motion | Verified by |
|---|---|---|---|
| The library manager opens | The `ui` `Dialog`'s `fade` | `motion-reduce:transition-none` | `BookmarkLibraryDialog.test.tsx`: the dialog is found by its title, then its controls are pressed |
| A scope, sort or direction changes | None: the rows are a different array in the same frame. A transition would read as rows moving rather than the question changing | No motion to reduce | `BookmarkLibraryDialog.test.tsx`: each scope's count changes; `libraryRows.test.ts` pins the orders |
| Typing in the search | None: rows filter as typed, no cross-fade | Same | `BookmarkLibraryDialog.test.tsx`: two searches narrow to one row, clearing restores six |
| Selecting rows (checkboxes) | The `ui` `Switch`'s thumb, `fast` (180 ms) ease-in-out | `motion-reduce:transition-none` | `libraryRows.test.ts`: a scoped delete acts on the checked rows |
| A bulk delete asks, then acts | None on the rows: the confirmation is the platform alert (system motion), and the rows are gone in the frame the store answers | The system alert follows the system setting | `BookmarkLibraryDialog.test.tsx`: Cancel keeps six, confirm keeps four |
| A cell playlist opens | The `ui` `Dialog`'s `fade` | `motion-reduce:transition-none` | `CellPlaylistDialog.test.tsx`: 5,000 items, a window of rows |
| Selecting a row / Play Selected | None: the highlight is a class on the row the state names; the load is the shell's | No motion to reduce | `CellPlaylistDialog.test.tsx`: Play Selected loads item #4999's URI |
| Remove from List | None: the row leaves in the frame the list array changes | Same | `CellPlaylistDialog.test.tsx`: count 3 → 2 and the caption says the disk is untouched |
| An order choice or Reverse | None: the array is reordered, not animated. Reordering is the answer to a question, and a slide would hide which item went where | Same | `CellPlaylistDialog.test.tsx`: Sort by Name then Original Order restores the first row |
| The transfer dialog's notice appears | None: a `Text` line appears with the state | No motion to reduce | `TransferPreview` driven in the suite; the notice string is asserted |
| The Trash alert opens/closes | The platform alert's own system motion | The system's setting | `TrashConfirm.test.tsx`: both buttons and Escape are answered through `app.onDialog` |
| A failed move's notice | None: a non-blocking line, never a modal | Same | `TrashConfirm.test.tsx`: failure names the file and the reason, then reloads |

Finishing checklist (P3.5 surfaces): radius (`rounded-(--radius)` on list rows;
the `ui` controls' own) ✓; typography (`text-sm` rows and body, `text-xs` times,
file names, captions and columns, `font-semibold` only on the playing row) ✓;
spacing (Tailwind scale only: `gap-1`/`gap-2`/`gap-3`, `px-2 py-1.5`, `p-4`) ✓;
alignment (fixed-width time, number and length columns so a column lines up;
actions at the row's end) ✓; color (semantic tokens only: `bg-background`,
`bg-accent`, `bg-border`, `text-foreground`, `text-muted-foreground`,
`text-primary`, `text-destructive`; a bookmark's own `#rrggbb` is data, applied
through `style`, never a class or token) ✓; hover / pressed / focus-visible (the
`ui` controls carry them; every unlabelled control has an `accessibilityLabel`,
including the row's number button and the Reverse switch) ✓; states (empty
scope, empty list, filtered-to-nothing, 5,000 items, missing local file,
`Missing` badge, playing row, disabled delete while `permanent` or in flight,
Cancel and Escape branches, a failed move) ✓; motion (this inventory; nothing
added) ✓; reduced motion (`motion-reduce:` on the controls that move; nothing
here animates by design) ✓. Light/dark screenshots of the three dialogs and the
alert need a real macOS host window and are deferred to the cloud CI native VM
under the temporary local headless-only rule; no image is fabricated
(`docs/spike/p3.5-library-trash-verification.md` records exactly what remains).

## Diagnostics — Checkup, report and support bundle (P3.6, issue #30)

The Checkup is a **list of facts**, not a wizard: eleven rows in three groups
(Environment, Playback, Storage), each a status tag and one line, with the
"what to do about it" hint under the rows that have one. Nothing pulses, nothing
spins: progress is the text `k/11 - m:ss` (upstream's own format) and the row
that is running says `Checking…` (ADR `0026`).

| element | motion / state | token |
|---|---|---|
| status tag (`[ ok ]`, `[warn]`, `[fail]`, `[skip]`, `[ -- ]`) | replaces in place when its row answers; monospaced so the column never shifts | `text-muted-foreground` (passed/skipped), `text-foreground` (warning), `text-destructive` (failed) |
| row title | static; always the report's own label so the copy and the list read the same | `text-foreground` |
| row summary | `Not run` → `Checking…` → the result; replaces in place, no spinner | `text-muted-foreground` / tone per status |
| row hint | one line per hint line, under the summary; appears with the answer | `text-muted-foreground` |
| group heading | static, uppercase, letter-spaced | `text-muted-foreground` |
| progress text | ticks twice a second while a run is in flight; a fixed-width read so the line does not jump | `text-muted-foreground` |
| summary line (`All good`, `Nothing failed, 1 to look at`, `N failed`) | appears when the run ends; replaces in place | `text-foreground` |
| Run Checks / Run Again | label flips once a run has started; dimmed to 50 % while a run is in flight | `motion.fast`, `motion.pressScale`, `bg-primary` |
| Copy Report / Open Logs Folder / Open Data Folder | hover recolours, press takes the press scale; no confirmation | `motion.fast`, `motion.pressScale` |
| privacy notice | static, above the checkbox: logs and settings may contain local file paths | `text-muted-foreground` |
| Include current playlist checkbox | **off** on open; the thumb travels on the shared switch transition, reduced motion jumps | `motion.fast`, `bg-input` → `bg-primary` |
| Export Support Bundle… | dimmed while the panel is open or the archive is being written | `motion.fast`, `bg-background`/`border-input` |
| bundle status (`Saved <path>`, `Export cancelled.`, `The bundle could not be written: …`) | one line, replacing in place; the failure line is the only destructive tone on the screen | `text-foreground` / `text-destructive` |
| Reveal in Finder | appears only after a bundle is written; a ghost button beside Export | `motion.fast` |

Semantic tokens only (`text-foreground`, `text-muted-foreground`,
`text-destructive`, `border-border`, `bg-primary`, `text-primary-foreground`,
`bg-accent`, `ring`); no hex or palette classes, and status is never colour
alone — the tag text carries it, which is also what the copied report prints.
Controls: the dialog is a controlled `Dialog` (Escape and a backdrop press
close it), the run button's label is its own text, the checkbox's
`accessibilityLabel` is its visible label, and every button is reachable and
operable by keyboard with the layer's `focus-visible` ring.

Motion inventory: **no** new animation is introduced. The only motion is the
shared dialog fade, the switch thumb and the buttons' press scale, all of which
respect `reduceMotion`. A running check changes text, never layout: the row's
height is fixed by its three lines, and the hint lines appear under a summary
that is already there.

Cloud screenshot checklist (deferred, ADR `0026` §5): the dialog pending, running
and completed; the Filters row with its warning hint; the playlist box ticked with
the privacy note above it; a saved bundle with the Reveal button; and the same
screen in light and dark.

## Root application shell (ADR 0028)

This section was written before the root `App.tsx` shell code. It governs the integrated window mounted by root `App.tsx` (`Window id="main"`, `1440×900` default size) through `src/features/shell/AppShell.tsx` and its dialogs.

### Role, hierarchy and token contract

- **Primary task**: bring local media into a grid quickly, and reach every merged player capability from one native macOS menu bar and one compact window chrome without duplicating global state.
- **Hierarchy**: dark-capable video-first canvas (`bg-background`) → top chrome card (`bg-card`, `border-border`, `rounded-(--radius)` with a concentric control radius) with app identity, `player-core` version, appearance toggle, and grouped `ui` `Button` actions → workspace row pairing the real `<IntakePanel>` status surface with a session/transport summary card → non-blocking status footer (`text-muted-foreground`).
- **Tokens**: semantic roles only (`bg-background`, `bg-card`, `bg-popover`, `text-foreground`, `text-popover-foreground`, `text-muted-foreground`, `border-border`, `border-input`, `text-destructive`, `rounded-(--radius)`); zero raw hex, RGB or palette classes in shell code.
- **Control layer**: every button, switch, slider, icon and dialog shell comes from `src/ui/` (`Button`, `Switch`, `Slider`, `Icon`, `Dialog`, `showAlert`) or the feature-owned components listed in ADR `0028`; raw `nsh/base` controls are never imported by shell code.

### Motion inventory — Root application shell (`Window id="main"` and shell-owned sections)

Tokens come from `src/ui/motion.ts` (`instant` 120 ms, `fast` 180 ms, `base` 240 ms, `slow` 360 ms, `pressScale` 0.97, `enterRise` 8 pt, `enterScale` 0.97, `settle` curve `[0.22, 1, 0.36, 1]`).

| State change | Tool and tokens (as implemented) | Reduced-motion behaviour | Where verified |
|---|---|---|---|
| Shell card first appears on launch / open | `createMotion` `enter` keyframes (`opacity` 0→1, `translateY` `enterRise` 8→0, `scale` `enterScale` 0.97→1), duration `slow` 360 ms, `easeOut`, bound via `style={enter.style}` on `testID="shell-card"` | NSH `createMotion` under reduced motion lands immediately at final values (no rise, fade or scale travel) | `App.test.tsx` reduced-motion launch test + pure headless render assertion |
| Toolbar / card surfaces and theme toggle wash on appearance change | `transition-colors duration-[180ms]` (`motion.fast`) `ease-out` `motion-reduce:transition-none` on shell cards | `motion-reduce:transition-none` disables the transition; colours land immediately | Pure headless theme toggle test; native visual check deferred to `native-cloud` |
| Sun ↔ moon glyph in the theme toggle | Two `ui` `Icon` layers (`name="sun"` / `name="moon"`, `size={14}`) cross-fading via `transition-opacity duration-[240ms]` (`motion.base`) `ease-in-out` `motion-reduce:transition-none` (`opacity` 1/0 swap on `colorScheme()`) | `motion-reduce:transition-none` — no cross-fade, target glyph shown at once | Pure headless `scheme-label` and `Toggle color scheme` press test |
| Toolbar buttons (Add Files…, Settings…, Checkup…, Bookmarks…, Grid Templates…, Keyboard Shortcuts…, etc.) pressed or hovered | Owned by `src/ui/Button`: built-in hover wash (`motion.instant` 120 ms) and press scale (`pressScale` 0.97 over `motion.fast` 180 ms) inside the shared component (not re-styled per screen) | `src/ui/Button` disables transition under reduced motion | Pressed by label in pure headless tests (functionality and label state); native press-scale visual deferred |
| Mute label (`On` ↔ `Off`) and switch thumb | Switch row uses `src/ui/Switch` (`trackClass`/`thumbClass` styled in `ui` with its own `fast` state transition); label updates through JSX binding (`On`/`Off`, `text-muted-foreground` state colour transition `fast`) | Label swap is instant; switch transition disabled by `motion-reduce` in `ui` Switch | Pure headless `Mute audio` switch press (`Off` → `On`, `80%` volume drag) |
| Volume value label (`80%`) during slider drag | Direct signal binding `volume()` in `testID="volume-value"` — **no motion** on numeric readout (values update continuously during drag; animating a readout would lag finger/pointer) | No motion by design | Pure headless volume drag / `ui` Slider interaction test |
| Menu bar opens/closes, checkmarks and disabled items change | Native macOS application menu (`Menu.setApplicationMenu`) — system menu rendering owned by AppKit (`buildShellApplicationMenuItems` computed in one reactive `effect`); macOS menus use native fade/checkmark behaviour | System menu behaviour is macOS-controlled; labels/checkmarks update without custom JS animation | Pure headless `app.menu()` / menu structure and pure `shellMenus` builder tests; native menu tracking deferred |
| Shell-owned sections open or close (Updates & Language, Decoding & Playback, theme cards) | `src/ui/Dialog` (`animation="fade"`, `backdropClass` transparent on desktop, surface `bg-popover`, `transition-colors duration-[180ms]` `ease-out motion-reduce:transition-none`); open state kept in sync in `onOpenChange` | `Dialog` fade and surface transitions are reduced/instant under reduced motion (`ui` Dialog class carries `motion-reduce:transition-none`) | Pure headless open/close by button and Escape / `onOpenChange` tests |
| Feature dialogs open/close (Settings, Checkup, Bookmarks, Bookmark Library, Grid Template Manager, Keymap Editor, Legacy Import Prompt/Dialog, Translations Credits, UpdateNoticeDialog inside UpdateCenter) | Owned by each feature component and its `Dialog` (feature `Dialog` / `ui` `Dialog` fade motion; mounting state controlled by shell signals). Shell does not add a second competing wrapper animation around a dialog body | Each feature dialog's own reduced-motion behaviour applies (mounted components unmount dialog content on close rather than lingering off-screen) | Pure headless dialog open/close smoke tests in `AppShell.test.tsx` and `App.test.tsx` |
| Shell status footer / intake summary text updates (`intakeSummary`, last action, last opened URL, update status) | Instant signal binding text update (`text-xs text-muted-foreground` inside a plain bordered card `View` with no transition class on the text) — text content itself swaps at once without fade lag | Instant text swap (no motion) | Pure headless toolbar press tests asserting footer / status text |
| Now Playing live metadata / timer updates (1 Hz pump while session active) | **No motion** on Now Playing readout text — `media.refresh()` / `media.tick()` run on a cleaned-up interval and Rust dedupes equal states so unchanged snapshots do not repaint | Unchanged / static text updates; reduced motion irrelevant | Memory-port controller test with fake port (no real `MPNowPlayingInfoCenter`) |
| Grid layout changes from grid templates / Fit Shapes | Shell opens `GridTemplateManagerDialog` (feature motion) and calls controller methods (`applyBuiltIn`, `applyOwn`, etc.). Free Tiles placement motion (`TEMPLATE_MOVE_MS`, `shouldAnimateTemplate`) is owned by the feature's `GridEditBar`/surface when present, never re-animated in the shell | `shouldAnimateTemplate` / feature `reduceMotion()` gating governs placement motion | Template dialog button presses against real `GridTemplatesController` (`createRustGridTemplatePort`) in memory shell tests |

Kinds with **no** dedicated shell chrome motion, stated explicitly per Design Guides:

- **Selection that moves in shell chrome**: none in the shell chrome itself — the shell toolbar is a flat action group (not tabs or a sidebar of mutually exclusive pages), so no selection indicator slides. Tab/Select selection motion inside Settings, Bookmarks Library, Templates and Keymap Editor is owned by those feature components and `src/ui/Select`.
- **Drag / swipe / throw release on shell chrome**: none on shell cards or toolbar — the only draggable shell control is the `ui` `Slider` thumb (whose press/drag state is owned by `src/ui/Slider`); real grid drag/drop and Free Tiles pan are owned by the grid surface and `Intake` drop handling, outside shell chrome.

### Motion verification note (owner pure-headless rule)

Each implemented line above is verified in pure headless `nsh test` for its reactive/token/press/dispose contract and `motion-reduce:transition-none` / reduced-motion class or launch behaviour. Lines that require watching pixels move in a real AppKit window are **deferred** to `native-cloud` or a maintainer VM in future/passive tense; no screenshots are fabricated on this Mac.

### Finishing checklist (shell chrome)

- **Radius**: largest surfaces (cards and dialogs) use `rounded-(--radius)`; controls use `src/ui` component radius tokens (no one-off radii); `rounded-full` is not used on rectangular controls.
- **Typography**: three sizes only on shell chrome (`text-base font-semibold` headers, `text-sm` control labels, `text-xs` muted metadata/diagnostics); monospace is not used for prose; muted text uses `text-muted-foreground`.
- **Spacing**: spacing-scale gaps only (`gap-2`, `gap-3`, `gap-4`, `p-4`, `p-5`); related controls grouped tighter (`gap-2` inside a group) than section gaps (`gap-4` between groups).
- **Alignment**: cards align on a single leading/trailing spine (`px-4`/`p-4`); toolbar buttons wrap cleanly on narrow viewports (`flex-row flex-wrap`).
- **Colour & contrast**: semantic tokens only; status and errors use `text-muted-foreground` / `text-destructive` rather than raw palette colours; `bg-card` and `bg-popover` surfaces follow app-scoped `setColorScheme` (`colorScheme()` binding on `scheme-label`).
- **Hover, pressed and disabled states**: inherited from `src/ui/Button`, `src/ui/Switch`, `src/ui/Slider`; disabled Move to Trash and disabled update-check-while-checking items are expressed as `disabled` on menu items and controls up front (never callback vetoes).
- **Accessibility**: every button has visible `<Text>` text (no raw text in `<View>`); icon-only theme toggle keeps `accessibilityLabel="Toggle color scheme"`; mute switch has `accessibilityLabel="Mute audio"`; dialogs use accessible titles and controlled `open`.
- **Native visual verification**: deferred to `native-cloud` / maintainer VM under the owner local pure-headless rule (passive/future tense, zero fabricated images).

## Playback canvas — the root window's video stage (issue #79, ADR 0030)

The stage is the first surface in the shell that shows **video**, so its motion
rules are stated per layer. Everything is `src/ui` controls and semantic tokens;
no raw colour, no one-off radius, no new timing token.

### Motion inventory — playback stage, cells and the per-cell overlay

Tokens from `src/ui/motion.ts` (`instant` 120 ms, `fast` 180 ms, `base` 240 ms,
`slow` 360 ms, `pressScale` 0.97) and the overlay's own rules
(`overlay_delayed` 300 ms, `overlay_timeout` 3 s, `overlay_fade` 180 ms).

| State change | Tool and tokens (as implemented) | Reduced-motion behaviour | Where verified |
|---|---|---|---|
| The stage's surface and border wash on an appearance change | `transition-colors duration-[180ms] ease-out motion-reduce:transition-none` on `testID="playback-canvas"` (`bg-video-bg`, `border-border`) | `motion-reduce:transition-none` lands the colours at once | Pure headless render assertions; native light/dark capture in `RootPlaybackVisual.native.test.tsx` |
| A cell appears when a file opens | **No custom animation.** The cell frame is the layout snapshot's rectangle (`position: absolute`, `left/top/width/height`), so it is on the stage at its final geometry in one frame; a fade would compete with the video's first frame | Nothing to reduce (no motion by design) | `playbackController.test.ts` (cell count/rects), `AppShell.test.tsx :: the canvas opens an intake plan's file into a cell, pauses it and closes it` |
| The layout moves/resizes cells (mode change, Single Mode zoom, a closed cell) | **No layout tween in the shell.** The new rectangles come from `GridEngine` in one snapshot, as the P1.4 grid surface already does; a tween would desynchronise the `gpuView`'s own aspect fit | No motion by design | `playbackController.test.ts :: Single Mode zooms through the private layout and closing returns the bridge clean` |
| The Active Cell's border appears/moves | Instant `borderWidth` 0→2 swap with `token("primary")` in the cell's own style binding (no transition): the border must mark the cell the *next* press will act on, not chase the pointer | Instant (no motion) | `AppShell.test.tsx` (pressing a cell makes it `active=c1`); overlay `isActive` push in `playbackController.test.ts` |
| Summary pill and `Close All` appear when the first cell opens, and leave with the last | Instant mount/unmount (`<If when={cells().length > 0}>`); no fade, so the pill never floats over the video while fading | Instant (no motion) | `AppShell.test.tsx :: the canvas opens an intake plan's file into a cell…` (pill text and `shell-close-all`); `:: the canvas lays a folder's placements out as two cells…` |
| The empty state (title, subtitle, three `Open …` buttons) appears and disappears | Instant mount/unmount of a `bg-card` panel over the stage; its buttons inherit `src/ui/Button`'s hover wash (`instant` 120 ms) and press scale (`pressScale` 0.97 over `fast` 180 ms) | `src/ui/Button` disables its transitions under reduced motion | `AppShell.test.tsx` (empty state visible at 0 cells, gone at 1, back after Close All) |
| A cell's overlay chrome shows, fades and settles | **Inherited unchanged** from `CellOverlay`/`CellOverlayController`: `overlay_show` (`pointer`/`always`/`never`), `overlay_delayed` 300 ms, `overlay_timeout` 3 s, `overlay_fade` 180 ms opacity, `overlay_opacity` 70 %, `pointerEvents` `none` while away | `CellOverlay` reads `reduceMotion()` and sets the fade duration to 0 | `src/features/overlay/Overlay.test.tsx`, `Overlay.native.test.tsx`; pressed through the canvas in `AppShell.test.tsx` and `RootPlaybackVisual.native.test.tsx` |
| Buffering spinner, loading chip, error panel and notice over a cell | **Inherited unchanged** from `OverlayStatus` (the Rust stall reducer schedules the deadline; one `setTimeout` per cell) | Inherited from the overlay controller | `src/features/overlay/Overlay.test.tsx`; the canvas passes its state in (`playbackController.test.ts` asserts `mode` loading → video → error → stopped) |
| Play/pause, volume, seek and mute controls pressed on a cell | `src/ui/Button` / `src/ui/Slider` own press/hover/drag states; the shell adds no motion, and the status line and progress text are direct signal bindings (a numeric readout never animates) | `src/ui` controls carry `motion-reduce` themselves | `AppShell.test.tsx` (play/pause through the overlay, `playing=1`→`0`), `playbackController.test.ts` (transport routing) |
| Toast/notice copy for an intake outcome (`Open files: plan with 1 placement`) | Instant text swap in the footer / `shell-status` line (no transition class on the text) | Instant (no motion) | `AppShell.test.tsx`, `App.test.tsx` |

Kinds with **no** stage motion, stated explicitly per Design Guides:

- **Selection that moves on the stage**: none. The Active Cell is shown by its
  border appearing at once (no sliding indicator), because the cells are a
  free-form grid rather than a tab strip.
- **Drag / swipe / throw on the stage**: none. The hit layer owns click, wheel,
  pinch, pan and context-menu events; the only draggable control over a cell is
  the overlay's seek bar and volume bar (`src/ui/Slider`), and tile dragging
  remains the grid surface's own feature.

### Finishing checklist (playback stage)

- **Radius**: the stage and every cell use `rounded-(--radius)`; the summary pill
  and the empty-state panel use the same token; no one-off radii.
- **Typography**: `text-base font-semibold` for the empty state's title,
  `text-sm` for its description and control labels, `text-xs` for the summary and
  the `playback-engine-status` line; over a video the overlay keeps its own
  `text-overlay-text` tokens.
- **Spacing**: `gap-2`/`gap-3`/`p-6` on the empty state, `gap-2`/`px-2 py-1.5` on
  the pill, `top-2 left-2` placement — spacing-scale steps only.
- **Alignment**: the pill aligns to the stage's leading edge (`left-2`), the empty
  state centres in the stage; both sit inside the canvas's border, never over the
  cards below.
- **Colour & contrast**: `bg-video-bg` for the stage, `bg-card` + `text-foreground`
  for the empty state and the pill (so the text keeps the standard contrast on a
  dark video surface), `token("primary")` for the Active Cell's border; the overlay
  keeps `bg-overlay-surface`/`text-overlay-text`.
- **Hover, pressed and disabled states**: inherited from `src/ui/Button`
  (`Close All`, the three empty-state buttons) and the overlay's own controls;
  disabled `Prev`/`Next` on a single-file cell come from the overlay controller.
- **Accessibility**: every new button has visible `<Text>` and an
  `accessibilityLabel` (`Open Videos`, `Open Video Folder`, `Open Playlist`,
  `Close All Videos`); the cell's hit layer is the existing overlay input surface;
  `playback-summary` is prose and `playback-engine-status` is the one machine line.
- **Native visual verification**: `RootPlaybackVisual.native.test.tsx` captures
  `/tmp/np-playback-visual-evidence/*.png` on a target (four clips light/dark, a
  three-video playlist); the orchestrator reviews, optimises and commits the
  curated copies under `docs/screenshots/playback-canvas/`. Pure headless runs
  never open the app in that file.
### Playback stage control bars — final implementation note (supersedes the two CellOverlay rows above)

Visual acceptance on native AppKit replaced the root stage's `<CellOverlay>`
mount with direct per-cell `src/ui` control bars (see ADR 0030 §5.1 for the click
fall-through measurement that motivated it). The final rows for this screen:

| State change | Tool and tokens (final implementation) | Reduced-motion behaviour | Where verified |
|---|---|---|---|
| A cell's top and bottom control bars (title, Prev/Next, Mute, Close, Play/Pause, seek slider, time, Single Mode) | **No show/hide fade or timer** — bars stay mounted while the cell exists, inside `pointerEvents: "auto"` `bg-overlay-surface` pills above the picture; button press/hover and slider states come from `src/ui/Button` and `src/ui/Slider` | `src/ui` controls disable their own transitions under `motion-reduce`; bars never animate opacity | `AppShell.test.tsx` (`overlay-play-pause-c1`, `overlay-close-c1` presses); `RootPlaybackVisual.native.test.tsx` (non-headless capture and overlay presses) |
| Seek slider thumb and `m:ss` time readout on a cell | Direct signal bindings updated from the 500 ms status poll (no animation on numeric readouts); dragging emits an exact seek through `actions.onSeek` | Instant (no motion on numbers) | `RootPlaybackVisual.native.test.tsx` (times advance across frames) |
| Loading / error note on a cell before frames or on failure | Plain `text-overlay-text` line on the non-video surface (`Surface` component), no spinner animation | Instant (no motion) | `playbackController.test.ts` (cell states) |

## Icon buttons and nsh-icon Lucide family (issue #81, ADR 0031)

The shell's transport and utility controls are icon buttons over the official
Lucide outline vectors (extracted verbatim from `nsh-icon-lucide` 0.2.6, Lucide
1.43.0, ISC License — `src/assets/icons/LICENSE-lucide.txt`), drawn through the
one `src/ui/Icon` tint pipeline. `src/ui/Icon` is unchanged in behaviour: an
`<Image>` whose `tintColor` is `token(tone)` (default `foreground`). The SVG
sources are monochrome tint masks (`stroke="#000"`), never presentation colors;
rendered color is always the semantic token.

| State change | Tool and tokens (final implementation) | Reduced-motion behaviour | Where verified |
|---|---|---|---|
| The theme toggle's glyph swaps between `sun` and `moon` | **No cross-fade wrapper.** One icon-only `Button` (`variant="outline"`, `size="icon"`) whose `Icon`'s `name` is the reactive binding `dark() ? "moon" : "sun"`; the glyph swaps in one frame, and the `Appearance: Light|Dark` label beside it is a direct text binding (this supersedes the earlier sun/moon 240 ms cross-fade row for the toolbar theme control) | Instant (no motion by design) | `AppShell.test.tsx :: the theme toggle and toolbar draw ui/Icon glyphs while icon-only cell bars still take presses` (label flips both ways); `AppShellVisual.native.test.tsx`, `RootPlaybackVisual.native.test.tsx` (light/dark captures) |
| Pressing a Play/Pause icon on a cell | `src/ui/Button` press feedback: scale to `pressScaleIcon` (`0.95`) inside `size="icon"`, over `motion.fast` (`180 ms`) with the app's settle curve; the glyph swaps `pause` ↔ `play` in one frame from `cellNow()?.paused` | `src/ui/Button` carries `motion-reduce:transition-none` | `AppShell.test.tsx` (press ⇒ `playing=0`); `IconButtonsVisual.native.test.tsx` (`icon-paused-icons.png`: play triangles on two cells, pause bars on two) |
| Hovering an icon-only button with the pointer | The variant's hover wash (`hover:bg-secondary/80`, `hover:bg-accent`) over the same `180 ms` transition; no size or position change, so an icon never shifts under the pointer | `motion-reduce:transition-none` disables the wash transition | `src/ui/gallery.test.tsx` (button states); native capture on hover |
| A tooltip appears over an icon-only control | `src/ui/Button`'s `tooltip` wraps the word in a `nsh/base` `Tooltip` styled with `bg-popover` / `text-popover-foreground` / `border-border` / `rounded-(--radius)` / `text-xs` / `shadow-lg`; the host shows it after its own 500 ms pointer delay and at once when the keyboard moves focus there | The tooltip is a hint, not a motion the app runs; no app transition to reduce | `IconButtonsVisual.native.test.tsx` (icon buttons carry `tooltip`); `src/ui` `Button` type |

Kinds with **no** motion, stated explicitly:

- **Icon glyph swaps** (play/pause, mute/unmute, sun/moon): instant, because the
  glyph is the control's state, read from the same snapshot as its
  `accessibilityLabel` and `tooltip`; a fade would show a state the engine is
  not in.
- **Toolbar re-layout** when the icon-only buttons replace long labels: instant,
  with no layout tween — the toolbar is a wrap row and the icons simply occupy
  less of it.

### Finishing checklist (icon buttons)

- **Radius**: icon buttons use the shared `rounded-(--radius)`; the tooltip
  bubble uses the same token. No one-off radii.
- **Typography**: only the tooltip and the retained visible labels carry text
  (`text-xs` in the tooltip, the existing `text-sm`/`text-xs` labels in the
  toolbar, the unchanged `Appearance: Light|Dark` at `text-sm`).
- **Spacing**: `size-6` (24 pt) bars on cells and the default `size-8` (32 pt)
  toolbar buttons keep the 8-pt scale; the toolbar's `gap-2`, the cell pills'
  `gap-1.5` and the bottom bar's `gap-2 px-2 py-1` are unchanged, so the seek
  bar keeps its width.
- **Alignment**: every glyph is centred by `src/ui/Button`'s
  `items-center justify-center`; the leading icons on `Add Files…`, `Add
  Folder…` and `Open Playlist…` sit on the label's baseline row with the shared
  `gap-2`/`gap-1.5`.
- **Colour & contrast**: an `Icon` draws in `token("foreground")` by default;
  on `secondary`/`outline` buttons that is the button's own text color, so the
  glyph keeps the button's contrast in both appearances. No hex in `.tsx`;
  `#000` lives only inside the SVG tint masks (AGENTS.md §5), and `tintColor`
  supplies the rendered color.
- **Hover, pressed, focus and disabled states**: all inherited from `src/ui`
  `Button` (`hover:` wash, `active:scale-[0.95]`, `focus-visible:outline-2
  outline-ring`, `disabled:opacity-50`) — an icon button is a `Button`, so it
  gets the same states as a text one.
- **Accessibility**: every icon-only button keeps a visible `accessibilityLabel`
  (`Play`/`Pause`, `Mute or unmute cell`, `Close cell`, `Previous file`, `Next
  file`, `Toggle single mode for cell`, `Toggle color scheme`, `Open Settings`,
  `Open Checkup`, `Add Bookmark`, `Open Grid Templates`, `Open Keyboard
  Shortcuts`) and adds a matching `tooltip`; `size: "icon"` makes the label
  required **by the type**. The icon-only controls keep their old `testID`s, so
  the shell's existing selector contracts are unchanged.
- **Native visual verification**: `IconButtonsVisual.native.test.tsx` captures
  `/tmp/np-i81-visual-evidence/{icon-canvas-light,icon-paused-icons,icon-canvas-dark}.png`
  on a target (four silent clips); the orchestrator reviews, optimises and
  commits curated copies under `docs/screenshots/nsh-icon-buttons/`. Pure
  headless runs never open the app in that file.

### Per-cell icon state is a real subscription (issue #81 review r1)

`PlaybackController.cellView` now reads the published `state` signal before it
maps a cell record (ADR 0031 §5.1), so every per-cell binding — the Play/Pause
and Mute glyphs, their `accessibilityLabel`s and `tooltip`s, the title, the
`m:ss` readout and the seek slider — subscribes to the same publish that the
engine-status line reads. The behaviour the surfaces already showed (a glyph
that swaps with the cell) is now independent of how `<Each>` re-makes a keyed
row; the regression test `per-cell icon buttons update their label and glyph
binding after play-pause and mute presses` asserts the label flips
`Pause → Play → Pause` on screen, and `IconButtonsVisual.native.test.tsx` does
the same on the real host around `icon-paused-icons.png`. No motion change: the
swap stays instant (a glyph is state, not an animation).

## GridPlayer player-only window and Settings Hub (issue #83, ADR 0032)

The window is now the player and nothing else: the video canvas (`bg-video-bg`,
no border, no radius, no card padding) fills 856 of the 900 pt height, with a
44 pt transport strip under it holding the three ways to open media, one status
line and one gear. Every other control lives in the Settings Hub, a
`PagedDialog`-shaped wide dialog: 224 pt icon index with a search field, one
current page (icon + title + subtitle + scrolled cards), one `Done`.

**Tokens.** Only existing semantic tokens: `bg-video-bg` (canvas and window),
`bg-background` + `border-t border-border` (strip), `text-muted-foreground`
(status line), `text-overlay-text` + `bg-overlay-surface` (the empty state's
hint on the dark canvas), `border-dashed border-border` (the `EmptyCell` frame),
`bg-popover` / `text-popover-foreground` (dialog), `bg-card` (Hub cards),
`text-foreground` / `text-muted-foreground` (page title / subtitle),
`bg-secondary` for the active index row. No new token and no hex in `.tsx`.

| State change | Tool and tokens (final implementation) | Reduced-motion behaviour | Where verified |
|---|---|---|---|
| Opening the Settings Hub from the gear | `ui` `Dialog` (`animation="fade"`, `size="wide"`, `w-[880px]`, `bg-popover`, `rounded-(--radius)`, `shadow-lg`); the app runs no layout motion of its own | The host's fade is the platform's; no app transition to reduce | `App.test.tsx` (Hub opens, `settings-hub` measures 838×500); `SettingsHub.test.tsx` |
| Switching Hub pages with the index | **Instant.** The active row swaps `bg-secondary` ↔ `bg-transparent` (`variant="secondary"` / `"ghost"`) and the right pane's page body mounts in one frame (upstream `CurrentPageStackedWidget` has no page transition either) | Instant by design | `SettingsHub.test.tsx :: only the active page's body is mounted…` |
| Typing in `Search settings` | **Instant.** `Field`'s own `duration-[motion.instant]` border colour on focus; the index list is rebuilt keyed by page id, with no enter/exit animation | `Field` carries `motion-reduce:transition-none` | `SettingsHub.test.tsx :: the index search filters pages…` |
| Hovering an index row or a card action | `src/ui/Button`'s hover wash over `motion.fast` (`180 ms`) | `motion-reduce:transition-none` (in `Button`'s class) | `src/ui/gallery.test.tsx` |
| Pressing the empty state's `+` | `src/ui/Button` press scale (`pressScaleIcon`, `0.95`) over `motion.fast` | `motion-reduce:transition-none` | `App.test.tsx` (`canvas-open-files` shown on the shipped window); `GridPlayerUxVisual.native.test.tsx` (`empty-canvas-light.png`) |
| Closing the Hub (`Done`, Escape, backdrop) | The dialog unmounts (`ui` `Dialog`'s `If when={open}`); playback is untouched — the cells keep playing | Not applicable (no app motion) | `App.test.tsx`, `GridPlayerUxVisual.native.test.tsx` (four cells still playing after `Done`) |

Kinds with **no** motion, stated explicitly:

- **The transport strip does not animate** when the Hub opens or closes: it is a
  fixed 44 pt row, and the canvas never re-lays out because of a dialog.
- **The page header does not slide** when the page changes; the page body is
  replaced in one frame.
- **The empty state does not fade** in when the last cell closes; the dashed
  frame and the `+` are state, not an entrance.

### Finishing checklist (player-only window and Settings Hub)

- **Radius**: the empty state's frame and the Hub's cards and dialog all use
  `rounded-(--radius)`; the `+` is a `rounded-full` circle (64 pt) because it is a
  target, not a surface. No one-off radii.
- **Typography**: the Hub's page title is `text-base font-semibold`, its
  subtitle `text-xs text-muted-foreground`; card titles `text-sm font-semibold`;
  rows `text-sm`; values `text-xs text-muted-foreground`; the status line
  `text-xs`. The empty state's hint is `text-sm text-overlay-text` with a
  `text-xs` secondary line inside an `bg-overlay-surface` pill.
- **Spacing**: 44 pt strip (`px-3`, `gap-3`, `gap-1.5` inside the icon group),
  224 pt index with `gap-2` and `border-r pr-3`, `gap-4` between cards, `p-3`
  inside a card, `p-5` inside the dialog, 24 pt page icon over a `gap-2.5` row,
  500 pt body. All on the 4-pt/8-pt scale.
- **Alignment**: the strip's three groups are `justify-between` with the status
  line centred in a `min-w-0 flex-1` cell; every index row is
  `justify-start` with a 16 pt glyph and `gap-2.5`; the page header is a
  `gap-2.5` row with a 24 pt glyph.
- **Colour & contrast**: `video-bg` is near-black in **both** appearances
  (`0.13` light / `0.09` dark), so the empty state's text is `overlay-text`
  (0.98) and its secondary line sits on `overlay-surface`; the strip and the Hub
  are ordinary `background`/`card`/`popover` surfaces with `foreground` /
  `muted-foreground` text. No raw colour anywhere in `.tsx`.
- **Hover, pressed, focus and disabled states**: all inherited from `src/ui`
  `Button` (wash, `active:scale`, `focus-visible:outline-2 outline-ring`,
  `disabled:opacity-50`), including the gear, the three media buttons, the index
  rows, the card actions and `Move to Trash` (disabled without a deletable cell).
- **Accessibility**: every icon-only button keeps a required
  `accessibilityLabel` and a `tooltip` (`Add Files…`, `Add Folder…`,
  `Open Playlist`, `Open Settings`, `Add Bookmark`, `Grid Templates…`,
  `Keyboard Shortcuts…`, `Checkup…`, `Toggle color scheme`); each index row is
  named by its page title; `Search settings`, `Mute audio`, `Volume`
  (`label:Volume` is unique on its page) and the page title carry the same text
  as their visible label.
- **Native visual verification**: `GridPlayerUxVisual.native.test.tsx` captures
  `/tmp/np-i83-visual-evidence/{empty-canvas-light,player-4-videos-light,
  player-4-videos-dark,settings-hub-general-dark,settings-hub-library}.png` on a
  target with four silent clips and asserts the measured layout numerically;
  `AppShellVisual.native.test.tsx` captures the empty canvas and Hub in both
  appearances to `/tmp/np-i83-shell-visual/`. Pure headless runs never open the
  app in those files.

## Canvas file drop — drag-over overlay (issue #85, ADR 0033)

The canvas became a native file-drop destination: dragging files, folders or a
`.gpls` from Finder over the window shows one overlay until the drop lands. It
is the only new visual surface; the transport strip, the cells and the empty
state are unchanged.

### Motion inventory (drop overlay)

| State change | Tool and tokens (final implementation) | Reduced-motion behaviour | Where verified |
|---|---|---|---|
| A drag of local files/links enters the canvas | **Instant** (`If when={view().active}`): the frame and pill mount in one frame, with no transition. A drag has no entrance to animate, and any fade would flicker when a platform emits `DragLeave` before the next `DragEnter` | Instant by design (no transition to reduce) | `src/features/playback/canvasDrop.test.ts :: a drag over the canvas lights the overlay, and its leave clears it after the grace`; `src/features/playback/CanvasDropPreview.test.tsx :: the drag-over overlay shows each drop variant and never blocks the canvas beneath` |
| The drag crosses a child view and re-enters the canvas | **No visible change**: the leave waits `DROP_LEAVE_GRACE_MS` (60 ms) and an `Enter` inside it cancels the timer, so the scrim never blinks | Instant by design | `src/features/playback/canvasDrop.test.ts :: a drag over the canvas lights the overlay, and its leave clears it after the grace` |
| The drag really leaves without dropping | **Instant** unmount after the 60 ms grace | Instant by design | same test |
| The drop lands | **Instant** unmount, **synchronously in the drop handler** — before the async intake plan resolves — so the host's trailing `FileDragLeave` is a no-op and no scrim is ever left on screen | Instant by design | `src/features/playback/canvasDrop.test.ts :: a drop hides the overlay synchronously, then applies the plan it was given`; `App.test.tsx :: a Finder drop of local files on the shipped canvas adds cells and states the outcome`; `src/features/shell/CanvasFileDropVisual.native.test.tsx` |
| The outcome text appears | The strip's existing `Text` changes in one frame (`statusNotice()`), exactly like `Open files: …`; no entrance motion | Instant by design | `App.test.tsx` (drop outcome), `CanvasDropPreview.test.tsx` (`notice=Drop: added 1 item`) |

Kinds with **no** motion, stated explicitly:

- **The overlay never scales or slides in**; the pill is centred and static, so
  the drag stays readable while the pointer moves.
- **The canvas never re-lays out** for the overlay: it is `absolute inset-0`
  over the stage, `pointerEvents: "none"`, `zIndex` 80 (above the per-cell bars'
  50), so cells keep their rectangles and keep playing underneath.

### Tokens and layout (drop overlay)

- **Frame**: `absolute inset-2 rounded-(--radius) border-2 border-dashed
  border-primary` — the same 8 pt inset and radius as the GridPlayer empty
  state's dashed frame, in the accent token rather than `border`, because it is
  the drop target for the duration of the drag.
- **Pill**: `flex-row items-center gap-2.5 rounded-(--radius) bg-overlay-surface
  px-4 py-2.5` with a 18 pt `ui` `Icon` (`plus` for media, `list-video` for a
  playlist) tinted `overlay-text`, a `text-sm font-medium text-overlay-text`
  label and a `text-xs text-overlay-text` count. `overlay-surface` is the dark
  translucent surface the cells' own bars use, so the pill reads on both the
  black `video-bg` and a playing picture, in either appearance.
- **Copy**: `Drop to add videos`, `Drop to replace`, `Open dropped playlist`,
  plus `N item(s)` — three states, one sentence each, no instructions the user
  has to parse mid-drag.
- **Pointer rules**: every part of the overlay is `pointerEvents: "none"`
  (including the frame and the pill), so it cannot take a press, a context menu
  or the next file-drop event from the canvas underneath. Verified by pressing a
  button *under* an active overlay in `CanvasDropPreview.test.tsx`.
- **Accessibility**: the overlay is decorative feedback for a drag that the OS
  is already announcing; it carries no focusable control, no icon-only button
  and no `accessibilityLabel` of its own, and it disappears before the cells it
  describes appear.

### Finishing checklist (drop overlay)

- **Radius**: `rounded-(--radius)` on both the frame and the pill; no one-off
  radii.
- **Typography**: `text-sm font-medium` label, `text-xs` count — the same two
  steps the cells' bars and the empty state use.
- **Spacing**: `inset-2` frame, `px-4 py-2.5` pill, `gap-2.5` between icon, label
  and count — all on the 4-pt/8-pt scale.
- **Alignment**: the frame is inset symmetrically; the pill is centred in the
  canvas by the wrapper's `items-center justify-center`.
- **Colour**: `border-primary` (accent) + `bg-overlay-surface` +
  `text-overlay-text` tokens only; no raw colour anywhere in the `.tsx`.
- **States**: three label variants (add / replace / playlist) rendered and
  asserted; count singular/plural (`1 item`, `2 items`) asserted; no hover,
  pressed or focus state exists because the overlay takes no pointer events.
- **Native visual verification**: `CanvasFileDropVisual.native.test.tsx`
  captures `/tmp/np-i85-visual-evidence/{before-drop-empty,after-drop-3-videos-light,after-drop-4-videos-dark}.png`
  on a target with real silent clips; the orchestrator reviews them and commits
  curated copies under `docs/screenshots/file-drop/`. Pure headless runs
  never open the app in that file.

## Player polish — whole-window canvas, global OSD pill and modern Settings (issue #87, ADR 0034)

The 44 pt transport strip is gone: `playback-canvas` now fills **900 of 900 pt**
(it measured 856 with the strip), the open-media buttons live on the Hub's
Library page, and the two remaining pieces of canvas chrome float over the video
— one translucent **OSD status pill** near the bottom edge and one **global
control capsule** at `top-12 left-2` holding the group play/pause toggle, the
group mute toggle, the summary sentence and *Close All*. The Settings Hub keeps
its 880 × 540 pt wide box but is rebuilt as a macOS Settings surface: a 232 pt
`bg-muted` index rail, then a page header with a 40 pt icon tile, the page title
(`text-lg`) and subtitle over a hairline rule, then a scroll of grouped row
cards.

**Tokens.** Only existing semantic tokens, in both appearances:
`bg-video-bg` (canvas), `bg-overlay-surface` + `text-overlay-text` (status pill,
control capsule, empty-state hint), `bg-card` + `border-border` (every Settings
card), `bg-muted` (index rail), `bg-accent` (page icon tile),
`bg-primary` + `text-primary-foreground` (selected index row),
`text-foreground` / `text-muted-foreground` (labels, values, subtitles).
`src/ui/Button`'s `secondary` variant is what the capsule's three controls use,
exactly like the per-cell bars on the same surface. No new token, no hex, no
palette class in `.tsx`.

| State change | Tool and tokens (final implementation) | Reduced-motion behaviour | Where verified |
|---|---|---|---|
| The last cell closes / the first cell opens | **Instant.** The status pill and the control capsule are `If`-mounted with no transition: an OSD whose only job is to be readable in the next frame must not fade | Instant by design (no transition to reduce) | `App.test.tsx :: Space toggles every video…`; `AppShell.test.tsx :: the canvas opens an intake plan's file…` |
| The status sentence changes (`ready` → `Open files: …` → `Drop: added …`) | **Instant** text swap inside the existing pill; no entrance, no slide | Instant by design | `App.test.tsx :: root shell intake buttons…`; `CanvasFileDropVisual.native.test.tsx` |
| `Space`, the group play/pause button, the group mute button | **Instant** glyph and label swap (`play` ↔ `pause`, `volume-2` ↔ `volume-x`) driven by the same signal read; the control is a plain `ui` `Button`, so its own hover wash and press scale are `motion.fast` (180 ms) | `Button` carries `motion-reduce:transition-none` | `App.test.tsx :: Space toggles every video…`; `playbackController.test.ts :: the canvas's global mute toggle…` |
| Opening the Hub from the empty state's gear or `⌘,` | `ui` `Dialog`'s host fade (`animation="fade"`), `headerless`, same `w-[880px]` box; the app runs no layout motion of its own | The host's fade is the platform's; no app transition to reduce | `App.test.tsx` (both entrances, `settings-hub` measures 838×540) |
| Switching Hub pages | **Instant.** The active row swells to `bg-primary` with a `primary-foreground` glyph, the right pane's body mounts in one frame | Instant by design | `SettingsHub.test.tsx :: only the active page's body is mounted…` |
| Hovering an index row, a card action or a global toggle | `src/ui/Button`'s hover wash over `motion.fast` (180 ms) and press scale (`pressScaleIcon` 0.95 on the icon buttons) | `motion-reduce:transition-none` (in `Button`'s class) | `src/ui/gallery.test.tsx :: button variant and icon tone restyle after mount (reactive props)` |
| Closing the Hub | Dialog unmounts; the four cells keep playing behind it | Not applicable (no app motion) | `PlayerPolishVisual.native.test.tsx :: … Space toggles every video …` |

Kinds with **no** motion, stated explicitly:

- **The canvas never re-lays out** when the strip's controls or the Hub move:
  the OSD pill is `absolute` at `bottom: 44`, the capsule `absolute` at
  `top-12 left-2`, and neither is a flex child of the stage.
- **The status pill does not enter or leave** with a transparent-to-opaque fade:
  it is either mounted (with text) or not, so a drop confirmation cannot flicker.
- **The Settings cards do not stagger or slide** when a page changes; the whole
  page body is replaced in one frame, like upstream's `CurrentPageStackedWidget`.
- **The group toggles do not animate their glyph swap** beyond the button's own
  press feedback; a rotating play/pause icon would read as a spinner.

### OSD geometry (measured, not estimated)

| Element | Box | Notes |
|---|---|---|
| `playback-canvas` | the whole content viewport, at `y = 0`: 900 pt in pure headless, **891 pt** on a real 900 pt AppKit window (title-bar inset) | was 856 with the strip; `App.test.tsx` asserts `height === shell-main-column.height` and `900 ± 2`, `AppShell.test.tsx` the same at `960 ± 2`, and the three native visual files assert `|canvas − shell-main-column| ≤ 1.5` plus `≥ windowHeight − 16` on the real host |
| status pill wrapper | `absolute`, `bottom: 44`, `left: 0`, `right: 0`, `alignItems: "center"`, `zIndex: 70`, `pointerEvents: "none"` | sits **above** the per-cell bottom bars (32 pt tall at `bottom-1`), which is why it never covers a seek bar |
| status pill | `bg-overlay-surface`, `rounded-(--radius)`, `px-3 py-1`, `max-w-[560px]`, `text-xs text-overlay-text` | one line (`line-clamp-1`); the 560 pt cap is what makes a long drop sentence clamp instead of spanning the window |
| control capsule | `absolute top-12 left-2`, `bg-overlay-surface`, `rounded-(--radius)`, `px-2 py-1`, `gap-2`, `zIndex: 60` | below the per-cell top bars (`top-1`, ~28 pt) and far above the bottom bars of a 2×2 grid |
| global toggles | `variant="secondary" size="icon"`, `size-6`, 14 pt glyph | same hit area and look as every per-cell control |
| Hub body | 838 × 540 pt inside the 880 pt dialog | rail 232 pt (`bg-muted p-2.5`, `gap-2.5`), `gap-4` between panes, right pane `px-1 py-1` |
| page header | 40 pt icon tile, `text-lg` title, `text-xs` subtitle, `border-b border-border pb-3` | `settings-page-icon` is the 22 pt glyph inside the tile |
| row cards | `border border-border bg-card px-4 py-3`, `rounded-(--radius)`, `gap-2.5` between cards | `inline` (Switch/Select on the right) or `stacked` (full-width Slider/Field, and every Select row in the 384 pt playlist scope, where a `Reset` shares the row and an inline control would squeeze the label) |

### Finishing checklist (player polish)

- **Radius**: `rounded-(--radius)` on the status pill, the capsule, the empty
  state's frame, the icon tile, the index rail and every row card; the empty
  state's `+` stays `rounded-full` because it is a target. No one-off radii.
- **Typography**: page title `text-lg font-semibold`, subtitle
  `text-xs text-muted-foreground`; card titles and row labels
  `text-sm font-semibold` / `text-sm font-medium`; row values
  `text-xs text-muted-foreground`; the OSD sentence and the capsule's labels
  `text-xs text-overlay-text`. The subtitle keeps `testID="settings-page-subtitle"`.
- **Spacing**: 12 pt (`gap-3`) between Hub page cards, 10 pt (`gap-2.5`) between
  inline rows, `p-4` inside a card and `px-4 py-3` inside a row card, `gap-2.5`
  inside the rail and `gap-1` between rail rows, `gap-4` between the panes, and
  `py-1` / `gap-2` inside the OSD capsule — all on the 4-pt/8-pt scale.
- **Alignment**: the rail's rows are `justify-start` with a 16 pt glyph and
  `gap-2.5`; the page header is a `gap-3.5` row (40 pt tile, then title over
  subtitle); the OSD pill is centred by its full-width wrapper; the capsule's
  items are vertically centred with a fixed 24 pt control height, so the summary
  text and the two glyphs share one baseline.
- **Colour & contrast**: the canvas is `video-bg` (near-black in both
  appearances) and every piece of chrome on it is `bg-overlay-surface` with
  `text-overlay-text`; the capsule's controls are `secondary` like the per-cell
  bars, so their glyphs read in light and dark. The Settings surfaces are
  `card`/`muted`/`accent`/`popover` with `foreground` and `muted-foreground`
  text. No raw colour anywhere in `.tsx`.
- **Hover, pressed, focus and disabled states**: inherited from `src/ui`
  `Button` for the gear, both group toggles, *Close All* and every card action;
  `focus-visible:outline-2 outline-ring` and `disabled:opacity-50` come with it.
  The status pill takes no pointer events at all, so it has no hover state by
  design.
- **Accessibility**: the two new icon-only buttons carry required
  `accessibilityLabel`s and tooltips that state the *action*
  (`Pause all videos` / `Play all videos`, `Unmute all videos` / `Mute all
  videos`), and their labels are bound to live state, so a screen reader (and
  `app.accessibility`) always hears what pressing will do. The empty-state gear
  keeps `Open Settings`; every rail row is named by its page title; the Hub's
  dialog keeps its accessible name through `title` even though the header is
  suppressed.
- **Native visual verification**: `PlayerPolishVisual.native.test.tsx` captures
  `/tmp/np-i87-visual-evidence/{polish-empty-canvas-light,
  polish-4-videos-muted-light,polish-settings-general-dark,
  polish-4-videos-paused-dark}.png` on a target with four silent clips, asserting
  the 900 pt canvas, the absent strip, the OSD pill clear of the seek bars, the
  muted-by-default label, and that `Space` pauses and resumes all four real
  sources. Pure headless runs never open the app in that file.

## Canvas top hover bar and the dropped file's first frame (issue #89, ADR 0035)

The global control capsule moved from a permanent OSD at the canvas's top-left
(`top-12 left-2`) to a centered floating bar at its **top edge** that is
**mounted only while the pointer is near it**. The second change is invisible by
design: a dropped video's first frame is now the full canvas instead of a
`320×180` box in the corner (ADR 0035 §2–§3).

**This supersedes the two earlier rows about the summary pill**: "Summary pill
and `Close All` appear when the first cell opens, and leave with the last"
(motion inventory — playback stage, cells and the per-cell overlay) and the
pill's `top-2 left-2` spacing/alignment lines in that section's finishing
checklist. The pill is no longer always mounted, no longer pinned to the leading
edge, and its summary sentence is not readable while the bar is hidden.

### Motion inventory (top hover bar)

| State change | Tool and tokens (final implementation) | Reduced-motion behaviour | Where verified |
|---|---|---|---|
| The pointer enters the canvas's top band (top 80 pt) | **Instant** mount of `playback-summary-pill` inside `<If when={cells().length > 0 && topControlsVisible()}>`: no fade, no slide, no scale. An OSD that fades in over a playing video shows a half-transparent capsule; the bar is either there or it is not | Nothing to reduce (no transition by design); the capsule's buttons keep `src/ui/Button`'s own `motion-reduce:` rules | `App.test.tsx :: the global control bar lives at the top, appears on hover and hides again`; `src/features/playback/CanvasDropPreview.test.tsx :: a Finder drop on the canvas adds cells through the intake port` |
| The pointer leaves the band (or the canvas) | **Instant** unmount after a **250 ms** grace (`TOP_CONTROLS_HIDE_GRACE_MS`); every further move outside the band restarts the grace, and a move back inside cancels it | Nothing to reduce (a timer, not a transition) | `App.test.tsx :: the global control bar lives at the top, appears on hover and hides again`; `src/features/shell/AppShell.test.tsx` (reveal before Close All) |
| The pointer rests exactly on the band's edge (80–84 pt) | **No change**: 4 pt of hysteresis (`TOP_CONTROLS_HYSTERESIS_PT`), so a pointer on the boundary never flickers the bar | Nothing to reduce | `App.test.tsx` (the pointer parks on the canvas middle, the bar is gone; at 36 pt it is up) |
| Pressing a group toggle or Close All on the revealed bar | `src/ui/Button`'s press scale (`pressScaleIcon` 0.95 over `motion.fast` 180 ms) and hover wash (`instant` 120 ms); the bar stays up because the capsule sits inside the band | `src/ui/Button` carries `motion-reduce:transition-none` | `App.test.tsx :: the global control bar lives at the top, appears on hover and hides again` (mute press keeps the bar up); `src/features/shell/PlayerPolishVisual.native.test.tsx` (both group toggles) |
| The last cell closes (Close All, or the last cell's own Close) | The bar unmounts with the cells: `topControlsVisible` is a `linkedSignal` over the cell count, so a change to the set of videos resets it to hidden | Nothing to reduce | `App.test.tsx :: the Settings toggle for Start new videos muted applies to the next video opened` (bar gone after Close All) |
| A dropped file's cell appears | **No size transition and no fade**: the cell's `<View>` draws the layout snapshot's rectangle from its first frame (ADR 0035); it is at its final geometry in one frame, so nothing "grows" out of a corner box | Nothing to reduce (no motion by design) | `App.test.tsx :: a dropped file's first cell frame is the whole canvas, never a small box`; `src/features/playback/playbackController.test.ts :: the first cell publishes the full canvas rectangle before any status arrives` |
| A container resize / layout change moves the rectangles | **No tween**: the new rectangles arrive in one published snapshot. The publish signature now carries the geometry, so a rectangle-only change repaints at once instead of keeping the old size | No motion by design | `src/features/playback/playbackController.test.ts :: a container resize republishes the cell rectangles even when nothing else changed` |

Kinds with **no** motion, stated explicitly:

- **The bar never slides in from the top edge.** It is a mounted/unmounted OSD,
  not a drawer: a slide would make the press target move under the pointer.
- **The bar never fades.** No opacity transition, no half-transparent capsule
  over the video, and therefore nothing to reduce under `motion-reduce`.
- **The cell's first frame never animates**, so there is no size change from a
  placeholder rectangle to the full canvas.

### Tokens and layout (top hover bar)

- **Position**: full-width wrapper (`position: "absolute"`, `top: 10`,
  `left: 0`, `right: 0`, `alignItems: "center"`, `zIndex: 60`,
  `pointerEvents: "none"`) with the capsule centered inside it — the same
  centring idiom as the floating status pill. `top: 10` keeps the whole capsule
  (≤ 50 pt) inside the 80 pt reveal band.
- **Capsule**: `flex-row items-center gap-2 rounded-(--radius) bg-overlay-surface
  px-2 py-1`, `pointerEvents: "auto"`, `zIndex: 60` — the identical surface,
  radius and padding steps the pill already used, so the bar reads the same in
  light and dark over any picture.
- **Controls**: unchanged `src/ui/Button`s and `src/ui/Icon` glyphs
  (`pause`/`play`, `volume-2`/`volume-x`, `circle-x`), 24 pt icon buttons plus
  the `Close All` text button; live labels `Pause all videos` / `Play all videos`
  and `Unmute all videos` / `Mute all videos`.
- **Alignment**: the capsule is centered on the canvas (`x + width / 2` within
  12 pt of the canvas centre, asserted on the real host) and its top is 0–24 pt
  below the canvas's top edge.
- **Hover anchor**: `canvas-top-hover-zone`, `height: 72`, `pointerEvents:
  "none"`, `zIndex: 1` — geometry only, transparent to presses, context menus and
  file drops, so a cell's own top bar still takes its input.
- **Accessibility**: while hidden, none of the bar's controls exist for
  assistive technologies either (they are unmounted, not just invisible); while
  revealed, the two icon-only buttons keep their `accessibilityLabel`s and
  tooltips stated as actions.
- **Native visual verification**: `PlayerPolishVisual.native.test.tsx` captures
  `topbar-revealed-4-videos-muted-light.png` (bar up, four muted sources) and
  `4-videos-paused-by-space-bar-hidden.png` (bar hidden, all four paused by
  `Space`) into `/tmp/np-i89-visual-evidence/`; the orchestrator reviews,
  optimises and commits the curated copies under
  `docs/screenshots/canvas-topbar-drop-flash/`. Pure headless runs never open the
  app there.

## Hidden window title bar — the dark canvas reaches the window's top edge (issue #91, ADR 0036)

Supersedes, for the shipped player window only, the title-bar wording above:
- "**Native AppKit chrome.** The system title bar and traffic lights stay" (Visual
  direction) — the traffic lights stay, the *bar's surface* does not.
- the `891 pt` content-view figure and the "title-bar inset" note in the
  "Playback canvas" and "Player polish" geometry tables.

**The decision.** `<Window id="main">` ships
`titleBar={{ style: "hidden", height: 28 }}` (`App.tsx`): NSH's
`FullSizeContentView` + transparent, untitled title bar. macOS keeps its native
traffic lights (`controls: "system"`, no app-drawn buttons), the window `title`
stays `"NativePlayer"` for the Dock, the app switcher and accessibility, and the
dark `video-bg` canvas is the window's top edge in **both** appearances.

**Geometry (measured, not estimated).**

| Element | Box | Notes |
|---|---|---|
| `playback-canvas` | the whole window, at `y = 0`: **900 pt**, in pure headless and on the real 900 pt AppKit window alike | the hidden title bar removes the old 891 pt content-view inset; `App.test.tsx` asserts `y === 0`, `height === shell-main-column.height` and `900 ± 2`; the native visual files keep `\|canvas − shell-main-column\| ≤ 1.5` and `≥ windowHeight − 16`, which hold for both geometries |
| `titleBar().height` | **28 pt** | the traffic-light band and the drag band; `titleBar()` is reactive (full screen included) |
| `canvas-window-drag-strip` (empty canvas) | `absolute`, `top: 0`, `left: 0`, `right: 0`, `height: 28`, `zIndex: 40`, `pointerEvents: "auto"`, `desktop={{ windowDrag: true }}` | full canvas width while no cell exists; the window's own draggable bar |
| `canvas-window-drag-strip-<cell>` | same box inside each open cell | per-cell because `zIndex` orders siblings: a stage-wide band would cover every cell's top bar (50) and eat its Mute/Close presses |
| corner cell's title pill | `left = round(titleBar().left) + 10` (≈ 80 pt with the traffic lights), `right = 4`, `top-1` | only the cell touching the canvas's top-left corner; every other cell keeps the `left-1` 4 pt inset, and `titleBar().left = 0` in full screen returns it to 4 |
| global top bar (issue #89) | unchanged: `top: 10`, centered, `zIndex: 60` | still above the bands (`40`), so its group toggles and Close All keep their presses |

**Motion.** None added: the chrome is instant. Revealing the issue #89 bar keeps
its existing 250 ms hide grace; the title pill moves only when the platform
reports a new `titleBar().left` (entering or leaving full screen), which is a
layout change with no app animation, and `reduceMotion` has nothing to reduce.

**Finishing checklist.**

| Item | Result |
|---|---|
| Radius | unchanged (`--radius` on the pill, bars and capsule); the window chrome has no drawn radius |
| Typography | unchanged; no new text at the top edge |
| Spacing | traffic-light gap 10 pt, cell bar inset 4 pt, drag band 28 pt — all multiples of the 2/4 pt rhythm |
| Alignment | the canvas's top edge is the window's top edge (`y = 0`); the band and canvas share edges exactly |
| Color | tokens only (`bg-video-bg`, `bg-overlay-surface`); no light surface at the top in either appearance |
| Hover | the band reveals the issue #89 bar (asserted); the pill and bars hover as before |
| Pressed | native traffic lights; bar buttons keep the `ui/Button` wash and press scale |
| States | empty canvas vs playing grid both covered; full screen covered by `titleBar().left = 0` |
| Motion | none added (see above) |

**Pixel evidence** (native, orchestrator): `docs/screenshots/window-titlebar/` —
empty canvas in Light, four videos in Light, the revealed bar in Light and in
Dark, each captured from a real `app.screenshot` by
`WindowTitleBarVisual.native.test.tsx`.


### Preview-host window drag strips (append-only note for issue #91 review L1)

`PlaybackCanvas`'s explicit `desktop={{ windowDrag: true }}` strips mount only when the host passes `windowDragStripPt > 0` (production `App.tsx` passes `28` via the same `WINDOW_TITLE_BAR_PT` constant used by `<Window titleBar>`). Preview hosts that keep a default system title bar (such as `AppShellPreview`) omit the prop (`0`), so they mount **no** window-drag strip above `canvas-hit` — cell top-strip focus clicks and context menus stay untouched and dragging uses the native system title bar. Instant mount/unmount, no motion; `motion-reduce` unaffected. Verified by `CanvasDropPreview.test.tsx` and `App.test.tsx`.
