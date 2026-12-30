# Scenario checklist — GridPlayer-style player-only window and Settings Hub (issue #83)

Every row is a user-visible behaviour and the test that proves it, by file and
exact name (all verified to exist by §6). TS tests run under pure headless
`nsh test`; the native evidence (§5) needs a real AppKit window and is captured
from `GridPlayerUxVisual.native.test.tsx` / `AppShellVisual.native.test.tsx` to
`/tmp`, then curated by the orchestrator into `docs/screenshots/gridplayer-ux/` —
never fabricated here.

Design and the two measured layout traps are recorded in
`docs/decisions/0032-gridplayer-canvas-and-settings-hub.md`.

## 1. The shipped window is the player

| # | Behaviour | Test |
|---|---|---|
| 1.1 | The window is the canvas plus one 44 pt transport strip: `playback-canvas` is ≥ 92% of the 900 pt height, starts at the top edge, and the strip starts exactly where the canvas ends (no overlap, no gap) | `App.test.tsx :: renders a player-only main window and keeps every option inside Settings` |
| 1.2 | No header card, no option toolbar, no intake card, no workspace scroll and no footer card ship: `shell-card`, `shell-workspace-scroll`, `intake-panel`, `shell-move-to-trash`, `theme-toggle`, `switch-mute`, `slider-volume`, `core-version`, `scheme-label` and the eleven probe ids are all absent before the Hub opens | `App.test.tsx :: renders a player-only main window and keeps every option inside Settings`; `App.test.tsx :: production window shows one clean human status line and no developer probes` |
| 1.3 | The strip carries only the three ways to open media and the gear, each an icon-only button with a required `accessibilityLabel` and a `tooltip` | `App.test.tsx :: renders a player-only main window and keeps every option inside Settings`; `src/features/shell/AppShell.test.tsx :: the theme toggle and toolbar draw ui/Icon glyphs while icon-only cell bars still take presses` |
| 1.4 | The status line is one small `Text` inside the strip, and intake outcomes still reach it as one human sentence (`Open files: cancelled (no plan)`, `Open folder: …`) | `App.test.tsx :: root shell intake buttons stay in-process under host launch overrides and never open real panels or browsers`; `src/features/shell/AppShell.test.tsx :: shell intake toolbar buttons call injected intake ports and summarize plans` |
| 1.5 | The empty canvas is GridPlayer's `EmptyCell`: a dashed frame, a large circular `+` (`canvas-open-files`) and the two secondary actions, with no card | `src/features/shell/AppShell.test.tsx :: the canvas opens an intake plan's file into a cell, pauses it and closes it`; `src/features/shell/AppShell.test.tsx :: the Hub's Library page exposes Open Playlist and the stage's own buttons drive the same ports` |
| 1.6 | The per-cell overlay transport bars are unchanged in behaviour and placement: the same `overlay-*` / `icon-overlay-*` ids, labels, seek slider, active border and pointer zones | `src/features/shell/AppShell.test.tsx :: the canvas lays a folder's placements out as two cells with real rectangles`; `src/features/shell/AppShell.test.tsx :: per-cell icon buttons update their label and glyph binding after play-pause and mute presses` |
| 1.7 | The canvas summary pill keeps `playback-canvas-summary` and `shell-close-all`, and closing them still empties the stage | `src/features/shell/AppShell.test.tsx :: the canvas opens an intake plan's file into a cell, pauses it and closes it`; `src/features/shell/AppShell.test.tsx :: closing the window with cells open leaves a fresh mount with an empty canvas` |
| 1.8 | A closed dialog is not mounted at all, and dialogs sit in a zero-sized region, so the canvas keeps the window's height with eleven dialogs in the tree | `App.test.tsx :: renders a player-only main window and keeps every option inside Settings`; `src/ui/gallery.test.tsx :: button variant and icon tone restyle after mount (reactive props)` |

## 2. The Settings Hub

