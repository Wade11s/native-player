# ADR 0036: A hidden macOS title bar for the root player window

Status: accepted (issue #91, on the player-only window of ADR 0032, the canvas
of ADR 0030, the top hover-reveal bar of ADR 0035 and the canvas file drop of
ADR 0033).

Related: ADR 0009 (window chrome and bounds), ADR 0028 §4 (shell launch
overrides), ADR 0030 (playback canvas), ADR 0032 (player-only window and
Settings Hub), ADR 0033 (canvas file drop), ADR 0035 (top hover-reveal global
bar and the dropped file's first frame), SPEC §9.2 (main window anatomy),
`nsh-platform-macos` 0.10.1 `src/chrome.rs` (`TitleBarStyle::Hidden`),
`nsh-core` `element/desktop.rs` (`title_bar`) and `input.rs`
(`in_hidden_title_bar`, `window_drag`).

## 1. The defect the owner reported

On a real macOS window the player had a light strip across its top: the system's
title bar. With a dark video canvas that strip reads as dead, non-player chrome
(appearance-dependent, light in Light appearance — the worst case), and it costs
9 pt of video: the content view was 891 pt of a 900 pt window. The owner asked
for the dark canvas to reach the window's top edge.

## 2. Root cause (verified in NSH 0.10.1 source)

`<Window>`'s `titleBar.style` defaulted to `"default"`, so
`nsh-platform-macos` kept `NSWindowStyleMask::Titled` and laid the content view
out below the title bar. The white/light band is `NSWindow`'s own title bar, not
anything the app drew.

`TitleBarStyle::Hidden` is the platform's official answer (`chrome.rs`): it adds
`NSWindowStyleMask::FullSizeContentView`, calls
`setTitlebarAppearsTransparent(true)` and `setTitleVisibility(Hidden)`, keeps the
system traffic lights (`controls` default `"system"`), centers them in
`titleBar.height`, and paints the window and its root container with the theme's
`surface.background`. The root `NshView`'s frame becomes the whole
`contentView.bounds` (`window.rs`, `ViewWidthSizable | ViewHeightSizable`), and
`nsh-core` does **not** inset the root layout by `env.title_bar.top` — so the app
draws to `y = 0` and the content view is the whole 900 pt window.

`env.title_bar` stays available reactively as `titleBar()` from `"nsh/desktop"`
(`TitleBarArea { height, left, right }`, "reading subscribes", including entering
and leaving full screen). The same area also defines the native window-drag band
(`input.rs` `in_hidden_title_bar`).

## 3. Decision

1. **The root player window hides the title bar; it does not replace it.**
   `App.tsx` ships:

   ```tsx
   <Window
     id="main"
     title="NativePlayer"
     defaultSize={{ width: 1440, height: 900 }}
     titleBar={{ style: "hidden", height: 28 }}
   >
   ```

   - `title` stays `"NativePlayer"`: it is still the Dock name, the app
     switcher's name, the window's accessibility name and the metadata the
     `Window` menu and `windowController` keep in sync. Only the drawn text is
     hidden.
   - `controls` is left at its default `"system"`: macOS keeps its real
     traffic lights, with their native hover, keyboard (`⌘W`, `⌘M`) and
     accessibility behavior.
   - `height: 28` is the bar's band: the traffic lights are centered in it and
     `titleBar().height` reports it. It is also the height of the explicit drag
     band below, so the two always agree.
   - The outer `<View class="h-full flex-1 bg-video-bg">` is unchanged: its dark
     surface now paints the window's top edge.

   **This supersedes, for the root player window only, the historical
   default-title-bar note** in ADR 0009 §Decision 1 and the native-title-bar
   recommendation in SPEC §9.2 ("chosen in DESIGN.md; native recommended"). Both
   historical documents are left unmodified; this ADR is the current decision for
   the shipped player window. The platform's *system* title bar is still the
   default for every other window (the `NativeOsCheckHost` probe window, the
   preview hosts), and no new app window hides its bar.

2. **Custom app-drawn window controls were rejected.** `controls: "app"` would
   hide the traffic lights for the app to draw its own (`windowControl` views).
   That trades a native, accessible, appearance-correct, keyboard-driven control
   set for hand-drawn glyphs, against the NSH design rules (semantic controls,
   `accessibilityLabel`, `reduceMotion`) and the owner's "macOS native buttons
   stay native" requirement. macOS users expect the traffic lights; the only
   visual defect was the bar's *surface*, which `style: "hidden"` fixes without
   touching the controls.

3. **The top-left cell's title pill clears the traffic lights.**
   `PlaybackCanvas.tsx`'s `topBarLeft(controller, cellId)` reads
   `cellRect(...)` and `titleBar()`: the ONE cell whose rect touches the canvas's
   top-left corner (`rect.x <= 1 && rect.y <= 1`) and whose `left > 0` starts its
   top bar at `Math.round(titleBar().left) + 10` pt — a clean 10 pt gap after the
   lights; every other cell keeps the bar's own 4 pt (`left-1`) inset. Because
   `titleBar()` subscribes, entering and leaving full screen moves the pill aside
   and back. It is written as an inline `style` object (`style` wins over
   `class` per property) with explicit `left`/`right` numbers, and `props.cellId`
   is read inside the call (never destructured), so the binding stays reactive.

4. **An explicit window-drag band keeps the top strip draggable.**
   `input.rs`'s `window_drag` checks the nearest view's `windowDrag` prop
   **before** press handlers, and `canvas-hit-<cell>` has an `onPress` (focus the
   cell) — so a press on the canvas's top band would otherwise stop the implicit
   hidden-bar drag. `PlaybackCanvas.tsx` therefore renders
   `desktop={{ windowDrag: true }}` bands at `zIndex: 40`:

   - `canvas-window-drag-strip`, at the stage root, while the canvas is EMPTY
     (no cell to carry it), full canvas width;
   - `canvas-window-drag-strip-<cell>`, inside each cell, below that cell's own
     bars.

   **Why per-cell bands and not one stage-wide band:** `zIndex` orders siblings
   of one parent, so a stage-level band at `zIndex: 40` paints (and hit-tests)
   above every whole cell — including each cell's top bar at `zIndex: 50` inside
   its own cell — and swallowed the cell Mute/Close presses (caught by
   `AppShell.test.tsx`: "a press there reaches `id:canvas-window-drag-strip`").
   A band inside the cell sits in the same sibling list as that cell's bars, so
   `50` beats `40` and every bar control keeps its press. Between cells the
   grid gap has no press handler, so NSH's implicit hidden-bar drag still
   applies; within a cell the band is 28 pt tall at its top edge, exactly the
   hidden bar's band.

   `zIndex: 40` also sits below the hover-revealed global bar (`zIndex: 60`), so
   its group buttons and Close All take their own presses, and the band carries
   no `onFileDrop`: NSH walks up to the nearest handler (`playback-canvas` in
   `AppShell.tsx`), so drag-and-drop is unaffected (ADR 0033).

## 4. What this changed in tests

- `App.test.tsx` (pure headless, runs in CI): the player-only test now asserts
  the hidden-bar geometry rather than a tolerated inset — `playback-canvas` and
  `shell-main-column` start at `y = 0` and the canvas equals the column's
  height; a new test asserts `canvas-window-drag-strip` at the canvas's top edge,
  its bar height (`20..30` pt around the shipped 28) and full canvas width, then
  after a drop the per-cell band (as wide as its cell, just as tall), the corner
  title pill's clearance (≥ 4 pt inset, never past a quarter of the cell, never
  into the Mute button), that the global bar reveals when hovering the band, and
  that a group toggle above the band still takes its press.
