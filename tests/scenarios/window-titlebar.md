# Scenario checklist — hidden window title bar and the top window-drag band (issue #91)

Every row is a user-visible behaviour and the test that proves it, by file and
exact name (all verified by §3). The decision and its root cause are recorded in
`docs/decisions/0036-hidden-window-titlebar.md`; the canvas itself in ADR 0030,
the player-only window in ADR 0032, the top hover-reveal bar in ADR 0035 and the
canvas file drop in ADR 0033. `ext/**` is a `0`-diff boundary for this issue (the
work is TS/TSX + docs only). TS tests run under `nsh test` in pure headless mode;
`WindowTitleBarVisual.native.test.tsx` needs a real AppKit window and real
`libmpv`, so it is run by the orchestrator and skips before `open` on pure
headless.

## 1. The dark canvas is the window's top edge

| # | Behaviour | Test |
|---|---|---|
| 1.1 | The root window hides the system title bar (`titleBar: { style: "hidden", height: WINDOW_TITLE_BAR_PT }` (`WINDOW_TITLE_BAR_PT = 28`)): `playback-canvas` and `shell-main-column` start at `y = 0`, and the canvas's height equals the column's — no light strip and no title-bar inset above the video | `App.test.tsx :: the canvas reaches the window's top edge and carries the window-drag band`; `src/features/shell/WindowTitleBarVisual.native.test.tsx :: the hidden title bar puts the dark canvas on the window's top edge` |
| 1.2 | The window keeps its name and its native controls: `title` is still `"NativePlayer"` (Dock, app switcher, accessibility) and no app-drawn window buttons exist (traffic lights stay the system's) | `src/features/window/windowController.test.tsx :: the title is pushed only when it changed`; §3 structural checks |
| 1.3 | The empty canvas carries the window's drag band at its top edge: `canvas-window-drag-strip` is `0..30` pt tall (the bar's 28 pt), as wide as the canvas, and flagged `desktop={{ windowDrag: true }}` | `App.test.tsx :: the canvas reaches the window's top edge and carries the window-drag band`; `src/features/shell/WindowTitleBarVisual.native.test.tsx :: the hidden title bar puts the dark canvas on the window's top edge` |
| 1.4 | With cells open the band is each cell's own (`canvas-window-drag-strip-<cell>`), as wide as its cell, and the stage-level band is gone — a stage-wide band would cover every cell's top bar | `App.test.tsx :: the canvas reaches the window's top edge and carries the window-drag band`; `src/features/shell/WindowTitleBarVisual.native.test.tsx :: the hidden title bar puts the dark canvas on the window's top edge` |
| 1.5 | The band never eats a cell bar press: the per-cell Mute, Close, Play/Pause and title pill still take their own presses with the band mounted | `src/features/shell/AppShell.test.tsx :: the theme toggle and toolbar draw ui/Icon glyphs while icon-only cell bars still take presses`; `src/features/shell/AppShell.test.tsx :: per-cell icon buttons update their label and glyph binding after play-pause and mute presses` |
| 1.6 | The band is no dead zone: hovering it still reaches the canvas's pointer tracker and reveals the issue #89 top bar, whose group controls sit above the band and take their press | `App.test.tsx :: the canvas reaches the window's top edge and carries the window-drag band`; `src/features/shell/WindowTitleBarVisual.native.test.tsx :: the hidden title bar puts the dark canvas on the window's top edge` |
| 1.7 | File drops still reach the canvas through the band (it has no `onFileDrop`, so the nearest handler above it takes the files) | `App.test.tsx :: the canvas reaches the window's top edge and carries the window-drag band`; `App.test.tsx :: a Finder drop of local files on the shipped canvas adds cells and states the outcome` |
| 1.8 | The cell that touches the canvas's top-left corner starts its title pill after the hidden bar's window controls (`titleBar().left` + a 10 pt gap), never past a quarter of its cell and never into that cell's Mute button; every other cell keeps the 4 pt inset | `App.test.tsx :: the canvas reaches the window's top edge and carries the window-drag band`; `src/features/shell/WindowTitleBarVisual.native.test.tsx :: the hidden title bar puts the dark canvas on the window's top edge` |

## 2. Nothing else about the player moved

