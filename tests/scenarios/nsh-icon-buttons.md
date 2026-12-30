# Scenario checklist — icon buttons from the NSH Lucide family (issue #81)

Every row is a user-visible behaviour and the test that proves it, by file and
exact name (all verified to exist by the embedded verifier below). TS tests run
under pure headless `nsh test`; appearance evidence (§4) needs a native window
and is captured by the orchestrator from
`IconButtonsVisual.native.test.tsx`, never fabricated here.

The icon set is the official Lucide outline vectors (`nsh-icon-lucide` 0.2.6,
Lucide 1.43.0, ISC License) drawn through the one `src/ui/Icon` tint pipeline
(ADR `docs/decisions/0031-nsh-icon-buttons.md`).

## 1. Per-cell icon bars (over a live video)

| # | Behaviour | Test |
|---|---|---|
| 1.1 | A cell's Play/Pause control is a `size-6` icon-only button drawing `play`/`pause`, keeping `overlay-play-pause-<cell>` and its `accessibilityLabel`, and its press still pauses the engine | `src/features/shell/AppShell.test.tsx :: the theme toggle and toolbar draw ui/Icon glyphs while icon-only cell bars still take presses`; `src/features/shell/AppShell.test.tsx :: the canvas opens an intake plan's file into a cell, pauses it and closes it` |
| 1.2 | A cell's Mute control draws `volume-2` (and `volume-x` once muted) as an icon-only button | `src/features/shell/AppShell.test.tsx :: the theme toggle and toolbar draw ui/Icon glyphs while icon-only cell bars still take presses`; `src/features/playback/playbackController.test.ts :: a cell's overlay callbacks run the same commands the menus do` |
| 1.3 | A cell's Close control draws `close` as an icon-only button and its press closes exactly that cell | `src/features/shell/AppShell.test.tsx :: the theme toggle and toolbar draw ui/Icon glyphs while icon-only cell bars still take presses`; `src/features/shell/AppShell.test.tsx :: the canvas lays a folder's placements out as two cells with real rectangles` |
| 1.4 | A cell's Single Mode control draws `maximize` as an icon-only button; Single Mode still zooms that cell | `src/features/shell/AppShell.test.tsx :: the theme toggle and toolbar draw ui/Icon glyphs while icon-only cell bars still take presses`; `src/features/playback/playbackController.test.ts :: Single Mode zooms through the private layout and closing returns the bridge clean` |
| 1.5 | A list cell's Prev/Next controls draw `skip-back`/`skip-forward` and only exist when the cell's list has more than one entry | `src/features/playback/playbackController.test.ts :: a cell's list steps and wraps, keeping the cell's position`; `src/features/shell/AppShell.test.tsx :: the canvas opens an intake plan's file into a cell, pauses it and closes it` |
| 1.6 | The bars keep their `pointerEvents: "auto"` pills at `zIndex: 50`, so icon buttons receive presses with no click-through to the cell hit layer | `src/features/shell/AppShell.test.tsx :: the theme toggle and toolbar draw ui/Icon glyphs while icon-only cell bars still take presses`; `src/features/shell/AppShell.test.tsx :: the canvas lays a folder's placements out as two cells with real rectangles` |
| 1.7 | The summary pill's `Close All` gains a leading `circle-x` icon and keeps its `Close All` text and `shell-close-all` selector | `src/features/shell/AppShell.test.tsx :: the canvas opens an intake plan's file into a cell, pauses it and closes it` |
| 1.8 | A cell's icon-only button label follows the cell (`Pause → Play → Pause`): the same `cellNow()?.paused` expression that picks the glyph is read back off the accessibility tree, so a stale binding cannot hide behind the engine-status line | `src/features/shell/AppShell.test.tsx :: per-cell icon buttons update their label and glyph binding after play-pause and mute presses`; `src/features/shell/IconButtonsVisual.native.test.tsx :: production App.tsx renders icon-only controls over four playing videos and drives them` |

## 2. Shell header and toolbar

| # | Behaviour | Test |
|---|---|---|
| 2.1 | The theme toggle is one icon-only button (`sun` in light, `moon` in dark) and still flips the scheme, with `Appearance: Light|Dark` beside it | `src/features/shell/AppShell.test.tsx :: the theme toggle and toolbar draw ui/Icon glyphs while icon-only cell bars still take presses`; `App.test.tsx :: the theme toggle in Settings changes the displayed scheme` |
| 2.2 | Five utility toolbar controls are icon-only (`settings`, `activity`, `bookmark`, `layout-grid`, `keyboard`) keeping their `testID`s, `accessibilityLabel`s and handlers | `src/features/shell/AppShell.test.tsx :: the theme toggle and toolbar draw ui/Icon glyphs while icon-only cell bars still take presses`; `src/features/shell/AppShell.test.tsx :: Settings and Checkup dialogs mount and run Checkup entirely against fakes` |
| 2.3 | The icon-only toolbar still opens Grid Templates, Keyboard Shortcuts, Bookmarks and Checkup through the same ports | `src/features/shell/AppShell.test.tsx :: Grid Template Manager applies a built-in preset through the real Rust planner`; `src/features/shell/AppShell.test.tsx :: Keymap Editor filters real rows by search and unbinds store cleanly on unmount`; `src/features/shell/AppShell.test.tsx :: Bookmarks and Bookmark Library share one BookmarkController with working Add, Delete, Undo and safe Export` |
| 2.4 | The three primary actions keep their visible words and gain a leading icon (`plus`, `folder-open`, `list-video`) | `src/features/shell/AppShell.test.tsx :: shell intake toolbar buttons call injected intake ports and summarize plans`; `src/features/shell/AppShell.test.tsx :: the Hub's Library page exposes Open Playlist and the stage's own buttons drive the same ports` |
| 2.5 | Untouched text controls keep working (Bookmarks, Legacy Import, Language & Updates, Decoding & Playback, Credits) | `src/features/shell/AppShell.test.tsx :: Legacy Import manual open presents review dialog over memory port and closes cleanly`; `src/features/shell/AppShell.test.tsx :: Language & Updates runs a manual update check against fake fetcher and never auto-fetches at startup` |

## 3. The `ui` icon pipeline and accessibility

| # | Behaviour | Test |
|---|---|---|
| 3.1 | `IconName` is `keyof` the icon map, so a misspelt icon name is a type error (`nsh check`), and the `sun`/`moon`/`chevron-down` keys still work | `src/ui/gallery.test.tsx :: button variant and icon tone restyle after mount (reactive props)` |
| 3.2 | An `Icon` recolors from a semantic `tone` binding through `tintColor`, never a raw hex in `.tsx` | `src/ui/gallery.test.tsx :: button variant and icon tone restyle after mount (reactive props)` |
| 3.3 | Every icon-only button carries a required `accessibilityLabel` (`size: "icon"` enforces it in the type) and a `tooltip` hint | `src/features/shell/AppShell.test.tsx :: the theme toggle and toolbar draw ui/Icon glyphs while icon-only cell bars still take presses` |
| 3.4 | The stage's own empty-state buttons and the dialogs are unchanged by the icon pass | `src/features/shell/AppShell.test.tsx :: closing the window with cells open leaves a fresh mount with an empty canvas`; `src/features/shell/handleLifecycle.headless.test.tsx :: root App shell releases every real SettingsStore and MediaSession handle on window close` |
| 3.5 | The shell still mounts clean over the production `App.tsx` with the icon toolbar and no developer probes | `App.test.tsx :: production window shows one clean human status line and no developer probes`; `App.stubs.test.tsx :: stand-ins replace player-core exports (headless)` |

## 4. Native non-headless visual evidence (orchestrator capture)

| # | Behaviour | Test |
|---|---|---|
| 4.1 | On a target, four silent clips play under the icon toolbar and the per-cell icon bars, in light and dark, with two cells paused by their icons (their labels reading `Play` while `c2` reads `Pause`) and a cell closed by its Close icon | `src/features/shell/IconButtonsVisual.native.test.tsx :: production App.tsx renders icon-only controls over four playing videos and drives them` |
| 4.2 | The same shell's overlay controls still pause/resume/close through real presses (unchanged baseline) | `src/features/shell/RootPlaybackVisual.native.test.tsx :: production App.tsx opens four local clips into live cells and plays, pauses and closes them silently` |

Capture command (orchestrator, §4 visual-acceptance carve-out):

```bash
mkdir -p /tmp/np-i81-visual-evidence
nsh test --target macos src/features/shell/IconButtonsVisual.native.test.tsx
mkdir -p docs/screenshots/nsh-icon-buttons
for f in icon-canvas-light.png icon-paused-icons.png icon-canvas-dark.png; do
  sips -Z 1200 "/tmp/np-i81-visual-evidence/$f" --out "docs/screenshots/nsh-icon-buttons/$f"