- `AppShell.test.tsx` unchanged and green: the per-cell bands prove the cell bars
  still receive every press.
- New native visual file `WindowTitleBarVisual.native.test.tsx` (skips before
  `open` on pure headless): on real AppKit + real libmpv it asserts `y ≤ 0.5`
  and full-height canvas, the 28 pt full-width band with the empty canvas, the
  corner pill at `x ≥ 60` clear of the traffic lights and of Mute, the per-cell
  bands with four cells, the bar revealed from the band, and captures
  `titlebar-empty-light.png`, `titlebar-4-videos-light.png`,
  `titlebar-hover-bar-light.png`, `titlebar-hover-bar-dark.png`.
- The three older native visual files keep their executable assertions
  (`|canvas − shell-main-column| ≤ 1.5`, `≥ WINDOW_HEIGHT − 16`, `y ≤ 2`): they
  hold for both the old 891 pt and the new 900 pt content view, so only their
  comments now describe the hidden bar.
- `src/features/nativeCheck/NativeOsBehavior.native.test.tsx` and
  `src/features/window/**` needed no change: their probe window keeps the system
  title bar, and their window title state (`"NativePlayer"` / the grid-composed
  title) is unaffected by hiding the bar.

## 5. Risks and non-changes

- **Not changed**: `nsh.json`, `nsh.lock`, `ext/**`, Cargo manifests, the `ui`
  layer, the Settings Hub, the menus, the `MediaSource` seam, the shell launch
  config. No new icon, no new component, no motion (the chrome is instant; there
  is nothing to animate).