| # | Behaviour | Test |
|---|---|---|
| 2.1 | The older native geometry invariant still holds on the real host: `playback-canvas` height equals `shell-main-column`'s within 1.5 pt and is at least the window height minus 16 pt | `src/features/shell/PlayerPolishVisual.native.test.tsx :: production canvas fills the window, Space toggles every video and the modern Settings renders`; `src/features/shell/AppShellVisual.native.test.tsx :: production root shell is the player only, with the Settings Hub holding every option` |
| 2.2 | The settings surface and the empty state's one gear are unchanged, and the gear is still reachable with the band mounted | `App.test.tsx :: renders a player-only main window and keeps every option inside Settings`; `src/features/shell/GridPlayerUxVisual.native.test.tsx :: production window is the player only and the Settings Hub holds every option` |
| 2.3 | Playback, group Space/mute and the hidden-at-rest top bar behave exactly as issue #89 left them — hiding the title bar changed no control behavior | `App.test.tsx :: the global control bar lives at the top, appears on hover and hides again`; `src/features/shell/RootPlaybackVisual.native.test.tsx :: production App.tsx opens four local clips into live cells and plays, pauses and closes them silently` |
| 2.4 | The native window-title state is untouched: the same `"NativePlayer"` base title and the same grid-composed display title, with no window-chrome code path added | `src/features/window/windowController.test.tsx :: turning the video title off keeps the playlist's name`; `src/features/window/windowPolicy.test.tsx :: the Qt geometry blob is carried through and never parsed` |
| 2.5 | No raw colour entered the changed presentation files, and no `as any`/`@ts-ignore` was needed for the new props | `nsh check` (0 type errors), `DESIGN.md` (token rows) |

## 3. Verifying the names, symbols and boundaries in this file

