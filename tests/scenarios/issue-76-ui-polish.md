# Scenario checklist — Issue #76 UI polish (shell card spacing, clean footer, intake button wrapping)

This file records the behavioral and visual acceptance checks for Issue #76 (`UI polish: root shell card spacing overlap, footer developer probe text, and intake preview button row overflow`), implemented in ADR `docs/decisions/0029-shell-chrome-and-diagnostics-presentation.md`.

All behavioral tests run in **pure headless** `nsh test` (and therefore on GitHub `macos-15` `check`). Visual-acceptance tests in `src/features/shell/AppShellVisual.native.test.tsx` additionally run on a real native AppKit host: locally via **scoped non-headless** `nsh test --target macos src/features/shell/AppShellVisual.native.test.tsx` (without `--headless` and without `--foreground`, permitted by the **AGENTS.md §4 visual-acceptance carve-out** merged in policy PR #77, commit `21ab0a7`) and off-screen on `nsh test --target macos --headless`. On pure headless CI they self-skip cleanly through the proven `app.screenshot()` probe guard before any assertion or file write.

## Tests and scenarios

| # | Behaviour | Test |
|---|---|---|
| 1 | see test name | `./App.test.tsx :: root shell intake buttons stay in-process under host launch overrides and never open real panels or browsers` |
| 2 | see test name | `./App.test.tsx :: production window shows one clean human status line and no developer probes` |
| 3 | see test name | `src/features/shell/AppShell.test.tsx :: shell intake toolbar buttons call injected intake ports and summarize plans` |
| 4 | see test name | `src/features/shell/AppShell.test.tsx :: preview host opts into the diagnostics footer, keeps all nine probe lines and scrolls its workspace` |
| 5 | see test name | `src/features/shell/AppShellVisual.native.test.tsx :: production root shell is the player only, with the Settings Hub holding every option` |
| 6 | see test name | `src/features/shell/AppShellVisual.native.test.tsx :: intake preview wraps its four host buttons inside the card` |
| 7 | see test name | `src/features/shell/AppShellVisual.native.test.tsx :: intake preview buttons stay inside the card at a narrow window width` |

## Local non-headless visual acceptance command (AGENTS.md §4 carve-out)

Pre-create the evidence directory (screenshots are written by `app.screenshot(path)` inside the native host, never by test-VM `fs`):

```sh
mkdir -p /tmp/np-i76-visual-evidence
nsh test --target macos src/features/shell/AppShellVisual.native.test.tsx
rm -f test-results.xml
```

Safety properties of this run:
- Launches production `App.tsx` and `IntakePreview.tsx` with unique `/tmp` `dataDir` and all eight safe `ShellLaunchOverrides` (`nativeMediaSession: false`, `nativeLegacyImport: false`, `nativeDiagnostics: false`, `nativeOpenUrl: false`, `installLogging: false`, `nativeIntake: false`, `allowQuit: false`).
- Decodes **no** media and plays **no** audio (lazy `libmpv` loading; idle shell only).
- Opens **no** modal panels, **no** real browser URLs (`app.openedUrls()` asserted empty), never touches real settings/Trash/clipboard.
- Cleans up with `window("main").pressClose()` + `app.dispose()` in `finally` on every `open`.

## Curated native screenshots (captured non-headless under the §4 carve-out)

Original captures were `2880×1782` / `2048×1782` / `1360×1782` (2x Retina), visually inspected and pixel-verified, then resized with `sips -Z 1200` (all ≤1200 px per side) and stored in a new directory without overwriting PR #75 evidence:

| Screenshot | Content | Width × Height (px) |
|---|---|---|
| `docs/screenshots/issue-76/root-shell-light.png` | Production root shell in Light scheme: clean `ready` footer, separated cards, disabled Trash | 1200 × 742 |
| `docs/screenshots/issue-76/root-shell-dark.png` | Production root shell in Dark scheme: same clean footer and separation | 1200 × 742 |
| `docs/screenshots/issue-76/intake-preview.png` | Intake test host (1024 logical px window): `Intake demo` wraps cleanly onto row 2 | 1200 × 1044 |
| `docs/screenshots/issue-76/intake-preview-narrow.png` | Intake test host (680 logical px narrow window): buttons stay inside card padding | 916 × 1200 |

## Measured verification results

1. **Local non-headless run** (`/tmp/np-i76-native-visual.log`): `3 tests: 3 passed, 0 failed` (`2m 51s` total including macOS dev host build; test bodies `8.7s`, `2.3s`, `1.9s`), **0** warning lines. Post-run checks (`/tmp/np-i76-native-visual-run-summary.json`) verified **0** leftover test host processes, **0** leftover test windows in `CGWindowList`, and unchanged user `~/Library/Application Support` snapshots.
2. **Pixel measurements on original PNGs** (`/tmp/np-i76-visual-evidence/pixel-verification.json`):
   - `Active session` inner box bottom border to `Audio and session` card bottom inner padding: **32 px = 16.0 pt** (exact `p-4`), in both light and dark.
   - `Audio and session` card bottom border to footer card top border: **75 px = 37.5 pt** of clean window background (`[250,250,250]` light, `[13,13,13]` dark).
   - Production footer card height: **76 px = 38.0 pt** (single concise status line, down from the nine-line probe card).
   - Mean image luma: **249.11** (light) vs **20.17** (dark) — genuine appearance switch.
   - `Intake demo` button right surface edge to card right border: **550 px = 275.0 pt** inside card in both wide and narrow captures (buttons wrap onto a second line cleanly).
3. **Fresh unmodified pure-headless `./scripts/ci-verify.sh`** run **after** the last non-`.md` edit and after the non-headless visual run (`/tmp/np-i76-ci-verify.log`, explicit scan `/tmp/np-i76-ci-verify-scan.log`):
   - Exit `0`, `OK: no warnings, all checks and tests passed`, **0** warning lines, explicit scan `rc=0` with `SCAN EXIT:0`.
   - Pure headless TS: **2831 tests: 2831 passed, 0 failed**.
   - Cargo `test --locked`: **1832 passed / 0 failed / 0 ignored across 76 suites** (real-libmpv integration tests ran locally, 0 local skips).
   - Minimum mtime margin between every non-`.md` file in the pure diff (code and PNGs) and the `ci-verify` log: **+242.5 s** (only `.md` files were written after `ci-verify`).
4. **Review**: independent `zhipu/glm-5.3-flash` r1 (`/tmp/np-review-reports/issue-76-review-r1.md`) `VERDICT: CLEAN` (0 Critical / 0 High / 0 Medium / 1 Low L-1 on `lastIntent` transition coverage wording). L-1 closed by adding explicit `intent=toolbar:addFiles` and `intent=toolbar:addFolder` assertions in `AppShell.test.tsx` (commit `f30300f`, verified `12/12` on pure headless).

### Verifying the names and screenshots in this file

```sh
python3 - <<'INNER_VERIFIER_PY'
import re, pathlib, struct
doc = pathlib.Path("tests/scenarios/issue-76-ui-polish.md").read_text()
prose = re.sub(r"```.*?```", "", doc, flags=re.S)
missing, checked = [], 0
for span in re.findall(r"`([^`]+)`", prose):
    if " :: " not in span:
        continue
    path, name = (part.strip() for part in span.split(" :: ", 1))
    if "/" not in path:
        continue
    if not pathlib.Path(path).exists():
        missing.append(f"no file {path}")
        continue
    text = pathlib.Path(path).read_text()
    checked += 1
    if f'test("{name}"' not in text:
        missing.append(span)
print("checked:", checked, "missing:", missing or "none")

png_missing, png_checked = [], 0
for p in sorted(pathlib.Path("docs/screenshots/issue-76").glob("*.png")):
    data = p.read_bytes()
    w, h = struct.unpack(">II", data[16:24])
    png_checked += 1
    if not (0 < w <= 1200 and 0 < h <= 1200):
        png_missing.append(f"{p} {w}x{h} > 1200")
print("screenshots checked:", png_checked, "problems:", png_missing or "none")
INNER_VERIFIER_PY
```

Last verified: `checked: 7 missing: none`, `screenshots checked: 4 problems: none`.