- **Traffic lights over video** (hidden bars are the macOS norm, full screen
  included): the corner pill steps aside via `titleBar().left`; every other cell
  bar is untouched. In full screen macOS hides the lights and reports
  `left = 0`, so the pill returns to the normal 4 pt inset.
- **Window dragging** now depends on the band being above the cell hit layers
  and below the bars. That ordering is asserted in pure headless, so a future
  restack fails in CI rather than shipping a window that cannot be moved.
- **Appearance**: no light surface is drawn by the app at the top edge in either
  appearance; the window's own background (theme `surface.background`) is only
  visible behind the app's `bg-video-bg` surface, which is opaque.

## 6. Verification

Pure headless (implementer run): `nsh check` (no type errors), `nsh build`
(0 warnings), `App.test.tsx` 18/18, `AppShell.test.tsx` 18/18, the full
`nsh test`, and unmodified `./scripts/ci-verify.sh`.

Native run (orchestrator, AGENTS.md §4): pending — appended here with the real
AppKit pixel statistics, `WindowTitleBarVisual.native.test.tsx` result, the
three older native files re-run, and the independent review closeout.


## 7. Review closeout and final verification evidence

- **Independent reviewer (`magpie` `auto/kimi-k3.2-flash`, `thinking: high`, read-only)**:
  - Round 1 (`/tmp/np-review-reports/issue-91-review-r1.md`, HEAD `355e0986737a0434b412c0be039748743e5960ae`): **`VERDICT: CLEAN`** — `0` Critical / `0` High / `0` Medium / **2 Low**, `12/12` files reviewed. Reviewer independently inspected `nsh-platform-macos` source (`chrome.rs`, `input.rs`) and compiled `.nsh/out/bundle.js` (`bindProp` on `style` closures), viewed native PNGs directly, ran scenario verifiers read-only and verified `ci-verify` mtime. (A prior turn ended on an empty provider completion after image reads; a single resume message completed the report cleanly.)
  - Low 1 (preview/system-titlebar hosts with `titleBar().height` fallback `28` mounted a drag band above `canvas-hit`): fixed by **explicit host prop `windowDragStripPt?: number`** (`PlaybackCanvasProps` → `AppShellProps` optional pass-through). `App.tsx` uses a single module constant `WINDOW_TITLE_BAR_PT = 28` for both `<Window titleBar={ style: "hidden", height: WINDOW_TITLE_BAR_PT }>` and `<AppShell windowDragStripPt={WINDOW_TITLE_BAR_PT}>`. Preview hosts such as `AppShellPreview` omit the prop (`0`), so no drag strip mounts and cell top-28 pt focus/right-click reach `canvas-hit` normally. Non-vacuous pure-headless assertions added in `CanvasDropPreview.test.tsx` (strip absent on system-titlebar preview both empty and with a cell; production `App.test.tsx` still asserts strip height `20..30` on `App.tsx`). During fix, pure-headless `App.test.tsx` immediately showed `titleBar().height` is `0` on the headless host, which is why an explicit host prop (not ambient `titleBar().height` alone) is the exact discriminator. Production hidden-bar geometry (`28` pt strips on native and headless `App.tsx`) is unchanged from the r1-verified layout.
  - Low 2 (`WindowTitleBarVisual` budget comment miscounted direct `revealTopControls` calls): comment fixed — inner `untilLocal`/`untilSummary` budget sum `141_500` ms (`openFourClips` ×3, `topBar` ×5, `openHub` ×2, `closeHub` ×2, `appearance` ×2) plus fixed `5_160` ms (`3×600` parkPointer + `2×1_500` settleFrames + `4×40` direct reveals + `200` finally settle) = **`146_660` ms `< 240_000` ms**; executable code byte-identical to `355e098`.
  - Focused Round 2 result recorded in PR body.