done
```

## 5. Embedded verifier

Every `path :: test-name` span above must exist (a `test("…")` in TS, `fn …()`
in Rust), and the three curated native PNGs committed by the orchestrator under
`docs/screenshots/nsh-icon-buttons/` must be real images at most 1200 px per side
(exactly 3 files, failing with non-zero exit otherwise).

```bash
python3 - <<'PY'
import pathlib, re

prose = pathlib.Path("tests/scenarios/nsh-icon-buttons.md").read_text()
prose = prose.split("## 5. Embedded verifier")[0]
missing, checked = [], 0
for span in re.findall(r"`([^`]+)`", prose):
    if " :: " not in span:
        continue
    path, name = (part.strip() for part in span.split(" :: ", 1))
    if "/" not in path:
        continue  # the prose's own `path :: name` placeholder
    if not pathlib.Path(path).exists():
        missing.append(f"no file {path}")
        continue
    text = pathlib.Path(path).read_text()
    checked += 1
    found = (
        re.search(r"^\s*fn " + re.escape(name) + r"\(", text, re.M)
        if path.endswith(".rs")
        else f'test("{name}"' in text
    )
    if not found:
        missing.append(span)
print("checked:", checked, "missing:", missing or "none")

# The three curated PNGs, once the orchestrator captured them.
committed = pathlib.Path("docs/screenshots/nsh-icon-buttons")
images = sorted(committed.glob("*.png")) if committed.is_dir() else []
problems = []
for image in images:
    data = image.read_bytes()[:24]
    ok = data[:8] == b"\x89PNG\r\n\x1a\n"
    width = int.from_bytes(data[16:20], "big") if ok else 0
    height = int.from_bytes(data[20:24], "big") if ok else 0
    if not ok or width > 1200 or height > 1200:
        problems.append(f"{image} {width}x{height} invalid or >1200")
    else:
        print(f"png: {image} {width}x{height} ok")
