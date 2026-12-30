# Scenario checklist — top hover-reveal control bar and the dropped file's first frame (issue #89)

Every row is a user-visible behaviour and the test that proves it, by file and
exact name (all verified by §5). The canvas itself, its private grid layout and
the Rust engine are described by ADR 0030; the global Space/mute work by ADR
0034; the root causes and the decisions of this issue are recorded in
`docs/decisions/0035-canvas-topbar-and-drop-first-frame.md`. `ext/**` is a `0`-diff
boundary for this issue (the fix is TS/TSX only). TS tests run under `nsh test` in
pure headless mode; the appearance evidence in §4 needs a native window and is
captured by the orchestrator, never fabricated here.

## 1. The global control bar belongs to the top edge

| # | Behaviour | Test |
|---|---|---|
| 1.1 | The capsule holding the two group toggles, the summary sentence and Close All sits at the canvas's **top edge**, horizontally centered — not pinned to a corner | `App.test.tsx :: the global control bar lives at the top, appears on hover and hides again`; `src/features/shell/PlayerPolishVisual.native.test.tsx :: production canvas fills the window, Space toggles every video and the modern Settings renders` |
| 1.2 | It is **hidden by default**: with cells playing and the pointer on the canvas's middle, `playback-summary-pill`, both group toggles and `shell-close-all` are not in the tree at all, and the summary sentence is not on screen | `App.test.tsx :: the global control bar lives at the top, appears on hover and hides again`; `src/features/playback/CanvasDropPreview.test.tsx :: a Finder drop on the canvas adds cells through the intake port` |
| 1.3 | Reaching the canvas's top band reveals it (top 80 pt; the capsule itself sits at `top: 10` and is ≤ 50 pt tall, so the pointer over a button is always inside the band) | `App.test.tsx :: the global control bar lives at the top, appears on hover and hides again`; `src/features/shell/PlayerPolishVisual.native.test.tsx :: production canvas fills the window, Space toggles every video and the modern Settings renders` |
| 1.4 | Leaving the band hides it again after a 250 ms grace — never synchronously — so a press on one of its buttons can never blink the bar away, and a pointer leaving the canvas keeps it for the same grace | `App.test.tsx :: the global control bar lives at the top, appears on hover and hides again`; `src/features/shell/AppShell.test.tsx :: the canvas opens an intake plan's file into a cell, pauses it and closes it` |
| 1.5 | The revealed bar's controls are the same four, with the same testIDs, icons, labels, tooltips and handlers (`Pause all videos` / `Play all videos`, `Unmute all videos` / `Mute all videos`, `Close All Videos`) | `App.test.tsx :: the global control bar lives at the top, appears on hover and hides again`; `src/features/shell/IconButtonsVisual.native.test.tsx :: production App.tsx renders icon-only controls over four playing videos and drives them` |
| 1.6 | The bar's group toggle and mute button run the same commands the keys do, and the bar stays up while they are pressed | `src/features/shell/PlayerPolishVisual.native.test.tsx :: production canvas fills the window, Space toggles every video and the modern Settings renders`; `App.test.tsx :: Space toggles every video, Control+Space only the active cell, and new videos start muted` |
| 1.7 | `Close All` (in the revealed bar) still empties the stage, and the bar unmounts with the last cell | `src/features/shell/AppShell.test.tsx :: the canvas opens an intake plan's file into a cell, pauses it and closes it`; `App.test.tsx :: the Settings toggle for Start new videos muted applies to the next video opened` |
| 1.8 | `Space` / `Control+Space` keep working exactly as before **while the bar is hidden**: the chords never depend on the capsule being mounted | `App.test.tsx :: Space toggles every video, Control+Space only the active cell, and new videos start muted`; `src/features/shell/PlayerPolishVisual.native.test.tsx :: production canvas fills the window, Space toggles every video and the modern Settings renders` |
| 1.9 | The top hover anchor (`canvas-top-hover-zone`, 72 pt tall) takes no press: it is `pointerEvents: "none"`, so a cell's own top bar keeps its input and the canvas keeps its file drops | `App.test.tsx :: a Finder drop of local files on the shipped canvas adds cells and states the outcome`; `src/features/shell/CanvasFileDropVisual.native.test.tsx :: Finder drops on the production canvas open real clips, and a drop on a cell adds one` |
| 1.10 | The reveal state belongs to one set of videos: a drop, a close or `Close All` starts hidden again, so a new drop never inherits a stale revealed bar | `App.test.tsx :: the Settings toggle for Start new videos muted applies to the next video opened`; `src/features/shell/AppShell.test.tsx :: the canvas lays a folder's placements out as two cells with real rectangles` |

## 2. The dropped file's first frame is the whole canvas