| # | Behaviour | Test |
|---|---|---|
| 2.1 | The gear opens the Hub: a wide (≥ 800 pt inside) paged dialog with a `Search settings` field, eleven `settings-nav-<page>` rows each with its `icon-settings-nav-<page>`, a page icon + title + subtitle, one scrolled page and one `Done` | `src/features/shell/SettingsHub.test.tsx :: the Hub renders the paged-dialog shape: searchable index, one current page, one Done`; `App.test.tsx :: renders a player-only main window and keeps every option inside Settings` |
| 2.2 | Only the active page's body is mounted: no `testID` and no visible label is duplicated (the Audio page's `label:Volume` is unique because the playback section is not mounted beside it) | `src/features/shell/SettingsHub.test.tsx :: only the active page's body is mounted, so no label or testID is duplicated` |
| 2.3 | The index search filters by page title and by curated keywords (`gesture` → Mouse & Gestures, `checkup` → Diagnostics & Import), keeps a visible page selected, and clearing it restores the full index without changing the page | `src/features/shell/SettingsHub.test.tsx :: the index search filters pages by title and keyword and keeps a visible page selected` |
| 2.4 | General carries the appearance row: `scheme-label` + the `theme-toggle` icon button flip `Appearance: Light ↔ Dark`, plus the shared general section and the About card (`core-version`, `shell-version-line`) | `App.test.tsx :: the theme toggle in Settings changes the displayed scheme`; `App.stubs.test.tsx :: stand-ins replace player-core exports (headless)` |
| 2.5 | Audio carries the master mute switch and volume slider with the shipped copy, values and handlers | `App.test.tsx :: the mute switch on the Audio page flips its state`; `App.test.tsx :: the volume slider on the Audio page drags to a new value` |
| 2.6 | Decoding carries the decode-mode policy and the media-keys switch on one page (the old dialog's grouping), and the canvas opens sources with that policy | `src/features/shell/AppShell.test.tsx :: Decoding & Playback section switches hwdec to Software with extra-frames=0 and toggles Now Playing memory session` |
| 2.7 | Library carries intake, the bookmark quick action, both bookmark dialogs and the Trash action (disabled without a deletable cell, enabled with one) | `src/features/shell/AppShell.test.tsx :: Bookmarks and Bookmark Library share one BookmarkController with working Add, Delete, Undo and safe Export`; `src/features/shell/AppShell.test.tsx :: integrated shell mounts clean with dialogs closed, decode pool cap set and zero startup fetches` |
| 2.8 | Grid, Shortcuts, System, Language carry the shipped sub-dialog entries (Grid Templates, Keymap Editor, Checkup, Legacy Import, Credits, i18n + update centre), and each one closes the Hub first so only one modal is on screen | `src/features/shell/SettingsHub.test.tsx :: each page's action button opens the shipped sub-dialog after the Hub closes`; `src/features/shell/AppShell.test.tsx :: Grid Template Manager applies a built-in preset through the real Rust planner`; `src/features/shell/AppShell.test.tsx :: Keymap Editor filters real rows by search and unbinds store cleanly on unmount` |
| 2.9 | Language & Updates lives inline on the Language page: the manual check still makes exactly one fetch and offers `0.2.0` | `src/features/shell/AppShell.test.tsx :: Language & Updates runs a manual update check against fake fetcher and never auto-fetches at startup` |
| 2.10 | Credits and the GridPlayer import still open from the System page and never reach a browser | `src/features/shell/AppShell.test.tsx :: Credits dialog opens Crowdin link through injected OpenUrlPort and never opens a browser`; `src/features/shell/AppShell.test.tsx :: Legacy Import manual open presents review dialog over memory port and closes cleanly` |
| 2.10b | One entrance to the Hub: the gear, the menu's `Settings…` (`⌘,`) and any settings action all open it on General with a cleared search, never the page or query of the last visit | `src/features/shell/SettingsHub.test.tsx :: the Hub always opens on General with a cleared search, never a stale page` |
| 2.10c | A page action that jumps to a sub-dialog flushes pending debounced writes first, the same commit the Hub's own close path performs | `src/features/shell/SettingsHub.test.tsx :: each page's action button opens the shipped sub-dialog after the Hub closes` |
| 2.11 | Closing the window with the Hub open or closed releases the store handles and leaves no dialog behind | `src/features/shell/AppShell.test.tsx :: Window close runs shell cleanup so a fresh mount starts with zero leftover state`; `src/features/shell/handleLifecycle.headless.test.tsx :: root App shell releases every real SettingsStore and MediaSession handle on window close` |
| 2.12 | The five shared settings sections are the same component in both surfaces: `SettingsDialog`'s tree, labels and behaviour are unchanged (its suite passes unmodified) | `src/features/settings/SettingsDialog.test.tsx :: every section's controls are reachable by label`; `src/features/settings/SettingsDialog.test.tsx :: Escape closes the dialog without writing` |
| 2.13 | Reduced motion keeps every flow working (the Hub opens, the theme flips, mute flips, the Hub closes) | `App.test.tsx :: the shell works with reduced motion` |
| 2.14 | The test host's probe overlay is out of the flex flow and never intercepts a press: all nine probe lines plus `shell-active-cell` and `playback-engine-status` stay readable while `shell-card` and `shell-workspace-scroll` are gone | `src/features/shell/AppShell.test.tsx :: preview host opts into the diagnostics footer, keeps all nine probe lines and scrolls its workspace` |

## 3. Icons for the new pages

| # | Behaviour | Test |
|---|---|---|
| 3.1 | `sliders-horizontal`, `globe` and `mouse-pointer` join the Lucide family additively (`IconName` + map), and every page still draws its glyph | `src/features/shell/SettingsHub.test.tsx :: the Hub renders the paged-dialog shape: searchable index, one current page, one Done`; `src/features/shell/AppShell.test.tsx :: the theme toggle and toolbar draw ui/Icon glyphs while icon-only cell bars still take presses` |
| 3.2 | No raw colour enters `.tsx`: the new SVG masks use `#000` only, and rendered colour comes from `ui/Icon`'s `tintColor` | `src/ui/gallery.test.tsx :: button variant and icon tone restyle after mount (reactive props)` |

## 4. Window provenance (what must NOT change)

| # | Behaviour | Test |
|---|---|---|
| 4.1 | The menu action set and its labels are unchanged (`shellMenus.ts` and its suite diff-free); the two items whose content moved open the Hub on their page | `src/features/shell/shellMenus.test.ts :: feature entrances appear in their documented menus with no duplicate labels and dispatch once` |
| 4.2 | The Rust core, the manifests, the lockfiles, `ext/**` and CI are untouched (zero diff vs `origin/main`) | `ext/player-core/tests/render_transport.rs :: a_canvas_source_loads_reports_its_status_and_renders_frames` |
| 4.3 | The intake panel and its preview host are unchanged by the move (its own card, buttons and labels) | `src/features/intake/Intake.test.tsx :: the panel starts idle and returns to it when cleared` |

## 5. Native non-headless evidence (orchestrator capture)

| # | Behaviour | Test |
|---|---|---|
| 5.1 | On a target, the empty window is the dashed `EmptyCell` with the big `+` and the slim strip in light, and the Hub's General and Library pages render over it (index, search, cards, intake) | `src/features/shell/GridPlayerUxVisual.native.test.tsx :: production window is the player only and the Settings Hub holds every option` |
| 5.2 | On a target with four silent clips: the canvas keeps ≥ 92% of the window height with the 44 pt strip under it, the status line sits inside the strip, the theme flips from the Hub's General page, and closing the Hub never restarts the four cells | `src/features/shell/GridPlayerUxVisual.native.test.tsx :: production window is the player only and the Settings Hub holds every option` |
| 5.3 | On a target, the empty canvas and the Hub render in both appearances, native Escape closes the Hub, and the transport strip still reports the real intake outcome | `src/features/shell/AppShellVisual.native.test.tsx :: production root shell is the player only, with the Settings Hub holding every option` |
| 5.4 | On a target, the transport strip's and the cell bars' icon-only controls still drive real playback, and the Hub's index draws one glyph per page | `src/features/shell/IconButtonsVisual.native.test.tsx :: production App.tsx renders icon-only controls over four playing videos and drives them` |
| 5.5 | On a target, four real clips open, pause and resume from the per-cell bars, and the theme is read/flipped inside the Hub | `src/features/shell/RootPlaybackVisual.native.test.tsx :: production App.tsx opens four local clips into live cells and plays, pauses and closes them silently` |
| 5.6 | On a target, the root window still renders native light and dark frames and the Hub closes by native Escape | `src/features/nativeCheck/NativeOsBehavior.native.test.tsx :: integrated root App.tsx renders native light and dark windows, closes the Settings Hub via native keyboard Escape, and closes cleanly` |

## 6. Embedded verifier

Every `path :: test-name` span above must name a file and a test that exist
(a `test("…")` in TS, `fn …()` in Rust). It also proves the structural contract
this issue is about: the required view/testID anchors are in the shell and the
Hub, the off-limits files have **zero** diff against `origin/main`, `DESIGN.md`
is append-only and `SettingsDialog.test.tsx` is untouched. No test count is
hardcoded here, so the numbers cannot drift from the suite.

```bash
python3 - <<'PY'
import pathlib, re, subprocess

ROOT = pathlib.Path(".")
prose = pathlib.Path("tests/scenarios/gridplayer-ux.md").read_text()
prose_above = prose.split("## 6. Embedded verifier")[0]

missing, checked = [], 0
for span in re.findall(r"`([^`]+)`", prose_above):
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

problems = []

# The window's structural anchors: the player column, the strip and the Hub.
shell = pathlib.Path("src/features/shell/AppShell.tsx").read_text()
hub = pathlib.Path("src/features/shell/SettingsHubDialog.tsx").read_text()
canvas = pathlib.Path("src/features/playback/PlaybackCanvas.tsx").read_text()
dialog = pathlib.Path("src/ui/Dialog.tsx").read_text()
app = pathlib.Path("App.tsx").read_text()
boxed = app + shell + hub + canvas + dialog
for anchor in [
    'testID="shell-main-column"',
    'testID="playback-canvas"',
    'testID="player-transport-bar"',
    'testID="shell-footer-status"',
    'testID="shell-open-settings"',
    'testID="shell-add-files"',
    'testID="shell-add-folder"',
    'testID="shell-open-playlist"',
    'testID="canvas-open-files"',
    'testID="canvas-open-folder"',
    'testID="canvas-open-playlist"',
]:
    if anchor not in boxed:
        problems.append(f"missing anchor {anchor}")
for anchor in [
    'testID="settings-dialog"',
    'testID="settings-hub"',
    'testID="settings-page-title"',
    'testID="settings-page-subtitle"',
    '`settings-nav-${page().id}`',
    'label="Search settings"',
    'testID="theme-toggle"',
    'testID="switch-mute"',
    'testID="slider-volume"',
    'testID="shell-open-checkup"',
    'testID="shell-open-templates"',
    'testID="shell-open-shortcuts"',
    'testID="shell-add-bookmark"',
    'testID="shell-move-to-trash"',
    'testID="shell-open-legacy-import"',
    'testID="shell-open-credits"',
    '<IntakePanel />',
    'size="wide"',
]:
    if anchor not in hub:
        problems.append(f"missing hub anchor {anchor}")
if "size?: \"default\" | \"wide\"" not in dialog:
    problems.append("ui Dialog has no size prop")
if "<If when={props.open}>" not in dialog:
    problems.append("ui Dialog does not unmount a closed dialog")
if "bg-video-bg" not in app:
    problems.append("root window wrapper is not bg-video-bg")
# The old option surfaces must be gone from the shipped window.
for gone in [
    'testID="shell-card"',
    'testID="shell-workspace-scroll"',
    '<IntakePanel />',
    'testID="switch-mute"',
    'testID="slider-volume"',
    'testID="shell-open-checkup"',
    'testID="shell-open-templates"',
    'testID="shell-open-shortcuts"',
    'testID="shell-add-bookmark"',
    'testID="shell-move-to-trash"',
]:
    if gone in shell:
        problems.append(f"still in the shipped window: {gone}")

# The hard boundary: these paths must have zero diff against origin/main.
off_limits = [
    "nsh.json", "nsh.lock", "Cargo.toml", "Cargo.lock", "ext", ".github",
    "AGENTS.md", "docs/SPEC.md", "src/ui/Button.tsx", "src/ui/Select.tsx",
    "src/ui/Switch.tsx", "src/ui/Slider.tsx", "src/ui/Field.tsx", "src/runtime",
    "src/features/overlay", "src/features/settings/SettingsDialog.test.tsx",
    "src/features/settings/SettingsPreview.tsx", "src/features/shell/shellMenus.ts",
    "src/features/shell/shellMenus.test.ts", "docs/screenshots",
]
diff = subprocess.run(
    ["git", "diff", "--name-only", "origin/main", "--", *off_limits],
    capture_output=True, text=True, check=True,
).stdout.strip()
if diff:
    problems.append(f"off-limits files changed: {diff.split()}")

# DESIGN.md stays append-only, and the settings dialog's suite is untouched.
numstat = subprocess.run(
    ["git", "diff", "--numstat", "origin/main", "--", "DESIGN.md"],
    capture_output=True, text=True, check=True,
).stdout.split()
if len(numstat) >= 2 and numstat[1] != "0":
    problems.append(f"DESIGN.md deleted {numstat[1]} lines (must be append-only)")

# The new icons are the official Lucide masks, and registered once.
icon = pathlib.Path("src/ui/Icon.tsx").read_text()
for name, key in [("sliders-horizontal", '"sliders-horizontal": slidersHorizontal'), ("globe", "globe,"), ("mouse-pointer", '"mouse-pointer": mousePointer')]:
    if not pathlib.Path(f"src/assets/icons/{name}.svg").exists():
        problems.append(f"missing src/assets/icons/{name}.svg")
    else:
        svg = pathlib.Path(f"src/assets/icons/{name}.svg").read_text()
        if 'stroke="#000"' not in svg or "ISC License" not in svg:
            problems.append(f"src/assets/icons/{name}.svg is not a Lucide tint mask")
    if key not in icon:
        problems.append(f"Icon.tsx has no {name} entry")

# Any curated PNG that already exists must be a real PNG no wider than 1200 px.
committed = pathlib.Path("docs/screenshots/gridplayer-ux")
for image in sorted(committed.glob("*.png")) if committed.is_dir() else []:
    data = image.read_bytes()[:24]
    ok = data[:8] == b"\x89PNG\r\n\x1a\n"
    width = int.from_bytes(data[16:20], "big") if ok else 0
    height = int.from_bytes(data[20:24], "big") if ok else 0
    if not ok or width > 1200:
        problems.append(f"{image} {width}x{height} invalid or >1200 px wide")

print("checked:", checked, "missing:", missing or "none")
print("problems:", problems or "none")
raise SystemExit(1 if (missing or problems) else 0)
PY
```

## 7. Recorded verification results

Final local run on the polished branch (logs named in the report): pure headless
`nsh check` and `nsh build` exit `0` with **0** warnings; every tracked TS test
file passes per-file in pure headless (**113** files, **1026** tests, **0**
failed, **0** warnings counted with the strict `^(warn |warning(:| in ))` line
rule); `cargo check --locked` is clean; and this verifier exits `0` with
**`missing: none`** / **`problems: none`**.

Capture hygiene: every native PNG is taken after the pointer is parked on a
tooltip-free spot (the Hub's page subtitle for Settings pages, the transport
strip's status line for the canvas, a cell's hit layer for a grid capture) and
the host's tooltip delay has lapsed, so no hint bubble from a button pressed just
before the capture (the theme toggle, `Done`, a bar icon) can appear in the
image.