- **Orchestrator native non-headless visual runs** (`nsh test --target macos <single explicit file>`, no `--headless`/`--foreground`, `playbackSilent: true` (`ao=null`), all 8 safe `ShellLaunchOverrides` with unique `/tmp` `dataDir`, `pressClose()` + `dispose()` in `finally`):
  - `WindowTitleBarVisual.native.test.tsx`: **`1/1` passed** both before the L1 comment/wiring commit (`1m 57.6s` body — `57.6 s` body, log `/tmp/np-i91-native-titlebar-1.log`) and **after the L1 prop wiring** on final production code (**`1/1` passed**, body `57.7 s`, `0` warnings, porcelain clean, 0 leftover `nsh-app-player-core-macos-host` processes; log `/tmp/np-i91-native-titlebar-2.log`).
  - Regression native files: `PlayerPolishVisual.native.test.tsx` `1/1` (`0` warns), `GridPlayerUxVisual.native.test.tsx` `1/1` (`0` warns), `CanvasFileDropVisual.native.test.tsx` `1/1` (`0` warns), `AppShellVisual.native.test.tsx` `3/3` (1 NSH platform notice line `warn screenshot drawn in process...` on the auxiliary non-App `IntakePreview` window; all tests pass, never in pure-headless CI). Results in `/tmp/np-i91-native-rest-results.json`. All runs report clean porcelain and zero leftover NativePlayer test hosts (one unrelated user process `nsh-app-folio-native` under `MyWiki` was observed in process list and left untouched).

- **Pixel statistics on committed curated PNGs** (`1200×750`, `sips -Z 1200`, decoded with pure-stdlib PNG reader — script `/tmp/np-i91-pixel-check.py`, stats `/tmp/np-i91-curated-pixels-final.json`):

  **Top 3 pixel rows** of every screenshot (the exact window top edge `y = 0..2 px`, where the old white system title bar rendered neutral white across 100% of columns). To distinguish saturated video color bars (red/cyan reach luma > 0.2 but have low `min(R,G,B)`) from a neutral white/grey bar, we measure **neutral-white pixels** (`min(R,G,B) > 200`):

| File | Top 3 rows neutral-white fraction (`min(R,G,B) > 200`) | Top 3 rows max `min(R,G,B)` | Meaning |
|---|---|---|---|
| `titlebar-4-videos-light.png` | `0.0` | `66` | video frame pixels reach `y = 0` directly; zero white/grey title-bar pixels |
| `titlebar-empty-light.png` | `0.0` | `25` | pure dark `video-bg` across the whole top edge |
| `titlebar-hover-bar-dark.png` | `0.0` | `118` | video frame pixels reach `y = 0` directly; zero white/grey title-bar pixels |
| `titlebar-hover-bar-light.png` | `0.0` | `66` | video frame pixels reach `y = 0` directly; zero white/grey title-bar pixels |

  `titlebar-empty-light.png` also has `0.0` bright fraction and max RGB `[7, 7, 7]` over the full top band (`y` `0.4%..3.1%` of height, `x` `12%..88%` — completely clear of traffic lights and title pills). Traffic lights sit over the dark `video-bg` at top-left; in off-key automated test-host windows macOS draws inactive traffic lights grey per AppKit HIG (in key/focused frames their colored pixels appear: ~1,160 chromatic pixels in raw 2x captures), while `clip-1` title pill starts past `titleBar().left` and never overlaps traffic lights or Mute/Close (asserted natively).

- **Curated PNG hashes** (all in `docs/screenshots/window-titlebar/`, `0` historical screenshot files touched):

| File | Size | SHA-256 |
|---|---|---|
| `titlebar-4-videos-light.png` | `1200×750` (296674 B) | `0182728ae7ded8f665338cac20d6e21590e91abd951eb5fc3acc02a366fa612b` |
| `titlebar-empty-light.png` | `1200×750` (49670 B) | `e7470a32b10627753a5b08e060c7a79200cbe9fdee9d492155be79b65c5582b5` |
| `titlebar-hover-bar-dark.png` | `1200×750` (295898 B) | `cb6f4e3df2fa427689e0d51d49de9a3acea17bcd7be69d4c7eaf93b7067f2b1d` |
| `titlebar-hover-bar-light.png` | `1200×750` (298750 B) | `5edb5fe30bcc7af1755faa6863205c39670a3d9483d3cf7e037b0e80bbb0803f` |

- **Final golden verification (after all non-`.md` files and 4 PNGs committed, on exact final non-`.md` tree)**:
  - Unmodified `./scripts/ci-verify.sh` (`/tmp/np-i91-final-ci-verify.log`): **exit `0`**, **`OK: no warnings, all checks and tests passed`**, wall `210.1 s`; `nsh test` **`2918 tests: 2918 passed, 0 failed`** (`1m 53s`); Cargo across **`77` result blocks: `1856` passed / `0` failed**; **`0` warnings**. Log mtime margin over **every** non-`.md` file in the final pure diff (including the committed PNGs): **`+214.5 s`** (re-verified after `.md`-only closeout commit).
  - `DESIGN.md` remains **append-only** (`0` deleted lines); all scenario verifiers touched (`window-titlebar.md`, `player-polish.md`, `canvas-topbar-drop-flash.md`) run read-only via Python at final HEAD exit `0` with `missing: none`, `problems: none`.