| # | Behaviour | Test |
|---|---|---|
| 2.1 | Right after `setContainerSize(1440, 891)` + `openLocalPaths`, **synchronously**, `view().grid` is non-null and the one cell's rect is `(0, 0, 1440, 891)` — never `320 × 180` | `src/features/playback/playbackController.test.ts :: the first cell publishes the full canvas rectangle before any status arrives` |
| 2.2 | An intake plan's first cell and a playlist's first cell are laid out just as early, with the layout the `.gpls` grid state asked for | `src/features/playback/playbackController.test.ts :: an intake plan's and a playlist's first cell both publish a real grid synchronously` |
| 2.3 | A geometry-only change republishes the rectangles: a container resize moves the cell's rect while the cell count and every playback value stay identical (the publish signature carries the geometry) | `src/features/playback/playbackController.test.ts :: a container resize republishes the cell rectangles even when nothing else changed` |
| 2.4 | In the shell, `canvas-cell-c1`'s first mounted frame fills the canvas (`x`/`y` 0, width/height within 2 pt of the canvas's own), and is far larger than the old `320 × 180` placeholder | `App.test.tsx :: a dropped file's first cell frame is the whole canvas, never a small box` |
| 2.5 | The fallback rectangle uses the container size the controller published, so an unnamed cell can never be drawn as a small top-left box on a measured canvas | `src/features/playback/playbackController.test.ts :: the first cell publishes the full canvas rectangle before any status arrives`; `App.test.tsx :: a dropped file's first cell frame is the whole canvas, never a small box` |
| 2.6 | Nothing else about the drop path changed: the overlay still clears synchronously, the plan still opens one source per macrotask, and the status sentence still reports the outcome | `App.test.tsx :: a Finder drop of local files on the shipped canvas adds cells and states the outcome`; `src/features/playback/CanvasDropPreview.test.tsx :: a Finder drop on the canvas adds cells through the intake port` |

## 3. The rest of the canvas is untouched

| # | Behaviour | Test |
|---|---|---|
| 3.1 | Per-cell bars stay mounted and take their presses (only the global bar hides) | `src/features/shell/AppShell.test.tsx :: the canvas lays a folder's placements out as two cells with real rectangles`; `src/features/shell/IconButtonsVisual.native.test.tsx :: production App.tsx renders icon-only controls over four playing videos and drives them` |
| 3.2 | The per-cell Play/Pause label still follows the real source state (`Pause` playing / `Play` paused), which is what the hidden-bar assertions read | `src/features/shell/RootPlaybackVisual.native.test.tsx :: production App.tsx opens four local clips into live cells and plays, pauses and closes them silently`; `src/features/shell/PlayerPolishVisual.native.test.tsx :: production canvas fills the window, Space toggles every video and the modern Settings renders` |
| 3.3 | The floating status sentence and the Settings Hub are unchanged; a `.gpls` playlist still opens its local videos and skips remote entries | `src/features/shell/GridPlayerUxVisual.native.test.tsx :: production window is the player only and the Settings Hub holds every option`; `src/features/shell/RootPlaybackVisual.native.test.tsx :: production App.tsx opens a .gpls playlist's local videos and skips its remote entry` |
| 3.4 | No raw colour entered the changed presentation files, and no `as any`/`@ts-ignore` was needed to satisfy the new props | `nsh check` (0 type errors), `DESIGN.md` (token rows) |

## 4. Native evidence (orchestrator, non-headless)

| # | Behaviour | Evidence |
|---|---|---|
| 4.1 | With four real silent clips playing muted, the bar is absent at rest and revealed by the top band; it is centered on the canvas (`±12` pt) with its top 0–24 pt below the canvas edge | `src/features/shell/PlayerPolishVisual.native.test.tsx :: production canvas fills the window, Space toggles every video and the modern Settings renders` |
| 4.2 | `Space` pauses and resumes all four real sources **with the bar hidden**, and both group buttons of the revealed bar do the same while it stays up | same test |
| 4.3 | Leaving the band unmounts the bar (`app.shows(...)` false) and leaves all four sources playing | same test |
| 4.4 | Captures are real PNGs (asserted larger than a blank frame), inspected and curated under `docs/screenshots/canvas-topbar-drop-flash/` | same test (`/tmp/np-i89-visual-evidence/`) |
| 4.5 | The acceptance declares its own time budget: four real-libmpv sources, four group toggles, mute round trips, three Hub round-trips and five captures exceed NSH's 30 s default, so the file passes `240_000` ms with an inner wait sum of `212_500` ms | `src/features/shell/PlayerPolishVisual.native.test.tsx` (`BUDGET` table in the module header) |

## 5. Verifying the names, symbols and boundaries in this file