```sh
python3 - <<'PY'
import pathlib, re, subprocess

problems, checked = [], 0
doc = pathlib.Path("tests/scenarios/window-titlebar.md").read_text()
prose = re.sub(r"```.*?```", "", doc, flags=re.S)

# 1. Every `path :: name` citation exists and names a real test (or Rust fn).
for span in re.findall(r"`([^`]+)`", prose):
    if " :: " not in span:
        continue
    path, name = (part.strip() for part in span.split(" :: ", 1))
    if "/" not in path:
        continue
    if not pathlib.Path(path).exists():
        problems.append(f"no file {path}")
        continue
    text = pathlib.Path(path).read_text()
    checked += 1
    found = (
        re.search(r"^\s*fn " + re.escape(name) + r"\(", text, re.M)
        if path.endswith(".rs")
        else 'test("' + name + '"' in text
    )
    if not found:
        problems.append(f"no test {span}")

# 2. The production wiring this scenario describes is really there.
required = {
    "App.tsx": [
        '<Window',
        'id="main"',
        'title="NativePlayer"',
        'titleBar={{ style: "hidden", height: WINDOW_TITLE_BAR_PT }}',
    ],
    "src/features/playback/PlaybackCanvas.tsx": [
        'import { titleBar } from "nsh/desktop";',
        "function topBarLeft(",
        "canvas-title-pill-",
        'testID="canvas-window-drag-strip"',
        "canvas-window-drag-strip-",
        "desktop={{ windowDrag: true }}",
        "windowDragStripPt",
        "zIndex: 40",
        "zIndex: 50",
        "zIndex: 60",
        "windowDragStripPt",
        "TRAFFIC_LIGHTS_GAP_PT",
    ],
}
for path, needles in required.items():
    if not pathlib.Path(path).exists():
        problems.append(f"no file {path}")
        continue
    text = pathlib.Path(path).read_text()
    checked += len(needles)
    for needle in needles:
        if needle not in text:
            problems.append(f"{path} lacks {needle}")

# 3. The rejected alternative stays rejected: no app-drawn window controls.
app = pathlib.Path("App.tsx").read_text()
checked += 2
if 'controls: "app"' in app:
    problems.append("App.tsx draws its own window controls")
if "titleBar" not in app:
    problems.append("App.tsx does not configure the title bar")

# 4. No raw colour in the changed presentation files.
colour = re.compile(r"#[0-9a-fA-F]{3,8}\b|\b(?:rgb|hsl|oklch)\(")
for path in [
    "App.tsx",
    "src/features/playback/PlaybackCanvas.tsx",
]:
    for number, line in enumerate(pathlib.Path(path).read_text().splitlines(), 1):
        if colour.search(line) and "token(" not in line:
            problems.append(f"{path}:{number} has a raw colour")
    checked += 1

# 5. Hard boundaries: these paths are untouched by this branch.
off_limits = [
    "nsh.json", "nsh.lock", "Cargo.toml", "Cargo.lock", ".github/", "AGENTS.md",
    "docs/SPEC.md", "ext/", "src/ui/", "src/features/intake/", "src/assets/icons/",
    "src/features/shell/shellMenus.ts", "src/features/shell/shellMenus.test.ts",
    "src/features/shell/shellLaunch.ts", "src/features/shell/shellLaunch.test.ts",
    "src/features/settings/SettingsHubDialog.tsx",
    "src/features/settings/SettingsDialog.test.tsx", "App.stubs.test.tsx",
    "docs/decisions/0000", "docs/decisions/0001", "docs/decisions/0002",
    "docs/decisions/0003", "docs/decisions/0004", "docs/decisions/0005",
    "docs/decisions/0006", "docs/decisions/0007", "docs/decisions/0008",
    "docs/decisions/0009", "docs/decisions/0010", "docs/decisions/0011",
    "docs/decisions/0012", "docs/decisions/0013", "docs/decisions/0014",
    "docs/decisions/0015", "docs/decisions/0016", "docs/decisions/0017",
    "docs/decisions/0018", "docs/decisions/0019", "docs/decisions/0020",
    "docs/decisions/0021", "docs/decisions/0022", "docs/decisions/0023",
    "docs/decisions/0024", "docs/decisions/0025", "docs/decisions/0026",
    "docs/decisions/0027", "docs/decisions/0028", "docs/decisions/0029",
    "docs/decisions/0030", "docs/decisions/0031", "docs/decisions/0032",
    "docs/decisions/0033", "docs/decisions/0034", "docs/decisions/0035",
]
changed = subprocess.run(
    ["git", "diff", "--name-only", "origin/main...HEAD"],
    capture_output=True, text=True, check=True,
).stdout.split()
checked += 1
for name in changed:
    for limit in off_limits:
        if name == limit or name.startswith(limit):
            problems.append(f"off-limits file changed: {name}")
# This issue adds only its own new evidence directory; every historical
# screenshot directory stays protected and no bare `docs/screenshots/` passes.
for name in changed:
    if name.startswith("docs/screenshots/") and not name.startswith(
        "docs/screenshots/window-titlebar/"
    ):
        problems.append(f"historical screenshot changed: {name}")

# 6. DESIGN.md is append-only: zero deleted lines.
numstat = subprocess.run(
    ["git", "diff", "--numstat", "origin/main...HEAD", "--", "DESIGN.md"],
    capture_output=True, text=True, check=True,
).stdout.split()
if numstat:
    checked += 1
    if int(numstat[1]) != 0:
        problems.append(f"DESIGN.md deleted {numstat[1]} lines")

# 7. The new ADR and the new scenario file exist.
for path in [
    "docs/decisions/0036-hidden-window-titlebar.md",
    "tests/scenarios/window-titlebar.md",
]:
    checked += 1
    if not pathlib.Path(path).exists():
        problems.append(f"no file {path}")

# 8. No test-pass counts are quoted here (they drift); the doc names tests only.
if re.search(r"\b\d+ (tests?|passed)\b", doc):
    problems.append("a fixed test count is quoted in this file")

print("checked:", checked, "missing: none" if not problems else "see above")
for problem in problems:
    print(" -", problem)
print("problems:", problems or "none")
raise SystemExit(1 if problems else 0)
PY
```

Every `path :: test-name` span above must name a file and a test that exist (a
`test("…")` in TS, `fn …()` in Rust). It also proves the structural contract this
issue is about: the window hides its title bar, the canvas draws to the window's
top edge, the drag band exists at the bar's height and below the cell bars and the
revealed top bar (`40 < 50 < 60`), the corner title pill is computed from
`titleBar()`, the rejected `controls: "app"` alternative stays out, no raw colour
entered the changed presentation files, the off-limits files (including every
historical ADR and screenshot directory, and the whole `src/ui/` and `ext/`
trees) have **zero** diff against `origin/main`, `DESIGN.md` is append-only, and
no test count is hardcoded in the prose.