if len(images) != 3:
    problems.append(f"expected exactly 3 curated PNGs, found {len(images)}")
print("problems:", problems or "none")
raise SystemExit(1 if (missing or problems) else 0)
PY
```

## 6. Recorded verification results

- Non-headless native run (`/tmp/np-i81-native-visual-2.log`): `1 tests: 1 passed` (`1 test: 1 passed, 0 failed`), 0 warnings, 0 leftover processes/windows; all 3 PNGs committed under `docs/screenshots/nsh-icon-buttons/` (`1200×742` each).
- Pure headless local suite: `nsh check` 0 warnings, `nsh build` 0 warnings, and all 111 TS test files **`1020` tests passed / `0` failed / `0` warnings** (`/tmp/np-i81-all-ts-tests.log`). Full Cargo suites (`--no-fail-fast -- --test-threads=1`, 77 suites / 1,856 tests executed per run) passed **`1855/1856`** with the sole failure being unchanged `0`-diff `loop_seek_real` `time-ahead` (`4` runs logged in `/tmp/np-i81-cargo-full-1..4.log`), and that single test passed **`1 passed; 0 failed`** on isolated exact rerun (`/tmp/np-i81-loop-iso-final-5.log`) — full transparency in ADR `0031` §9, while GitHub `macos-15` `check` runs unmodified `ci-verify.sh` green as the merge gate.

Last verified locally (after the 3 curated PNGs were committed): **`checked: 32 missing: none`**, **`problems: none`**, all 3 committed PNGs verified present at `1200×742` (≤1200 px per side).