```sh
python3 - <<'PY'
import pathlib, re, subprocess

problems, checked = [], 0
doc = pathlib.Path("tests/scenarios/canvas-topbar-drop-flash.md").read_text()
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
    "src/features/playback/PlaybackCanvas.tsx": [
        'testID="canvas-top-hover-zone"',
        'testID="playback-summary-pill"',
        'testID="playback-canvas-summary"',
        'testID="canvas-toggle-all-playback"',
        'testID="canvas-toggle-all-mute"',
        'testID="shell-close-all"',
        "TOP_CONTROLS_REVEAL_BAND_PT",
        "TOP_CONTROLS_HYSTERESIS_PT",
        "TOP_CONTROLS_HIDE_GRACE_MS",
        "TOP_HOVER_ZONE_HEIGHT_PT",
        "topControlsVisible",
        "onMouseMove",
        "onMouseLeave",
        'pointerEvents: "none"',
        "containerWidth",
        "containerHeight",
        "top: 10",
    ],
    "src/features/playback/PlaybackController.ts": [
        "if (layoutHandle === null && order.length === 0) return;",
        "gridSignature()",
        "containerWidth",
        "containerHeight",
        "syncVideos",
        "setContainerSize",
    ],
    "src/features/shell/AppShell.tsx": [
        'testID="playback-canvas"',
        "playback.setContainerSize",
        "onToggleAllPause",
        "onToggleAllMute",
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

# 3. The old pinned corner position and its magic placeholder size are gone.
canvas = pathlib.Path("src/features/playback/PlaybackCanvas.tsx").read_text()
checked += 2
if 'class="absolute top-12 left-2' in canvas:
    problems.append("PlaybackCanvas.tsx still pins the capsule to the top-left corner")
if "columns * 320" in canvas and "view.containerWidth > 0" not in canvas:
    problems.append("PlaybackCanvas.tsx still falls back to a 320x180 placeholder first")
controller = pathlib.Path("src/features/playback/PlaybackController.ts").read_text()
checked += 1
if "function syncVideos(): void {\n    if (layoutHandle === null) return;" in controller:
    problems.append("PlaybackController.ts still early-returns from syncVideos")

# 4. No raw colour in the changed presentation files.
colour = re.compile(r"#[0-9a-fA-F]{3,8}\b|\b(?:rgb|hsl|oklch)\(")
for path in [
    "src/features/playback/PlaybackCanvas.tsx",
    "src/features/playback/PlaybackController.ts",
    "src/features/shell/AppShell.tsx",
]:
    for number, line in enumerate(pathlib.Path(path).read_text().splitlines(), 1):
        if colour.search(line) and "token(" not in line:
            problems.append(f"{path}:{number} has a raw colour")
    checked += 1

# 5. Hard boundaries: these paths are untouched by this branch.
historical_shots = [
    "docs/screenshots/file-drop/", "docs/screenshots/gridplayer-ux/",
    "docs/screenshots/issue-76/", "docs/screenshots/native-round/",
    "docs/screenshots/nsh-icon-buttons/", "docs/screenshots/p0.1/",
    "docs/screenshots/p0.4/", "docs/screenshots/p03/", "docs/screenshots/p1.3/",
    "docs/screenshots/p1.4/", "docs/screenshots/p1.6/", "docs/screenshots/p1.8/",
    "docs/screenshots/playback-canvas/", "docs/screenshots/player-polish/",
]
off_limits = [
    "nsh.json", "nsh.lock", "Cargo.toml", "Cargo.lock", ".github/", "AGENTS.md",
    "docs/SPEC.md", "ext/", "src/ui/", "src/features/intake/", "src/assets/icons/",
    "src/features/shell/shellMenus.ts", "src/features/shell/shellMenus.test.ts",
    "src/features/shell/shellLaunch.ts", "src/features/shell/shellLaunch.test.ts",
    "src/features/shell/SettingsHubDialog.tsx",
    "src/features/settings/SettingsDialog.test.tsx", "App.stubs.test.tsx",
    "docs/decisions/0028", "docs/decisions/0029", "docs/decisions/0030",
    "docs/decisions/0031", "docs/decisions/0032", "docs/decisions/0033",
    "docs/decisions/0034",
] + historical_shots
changed = subprocess.run(
    ["git", "diff", "--name-only", "origin/main...HEAD"],
    capture_output=True, text=True, check=True,
).stdout.split()
checked += 1
for name in changed:
    for limit in off_limits:
        if name == limit or name.startswith(limit):
            problems.append(f"off-limits file changed: {name}")
# This issue's own new evidence directory (plus issue #91's, added later by
# the same orchestrator) are the only screenshot paths that may appear.
for name in changed:
    if name.startswith("docs/screenshots/") and not any(
        name.startswith(d)
        for d in (
            "docs/screenshots/canvas-topbar-drop-flash/",
            "docs/screenshots/window-titlebar/",
        )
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
    "docs/decisions/0035-canvas-topbar-and-drop-first-frame.md",
    "tests/scenarios/canvas-topbar-drop-flash.md",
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
issue is about: the new anchors and thresholds are in the canvas, the controller
creates and republishes its layout, the old corner position and the `320 × 180`
placeholder are gone, no raw colour entered the changed presentation files, the
off-limits files (including every historical screenshot directory and the whole
`src/ui/` and `ext/` trees) have **zero** diff against `origin/main`,
`DESIGN.md` is append-only, and no test count is hardcoded in the prose.
