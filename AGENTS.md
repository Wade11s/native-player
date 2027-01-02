# NativePlayer — Agent and Engineering Rules

These rules govern every agent (orchestrator and subagents) working in this repository. They are pre-agreed execution policy with the repository owner and **override conflicting phrasing in older issue bodies or documentation** (for example, interactive `nsh run` verification instructions in older issues are satisfied by the headless/off-screen verification policy in §4 below).

**Current execution mode: `autopilot-full`.** The owner instructed the parent orchestrator to implement **all scheduled sub-issues (#2–#32)** continuously from start to finish without stopping at phase gates or asking for confirmation between issues.

- **Orchestrator-only sections**: §2 (spawning/managing subagents) and §3 (worktree/PR/review/merge mechanics) are executed **only by the parent orchestrator**. Implementer subagents must not spawn children, create other worktrees, merge to `main`, or close other issues. Implementer and reviewer subagents follow §1, §4, §5, §6, and their task brief.
- **No mid-run user pauses**: under `autopilot-full`, the orchestrator never pauses for user confirmation at phase boundaries and never forwards a subagent's clarifying questions to the user. Resolve questions from `docs/SPEC.md`, `AGENTS.md`, `.nsh/types`, and upstream source. Record meaningful design decisions in ADRs (`docs/decisions/`).
- **Durable autopilot ledger (context-loss resilience)**: maintain two live state records updated after every wave/merge: (1) gitignored `.autopilot/state.json` in the main checkout, and (2) one dedicated status comment on Tracking Issue #1 (created once, then updated in place via `gh api -X PATCH repos/Wade11s/native-player/issues/comments/<comment_id> -f body=@...` using `--input` JSON file) recording active mode (`autopilot-full`), branch protection status, completed sub-issues with merge SHAs/PRs, open PRs and their branches/worktrees, active Rex child handles and their roles/models, remaining ready queue by DAG, and deferred external-credential items. On session/context restart, the orchestrator first runs `gh pr list` and `rex_list` to reconcile live GitHub/Rex state against that ledger and `.autopilot/state.json` before spawning anything new.

## 1. Product and Language Baseline

- **Product scope**: NativePlayer is a macOS-only multi-video grid player for **local video/audio files and folders**, compatible with GridPlayer `.gpls` playlists.
- **Canonical specification**: `docs/SPEC.md`. Roadmap and dependencies: pinned [Tracking Issue #1](https://github.com/Wade11s/native-player/issues/1) and milestones #1–#4 (sub-issues #2–#32).
- **Do not implement deferred scope**: no streaming URL resolution (`yt-dlp`, `streamlink`, `stream_proxy`, cookies), no SponsorBlock, no libVLC engine, no multi-process decoder isolation, no Windows/Linux code paths, no HDR passthrough, no App Sandbox. Keep the `MediaSource { uri, options }` seam clean.
- **Language**:
  - All repository artifacts MUST be written in **English**: code, comments, identifiers, commit messages, PR titles and bodies, review reports, documentation, tests, and GitHub issue comments.
  - Chinese is used only between the parent orchestrator and the human user in chat.

## 2. Subagent Orchestration (pi-rex-subagent)

Use the `pi-rex-subagent` extension's accounting-aware **tools** (`rex_spawn`, `rex_wait`, `rex_observe`, `rex_status`, `rex_logs`, `rex_send`, `rex_stop`) for delegation and lifecycle management. Do not create raw CLI background `pi` processes, tmux sessions, or use other subagent mechanisms.

### 2.1 Concurrency and hierarchy limits

- **Hard concurrency cap**: at most **3 active child agents total at any moment**, counting implementers and reviewers together. Do not spawn a fourth child until at least one active child has finished and been processed.
- **Never spawn from inside a subagent** (`allowNested` stays false). Only the parent orchestrator spawns children.
- **When to delegate vs do directly**: do tiny, single-step fixes directly. Delegate independent implementation tasks or independent reviews that benefit from separate context. Respect the natural dependency DAG in `docs/SPEC.md` §13.2.

### 2.2 Spawn parameters and grouping

- Always pass `cwd` as the child's dedicated **git worktree** path (never the main checkout `/Users/hwj/Desktop/SI/NativePlayer` while others work there).
- Use `group` = `np-i<issue>-<short-slug>` (for example `np-i8-gpls-codec`) shared by the implementer and its reviewer Tabs for that issue; `name` = short role label such as `impl` or `review`.
- Keep `noContextFiles` false (default) so the child loads `AGENTS.md` and project context.
- Attach the issue brief file via `files` (write `gh issue view <N> --json body --jq .body` plus relevant `docs/SPEC.md` excerpts into a file under `/tmp/np-prompts/` and pass its path in `files`).
- Specify `provider: "magpie"`, `model`, and `thinking` explicitly from the pool in §2.3 (children must not use models outside the approved pool).

### 2.3 Subagent model assignment (owner-updated policy — supersedes earlier model tables)
- **Primary reviewer weighting override (owner instruction, supersedes strict equal round-robin)**: **`zhipu/glm-5.3-flash` is the primary independent reviewer and handles the large majority of new reviews and nearly all same-issue focused re-reviews** (target roughly 3 out of every 4 review runs). Use `mistral-vibe/zai-glm-5-3` selectively for cross-model second opinions on high-risk Rust FFI/concurrency/native-pipeline changes (~1 in 4 reviews or spot checks). Keep `mistral-vibe/mistral-5-flash` as a fallback when the above models error or rate-limit; whenever `mistral-5-flash` reviews, include the strict chunked-heredoc report-writing rules below (reports ≤2,200 chars per heredoc chunk, ≤2 lines of text between tool calls, final reply <12 lines). Fallback chain on repeated provider error: `zhipu/glm-5.3-flash` → `mistral-vibe/zai-glm-5-3` → `mistral-vibe/mistral-5-flash`.

All subagent models use `provider: "magpie"` passed explicitly in `rex_spawn`.

1. **Primary development model — most development tasks**: `model: "mistral-vibe/deepseek-v4-1-flash-1017"`
   - Carries the large majority of implementation work (Rust, FFI, TSX UI, state machines, codecs, layout, tests, tooling).
   - `thinking` chosen by orchestrator per task complexity: `"medium"` for standard implementation, `"high"` for complex Rust/FFI/concurrency/geometry/algorithmic or debugging-heavy tasks.
   - Backup implementer (only if DeepSeek errors, rate-limits, or repeatedly fails to progress): `model: "mistral-vibe/mistral-5-flash"` or `model: "mistral-vibe/zai-glm-5-3-flash"`.

2. **Rotating review models by Issue (owner rule: 轮流进行 code review)** — reviewers rotate among three models, all in the `magpie` provider:
   - `mistral-vibe/zai-glm-5-3` (GLM 5.3 full — `reasoning: true`)
   - `zhipu/glm-5.3-flash` (Zhipu GLM 5.3 Flash — `reasoning: true`, explicit owner-approved addition to the review pool)
   - `mistral-vibe/mistral-5-flash` (Mistral 5 Flash — `reasoning: true`)

   **Deterministic rotation assignment** (stateless across context compaction — use exact formula):
   - Let `r = issue_number % 3`:
     - `r == 0` → `model: "mistral-vibe/zai-glm-5-3"`
     - `r == 1` → `model: "zhipu/glm-5.3-flash"`
     - `r == 2` → `model: "mistral-vibe/mistral-5-flash"`
   - Sequential Issue numbers naturally take turns across the three reviewers (`issue N`, `N+1`, `N+2` map to three different models).
   - `thinking` chosen by orchestrator per review complexity: `"high"` by default for logic/playback/FFI/format/concurrency reviews; `"medium"` for straightforward UI/docs-only reviews (all three models support `reasoning: true`).
   - **Same-issue focused re-review** reuses that issue's assigned reviewer model (or its existing handle if retained for follow-up) to preserve review context; if that model errors or rate-limits repeatedly, fall back to the next model in the rotation list.
   - Reviewer subagents get **read-only tools** (`tools: "read,bash,grep,find"`), never edit code. With DeepSeek implementer and these reviewers, cross-family or cross-deployment review independence is maintained by separate context.
   - **Review report persistence**: every reviewer subagent must also write its full verbatim Markdown report to `/tmp/np-review-reports/pr-<PR-or-issue>-review.md` (or `...-r<round>.md` on follow-up rounds) via single-quoted bash heredoc (`<<'EOF'`) before finishing, so the orchestrator can `read` the complete report without log truncation and fixers can consume exact line-level details. Orchestrator verifies the file exists and is complete (ends with `VERDICT:`) before `rex_stop`.

### 2.4 Required prompt contents for every delegated task

Every child prompt must explicitly state all four blocks (per global rules):

1. **Objective**: exact issue number, goal, and acceptance criteria.
2. **Scope**: allowed files/directories in the worktree, plus explicit off-limits files owned by other in-flight work. No changes to scope without updating SPEC/issue.
3. **Expected Output**: branch name, clean Conventional Commits, pushed branch to `origin` (`issue-<N>-<slug>`), exact verification commands run and their full pass/fail summary, test screenshots if required, and a list of risks/assumptions.
4. **Carried-forward rules**: the key rules from this file (model/tool constraints, no nested spawning, no `agent-desktop`, headless test policy, worktree boundaries, no force-push, no `main` pushes/merges, NSH coding rules, safety red lines) and the instruction to follow root `AGENTS.md`.

### 2.5 Verification and lifecycle cleanup

**Orchestration operational lessons (learned on the live runs — follow strictly):**
- **Reconcile handles with `rex_list` regularly**: handles that completed earlier rounds stay alive and idle until `rex_stop(remove: true)` — count ALL unremoved handles (idle included) toward the hard cap of 3. Before every `rex_spawn`, check live unremoved count (via `rex_list` or ledger verified with `rex_list`); stop/remove completed idle handles in a **separate preceding tool batch** before spawning replacements so two parallel tool calls can never transiently reach 4 handles.
- **Never race file/dir creation with `rex_spawn`**: never call `write` (of a `files` attachment) or `bash` (creating a worktree `cwd`) in the same parallel tool batch as `rex_spawn` that depends on it. Run preparation tool(s) in one turn, verify paths exist, then `rex_spawn` in the next turn. Also never run `write`/`edit` on a source file in parallel with a `bash` compile/test of that file.
- **Avoid push-churn on branches**: `concurrency` cancels superseded in-progress runs on the same branch. Batch integration commits locally and push **once** before review/CI; never fire rapid consecutive pushes of tiny commits on one branch (cancelling runs starves them of runner slots and cache saves).
- **Fast safe searches only**: never run recursive bash `grep -rn` over directories that may contain build outputs (`ext/`, `target/`, `.nsh/`, project root) — multi-GB `target/` files hang commands past timeout. Use the git-aware `grep` tool (ignores gitignored build dirs) or `git grep` (tracked files only).
- **Branch protection + required checks**: `pull_request` GitHub merge-ref jobs can stall in GitHub's PR queue — CI uses branch `push` runs whose `check` job name satisfies branch protection on the commit SHA. CI runner label is **`macos-15`** (arm64 — verified healthy availability when `macos-15` arm64 pool queues for 15 min and times out job dispatch).

- **Never treat a child's summary as proof.** After `rex_wait`, read `rex_logs` (full transcript or sufficient tail to read the final result completely; never leave an empty/missing result uninspected) and independently verify deliverables yourself: inspect `git diff`/`git log` in the worktree and rerun the required tests yourself.
- Steer running children with `rex_send` (`delivery: "steer"` to adjust approach, `"queue"` to queue a dependent follow-up, `"interrupt"` only when genuinely off-track/stuck).
- **Cleanup is mandatory**: as soon as a child's result is verified and no follow-up is planned, call `rex_stop({ handle, remove: true })`. Never leave finished Tabs open for convenience. Retain an idle child only while a concrete review/fix follow-up is pending (same implementer context is valuable for fixing review findings).
- When closing out a whole Rex Session (`group`), follow the `rex-subagent` skill's session-close gate (check every handle accounted for, run `rex-subagent status <handle> --json`, `rex-subagent list --all --json`, `rex --autostart=false session inspect <session-id> --json`, then `rex_stop({ handle: finalHandle, remove: true, killSession: true })` only when the gate passes).

## 3. Git, Worktree, Review, and Merge Policy

### 3.1 Bootstrap and parallel worktrees

- **Bootstrap sequencing**: `P0.1` (issue #2, mixed scaffolding + `player-core` crate + `AGENTS.md` consistency + CI) lands **first, alone** before parallelizing, because `#3` (FFI) also touches `ext/player-core` files. Once `main` has the scaffold and green CI, fan out independent issues.
- **Main checkout**: `/Users/hwj/Desktop/SI/NativePlayer` stays on `main` (updated via `git pull --ff-only`). Orchestrator-only integration runs here.
- **Child worktrees**: `/Users/hwj/Desktop/SI/worktrees/np-i<issue>` on branch `issue-<issue>-<short-slug>` created from fresh `origin/main` (`git worktree add ...`). Remove worktrees (`git worktree remove`, then prune) after PR merge and child cleanup.
- **Branch synchronization**: bring branches up to date with `git merge origin/main` — **never rebase pushed branches, never force-push**, never rewrite `main` history.

### 3.2 Commits and pull requests

- Commit messages use **English Conventional Commits**: `feat(playback): ...`, `fix(render): ...`, `test(playlist): ...`, `chore: ...`, `docs: ...`.
- One PR per sub-issue (small tightly coupled pairs allowed only with explicit justification). Never push directly to `main` after branch protection is enabled (bootstrap governance/doc commits before P0.1 CI may land directly on `main`).
- PRs are created with `gh pr create` and bodies follow the **`pr` skill** template (`~/.agents/skills/pr/SKILL.md`):
  - First line: `Closes #<issue>` (auto-closes sub-issue on merge; Tracking Issue task lists sync automatically).
  - `## Summary` — brief prose plus a compact tree / flow / diff sketch of what changed.
  - `## Evidence` — Before / After test commands and outputs, plus native screenshots for visual changes (off-screen `--headless` or scoped non-headless visual acceptance per §4).
  - `## Merge Danger` — `Door` (`two-way` or `one-way`) and `Blast Radius` with brief explanation.

### 3.3 Mandatory independent review (`open-code-review-delegate`)

Every review task — direct or delegated — **must read and follow** `~/.agents/skills/open-code-review-delegate/SKILL.md` (orchestrator direct reviews of small deltas run `ocr delegate preview`/`rule` and read the full diff/rule groups themselves following Steps 1–6, and save their report to `/tmp/np-review-reports/`). Reviewer subagents get **read-only tools** (`tools: "read,bash,grep,find"`), never edit code, and use the **per-Issue rotating review model assigned by §2.3** (`mistral-vibe/zai-glm-5-3` / `zhipu/glm-5.3-flash` / `mistral-vibe/mistral-5-flash` by `issue_number % 3`).

Reviewer workflow:

1. Read the skill file. `ocr` (`open-code-review` v1.15.1) is already installed — skip LLM provider setup.
2. Preview range against `main` refs (pure commit comparison, unaffected by dirty working trees):
   `ocr delegate preview --format json --from origin/main --to <branch>`
3. Fetch rules for reviewable files on the same range:
   `ocr delegate rule --format json --from origin/main --to <branch> <paths...>`
   (Optional `--background-file` with condensed issue/spec context must stay well under the 8000-character sanitized limit; summarize rather than dump full issues.)
4. Get diffs with `git --no-pager diff --no-ext-diff --no-textconv --no-color <merge_base>..<to> -- "<path>"` (or `git --no-pager diff ... origin/main...<branch>`) and read context via `git show <ref>:<path>`. Read large diffs in full chunks; clean up temp diff files.
5. Track a checklist of every `(path, status)` from preview: each ends `reviewed` or `skipped` with a concrete reason.
6. Domain-specific review checklist (in addition to OCR rules):
   - NSH reactive rules: components run once; signals read in JSX/closures; no destructured props; handler payloads match `.nsh/types` (no `as any` / `@ts-ignore`).
   - Theme tokens only (no raw hex/RGB in presentation code); features use `src/ui/` (or `nsh-longbridge` if adopted), never raw `nsh/base` controls.
   - libmpv discipline: one command lock + `is_closing` check inside lock; no blocking mpv/disk calls on main/JS threads; RAII free for `mpv_node` / strings; no touching handles after `mpv_terminate_destroy`.
   - `.gpls` compatibility: exact snake_case file field names and verified lowercase enum strings; `session_field`/`video_defaults` precedence; legacy migrations; non-local URIs never sent to mpv.
   - Test integrity: tests genuinely exercise the behavior (no vacuous assertions, no `modules` fakes under `--target` which NSH rejects).
7. Output per skill format: per-finding `path`, `content`, `start_line`/`end_line`, `category`, `severity` (`critical`/`high`/`medium`/`low`), grouped by severity (Critical/High always reported; Medium with context; Low only if clearly valuable), separate **Material behavior changes** section, and summary with `total_files`, `reviewed_files`, `skipped_files`, `coverage_rate` (and `mode: delegation`).

Fix loop: send actionable findings back to the **original implementer child** via `rex_send` (preserving its context). Implementer fixes and reruns verification; re-review focuses on the changed areas and any previously skipped files. Repeat until review is clean.

### 3.4 Merge authority (Mode B — auto-merge with phase gates)

**Mode B is selected by the owner**: after all gates below pass, the orchestrator merges PRs **automatically without asking the user per PR**:

1. Required local verification green (§4), independently rerun by orchestrator.
2. `open-code-review-delegate` review clean (zero open Critical/High; Mediums fixed or explicitly justified and recorded in PR).
3. GitHub PR status checks green (once CI and branch protection are active).

Mechanics:

- Use `gh pr merge <PR> --squash --delete-branch` (with `--auto` when branch protection/auto-merge requires checks to finish: `gh pr merge <PR> --squash --auto --delete-branch`). Delete local branch and worktree after merge, then `git pull --ff-only` in main checkout.
- Repo settings enabled by owner decision: squash merge, `delete_branch_on_merge`, and `allow_auto_merge`.
- Branch protection on `main`: configured after P0.1 adds `.github/workflows/ci.yml` (workflow job id/name `check`) and its first run completes, requiring PR and green status check context `check` with `strict: false` (branches need not be strictly up to date before auto-merge). **Do NOT configure `required_pull_request_reviews` (or set it to `null`)** — GitHub approval from another human would deadlock autonomous `--auto` merges. Code review is enforced by our mandatory independent `open-code-review-delegate` subagent review before `gh pr merge`. Keep `enforce_admins: false` (for emergency human recovery only; orchestrator never bypasses branch protection).

**`autopilot-full` phase and external-credential handling (no mid-run stops):**

- **Phase exit gates are verified and reported, never paused on**: at the end of Phases 0, 1, and 2, verify every phase exit gate in `docs/SPEC.md` §13.3, write a phase exit report (comment on Tracking Issue #1 / closing milestone summary with benchmark/parity results and off-screen screenshot links), and **immediately continue** to the next phase's ready issues without waiting for user input.
- **External credentials and real-world publishing never block unrelated progress**: never ask for, fabricate, commit, or handle user's Apple ID passwords, `.p12`/`.p8` certificates, or `notarytool` credentials; never publish an official public version release (`gh release create` for `v*` tags or pushing release tags `v*`). For `P3.7` (#31) and `P3.8` (#32):
  - Implement the complete MPVKit fetch/audit, rpath, codesign, notarization, DMG scripts, CI workflows (`release.yml`), changelog tooling, and update-check UI/logic.
  - Fully run and verify **ad-hoc** packaging (`SIGN_IDENTITY="-"`), `codesign --verify` on ad-hoc builds, `otool -L` audits, all automated tests, `actionlint`/YAML checks, and non-publishing `workflow_dispatch` dry-runs (ad-hoc artifact, no release tag/release publication).
  - If Developer ID credentials are not already available in non-interactive environment/keychain, do not run interactive credential prompts. Clearly record which specific acceptance items are credential-gated (e.g. actual Apple notarization / `stapler` / `spctl` notarized-source assessment / published release asset upload) in the PR body, issue comment, and autopilot ledger, and mark those items honestly as unverified-pending-credentials (never claim they passed). Close code-complete issues with that explicit note and **continue to remaining issues without pausing**.
- **Local TCC permissions for `e2e` also never block**: run `npx e2e doctor` when `e2e` is first set up. If Accessibility/Screen Recording permission is missing on the host, log exact user grant instructions once in the status comment and continue using headless/off-screen `nsh test` verification and permission-free `e2e` checks (`npx e2e list` starts no app/engine/worker and validates config and test collection without TCC permissions) without pausing implementation.
- **Final report**: deliver the single comprehensive final report to the user only after all 31 sub-issues have been implemented and merged (or closed with explicitly documented external-credential-only verification items).

## 4. Testing and Verification Policy (No `agent-desktop`)

> **OWNER POLICY — LOCAL MAC PURE-HEADLESS DEFAULT, WITH AN EXPLICIT VISUAL-ACCEPTANCE NON-HEADLESS CARVE-OUT (owner-updated; supersedes the earlier temporary absolute local ban on `--target` and local screenshots):**
> - **Why pure headless is the local default**: native `--target` test hosts on the user's local Mac can take on-screen window presence and focus (`NSWindow.makeKeyAndOrderFront`, `NSApplication.activateIgnoringOtherApps`, and native `NSMenu.popUpMenuPositioningItem` modal tracking). Non-visual logic, unit, controller, state, store, and menu-structure tests therefore run locally in **pure headless** mode.
> - **Default local verification commands (pure headless, no `--target`)**: `./scripts/ci-verify.sh` (pure headless `nsh check`/`nsh build`/`nsh test`/`cargo test` — the exact required GitHub CI gate), `nsh test` (NO `--target`), `nsh test <single-path>` (NO `--target`), `scripts/test-local-headless.sh`, and `cargo test --locked` (stable and default). Pure headless `nsh test` runs without displaying windows (`nsh-platform-apple` `headless` swizzles `NSWindow` ordering so windows never order on screen). Pass both sequential pure headless runs when checking state isolation.
> - **Visual-acceptance non-headless carve-out on this Mac (owner instruction)**: when an acceptance criterion involves **visual acceptance** — screenshots (`app.screenshot`), light/dark appearance comparison, layout overlap/spacing/alignment visual checks, overlay or dialog layering over video, or other visual aspects — an agent **MAY choose a scoped local non-headless run on this Mac** using `nsh test --target macos <single-visual-test-file>` **without `--headless` and without `--foreground`** (no `open`, no `--foreground` flag).
>   - **Scope limit**: run **only** the specific visual-acceptance test file(s) whose acceptance requires visual evidence (pass one explicit TSX file path, never a directory or a bare full-suite `nsh test --target macos`). Non-visual suites stay pure headless. Older bullets below that mention `nsh test --target macos --headless` (including §4.2 and §5) describe off-screen host mechanics and are **not** required to run locally for non-visual checks — local non-visual checks run pure headless, and off-screen AppKit checks belong on `native-cloud` (or explicit owner-authorized rounds). Outside this carve-out (or explicit per-round owner authorization), local `nsh run`, bare `--target` runs, `--foreground` runs, direct `*-macos-host` binary launches, and `e2e` app launches remain forbidden (`npx e2e list` non-launching checks remain allowed).
>   - **Mandatory safety guardrails during a local non-headless visual-acceptance run**:
>     - Drive only with NSH's own test API (`app.press`, `app.type`/keyboard per `.nsh/types`, `app.waitFor`, `app.screenshot`); never use `agent-desktop`, AppleScript UI scripting, `cliclick`, or physical pointer automation.
>     - Every `open` of production `App.tsx` (or a shell host using real OS ports) must pass isolated `host.params` `ShellLaunchOverrides` like `App.test.tsx` `safeLaunch`: unique `/tmp` `dataDir` (`/tmp/np-...-${crypto.randomUUID()}`), `nativeMediaSession: false`, `nativeLegacyImport: false`, `nativeDiagnostics: false`, `nativeOpenUrl: false`, `installLogging: false`, `nativeIntake: false`, `allowQuit: false`. Never pass `modules` stand-ins under `--target` (NSH rejects them with `ERR_NSH_TEST_UNSUPPORTED`) and never call `player-core` native module exports directly inside the `--target` test VM — read state via host-rendered `<Text>` selectors or keep that check pure headless.
>     - Never touch the user's real `settings.json`, `~/Library/Application Support` (NativePlayer or GridPlayer), real bookmarks, user files/videos, real Trash, or real `NSPasteboard.generalPasteboard()`. Any media playback in visual tests must be **silent** (`ao="null"`, volume `0`, `muted: "yes"` / mute toggle ON) using locally generated gitignored `testdata/` clips. `openUrl` must stay recorded-only (`app.openedUrls()` — never open a real browser); never broadcast global/hardware media keys to other apps; never call `Application.quit()`.
>     - Dispose every opened `App` handle with `try { await app.window("<id>").pressClose(); } catch { /* already closed */ } app.dispose();` in `finally` (note: `app.dispose()` alone only frees the test handle — `pressClose()` unmounts the window and runs component `cleanup` so `MediaSession`/`SettingsStore` handles release).
>     - After the run and before committing, verify **zero** leftover `*-macos-host` processes (inspect only executable basenames from `ps -Ao pid=,comm=` — never match `args` strings that self-match scripts), **zero** leftover test windows (read-only `CGWindowList` check), and clean `git status --porcelain` (`rm -f test-results.xml`). Then run the normal pure headless CI gate `./scripts/ci-verify.sh` (`OK`, zero warning lines, `scan` exit `0`) on the final code tree.
>   - **Real screenshots required, never fabricated**: committed PR visual evidence must come from real `app.screenshot(path)` captures, visually inspected by reading the image and checked with pixel statistics (e.g. luma / non-background bounds, no overlap at measured boundaries), optimized with `sips` to **≤1200 px** width, and committed under `docs/screenshots/<issue-or-pr-scope>/` in a **new directory or new filenames** so historical evidence screenshots are not silently overwritten. Appearance switching in cross-mode tests uses `setColorScheme` from `"nsh"` or pressing the app's own theme control (`label:Toggle color scheme`), never `open({ colorScheme })` (unsupported in cross-mode tests).
> - **Non-visual native AppKit verification stays on disposable cloud CI VMs by default**: `.github/workflows/native-cloud-test.yml` (`workflow_dispatch` ONLY — never triggers on `push`/`pull_request`, never part of required `check` so merges are never blocked by it) runs `nsh test --target macos --headless` on GitHub's `macos-15` runner and uploads test results/PNGs as artifacts. Orchestrator dispatches it ONLY when zero `check` runs are queued/running so it never competes for the account's macOS runner lane.
> - **Reviewer rule for visual evidence under this policy**: screenshots or pixel checks produced by a policy-compliant local non-headless visual-acceptance run (with the safety guardrails above and pure headless `ci-verify.sh` also green) are **first-class accepted visual evidence** — reviewers must **not** treat them as policy violations and must **not** demand deferral to `native-cloud` when real local visual evidence is already provided. Pure-headless tests must also cover the behavioral assertions (labels, visibility, disabled states, callback routing, token classes, and `testID` contracts) so GitHub's headless `check` remains sufficient to gate merges without `app.screenshot`.

### 4.1 Hierarchy and hard rules

1. **First priority — NSH's built-in `nsh test`**, run in **headless mode** by default:
   - **Pure headless engine** (`nsh test`, `nsh test <file>`, `nsh test --filter ...`, `nsh test --junit <file>`): runs with no windows, supports parallel files (`-j`), `modules` native-module stand-ins, `network` stubbing, manual `clock`, and Playwright-style selectors. This is the workhorse for unit, UI, dialog, menu, store, keymap, and state tests.
   - **Native off-screen host mode** (`nsh test --target macos --headless`): runs the **real AppKit development host with our real Rust crates**, with windows **kept off the screen** — per NSH 0.12.0 CLI: *nothing shows on the machine's screen and nothing the run started is left running after it*. Supports platform input, real platform dialogs (`app.dialogs()` / `onDialog`), real `app.screenshot(path)` screenshots, and real libmpv decode integration.
2. **Second priority — `e2e` framework** (`e2e` + `@e2e-dev/desktop`) for cross-feature end-to-end flows on a built `.app`.
3. **`agent-desktop` is strictly forbidden**: never use the `mcp__agent_desktop` tools, the `agent-desktop` CLI, `cliclick`, AppleScript GUI scripting, or physical mouse/keyboard automation for testing or verification. Do not mention or propose it in child prompts as an option.
4. Headless/off-screen verification **may run at any time without asking the user**, because it does not occupy the screen. Interactive foreground windows (`nsh run` left open, `nsh test --target macos --foreground`, or `e2e` `--headed` / `physicalInput: true`) are **not** part of routine verification — only run them if the user explicitly asks. Scoped local non-headless visual acceptance runs (`nsh test --target macos <single-visual-test-file>` without `--headless` and without `--foreground`) are permitted under the §4 visual-acceptance carve-out and its mandatory safety guardrails above.

### 4.2 NSH `nsh test` best practices (verified against `nsh 0.12.0`)

- **Faking native modules (headless-only)**: pass `modules` to `open`:
  ```tsx
  const saved: unknown[] = [];
  const app = await open("./App.tsx", {
    modules: {
      "player-core": {
        "Playlist.read": async (path: string) => ({ loaded_count: 2, videos: [] }),
        "Engine.getSnapshot": () => ({ /* stand-in snapshot */ }),
      },
    },
  });
  ```
  - Stand-in functions return Promises; stand-in values keep synchronous function shape when the real export is synchronous. Look up export/member key names in `.nsh/types`.
  - **`modules` is only supported in pure headless `nsh test`** — under `--target macos` NSH rejects it with `ERR_NSH_TEST_UNSUPPORTED`. Put shared cross-mode tests in files that do not pass `modules`, and pure headless tests with `modules` in dedicated `*.test.tsx` files run by default `nsh test`. Never pass unsupported `open` options on a target (use separate files or runtime target detection from documented options — prefer separate test files).
- **Manual clock for timers** (`open("./App.tsx", { clock: { time: new Date(...) } })`): use `await app.clock.runFor(ms)` / `fastForward(ms)` for overlay hide timeouts, fade durations, single-vs-double click timers, and spinner delay tests. Never use real `setTimeout` sleeps in tests.
- **Selectors and assertions**: use Playwright-style selectors (`id:`, `label:`, `role:`, `text:`, regex `text:/.../i`, `>>` child scope, `nth=`), `await app.press("...")` (second press within 500 ms simulates double click), `await app.waitFor(...)`, `app.shows(...)`, `app.texts()`, `app.openedUrls()`, `app.clipboard()`, and `expect(...)` (`toBe`, `toEqual`, `toContain`, `toMatchObject`, `rejects.toThrow`, etc. — full table in `docs/testing-and-trace.md`).
- **Dialogs**: `AlertDialog.show` tests use `app.onDialog((dialog) => "Save")`; assert both Cancel and confirm branches. Never rely only on checking that a heading rendered — press every Menu/Select/Switch/Slider/Dialog trigger and option by label and assert the outcome.
- **Native off-screen mode (`nsh test --target macos --headless`)**:
  - For tests that need native AppKit rendering and `app.screenshot(...)`, do not pass `modules`. Pure UI flows run against the real `player-core` with zero open sessions (mpv loads lazily — keep it that way so idle UI tests never load libmpv or play sound).
  - Automated decode/playback tests in this mode must use test media with audio disabled (`ao="null"` pre-initialize option or engine test audio-null config — never emit audible sound through speakers).
  - With `--target`, test files run sequentially — keep tests independent and clean up state per `open` (each `open` gets a fresh engine and fresh data directory).
  - Clipboard is served from the test's own clipboard buffer in target runs (does not overwrite the user's real clipboard); `openUrl` calls are recorded (`app.openedUrls()`) instead of opening browsers.
- **Rust tests**: `cargo test` inside `ext/player-core` covers pure logic with a fake mpv backend plus real-libmpv FFI integration tests (load libmpv dynamically, create handles with `ao="null"` for silent operation, free every resource). Note `nsh test` also runs `cargo test` of app Rust crates.

### 4.3 `e2e` (`@e2e-dev/desktop`) rules

- **Exact version pinning** (desktop support is experimental per package README): install `e2e` and `@e2e-dev/desktop` with **exact versions, no `^`** (`e2e@0.26.1`, `@e2e-dev/desktop@0.1.1` are the verified cached baseline on the dev machine; upgrading either requires a dedicated reviewed chore). Node on dev machine is `v26.15.1` (meets `>=24.8.0` requirement). Run via `npx e2e ...` (or `npx` from local `node_modules`); add `node_modules/` and `.e2e/` to `.gitignore`.
- **Coexistence with `nsh check`**: keep `e2e.config.ts` and `e2e/tests/*.e2e.ts` type-checked without breaking `nsh check` (configure `tsconfig.json` / test tsconfig `include`/`exclude` cleanly after inspecting `.nsh/tsconfig.json`; never use `@ts-ignore`).
- **Config & background behavior** (`e2e.config.ts`):
  - Use `desktop({ physicalInput: false })` — `physicalInput: false` is mandatory default. Never run with `--headed` unless the user explicitly asks. With `physicalInput: false`, `app.open()` launches the app in the background and actions use the Accessibility API and the app's own event queue, leaving the user's pointer and keyboard focus alone.
  - Target `app` config points to a built `.app` (`appPath`) or uses documented `app.command` launcher; pass an isolated `--user-data-dir` into a fresh temporary directory per test/fixture via `launchArguments` or launcher fixture so tests never read/write the developer's real app settings/bookmarks. Clean up temp dirs and quit the app after each test (`app.open()` / engine teardown handles quitting engine-launched copies; never touch user-opened copies).
  - `workers: 1` for desktop targets.
- **Permissions**: run `npx e2e doctor` before using the desktop engine locally. It checks the native driver, **Accessibility** and **Screen Recording** permissions for the host process launching e2e, and `appPath`. If permissions are missing, **ask the user once** to grant them in System Settings > Privacy & Security — never work around permission prompts with other tools. Do not put `e2e` desktop tests into required GitHub Actions branch-protection checks unless TCC permissions on the runner are proven reliable; keep required CI checks on `cargo test` + `nsh check` + `nsh build` + headless `nsh test` (and `nsh test --target macos --headless` once proven green on the runner).
- **Known `@e2e-dev/desktop` limits — design tests around them**:
  - **macOS application menu bar is not readable** in e2e desktop. Test menu structure in `nsh test` headless; in `e2e` trigger menu commands via keyboard shortcuts (`desktop.keyboard.press`) or verify enabled shortcut routing.
  - Unsupported APIs fail explicitly: `getByPlaceholder`, `toBeInViewport`, `toBeEmpty`, `blur`, `longPress`, `dragTo`, `setInputFiles`, tap `modifiers`, `selectOption({ index })` (select by label instead), `app.clearState()`, `app.back()`, `video: 'on'`. Use supported equivalents (e.g. `scrollUntilVisible` instead of `scrollTo(edge)`).
  - Use deterministic locators (`screen.getByRole(...)`, `getByLabel(...)`, `getByText(...)`, `getByTestId(...)` — `testID` maps to AppKit `AXIdentifier`) and `expect(...)` assertions. Do not require `agent.act` / LLM model keys for pass/fail test suites (agentic `e2e explore` is only for optional on-demand exploration when the user asks).
  - Follow the `e2e` skill test shape: one behavior per test, arrange → act → assert with all `expect`s at the end (use `.waitFor()` for mid-flow waits, never `sleep`), second-item rule for list mutations, every test passes standalone (`file:line`) twice in a row. On failure read `.e2e/results/<test>/trace.md` first.
  - When driving live via the `mcp__e2e` MCP (`open_session`), leave `headed` unset/`false`, pass explicit `config`/`target`, and always call `close_session` when done (never leave sessions open).

### 4.4 Visual evidence for PRs (off-screen by default, scoped non-headless for visual acceptance)

- Where an issue or SPEC asks for screenshots or visual checks (visual acceptance), capture them via `app.screenshot(path)` — **off-screen** in `nsh test --target macos --headless` (cloud `native-cloud` or owner-authorized local off-screen runs) **or, under the §4 visual-acceptance carve-out, via scoped local non-headless `nsh test --target macos <single-visual-test-file>` (without `--headless`, without `--foreground`) under the §4 guardrails**. Switch appearance through app theme `setColorScheme` from `"nsh"` or by pressing the app's theme control (`label:Toggle color scheme`), never via `open({ colorScheme })` in cross-mode tests.
- Commit 2–4 curated PNGs per visible-UI PR (optimized with `sips`, ≤1200 px wide) under `docs/screenshots/<issue-code>/` (new issue-specific directory — do not overwrite earlier issues' evidence files) and reference them with relative paths in PR `## Evidence`. Run the NSH Design Guides finishing checklist (radius, typography, spacing, alignment, color tokens, hover, pressed, states, motion) against these screenshots and `DESIGN.md` motion inventory, and verify spacing/separation numerically from pixels or layout geometry in addition to viewing the images.

### 4.5 Test media and Python golden parity

- Test video/audio clips are **generated locally** with `ffmpeg 9.1` by `scripts/make_test_media.sh` into gitignored `testdata/` (never commit video files). Small golden JSON/`.gpls`/`.plist` fixtures (<20 KB each) are committed under `tests/fixtures/`.
- Upstream GridPlayer parity source is cloned into **`.cache/gridplayer-upstream`** (gitignored, persistent across reboots unlike `/tmp`), pinned to commit `0d395209d6a59a98c64019ab0fbe92d147602f83` (recorded in `scripts/parity/baseline.json`).
- Python parity scripts run via `uv` (`0.14.0` installed) in **isolated temporary environments** (`uv run --isolated` or explicit temp venv with pinned `pydantic`/`pydantic-extra-types`/`PyQt6`/`PySide6` as needed). Always set `HOME` to a temp dir, `QT_QPA_PLATFORM=offscreen`, and a temporary `--user-data-dir` — **never read or write the user's real `~/Library/Preferences` or real `QSettings` files** (legacy importer tests read only copied fixtures). Never install Python packages into system/global Python.

## 5. NSH and libmpv Coding Standards (Non-Negotiables)

Agents writing NSH code must read and follow:
- `~/.agents/skills/nsh/SKILL.md`, its `references/coding-guides.md`, `references/tsx.md` (and `references/mixed.md` for Rust↔TS bridge), plus the `nsh-design-guides` skill before designing/changing visible UI. If `nsh-longbridge` is adopted (decision gate at P2.2), read and follow its skill and MCP rules (`get_rules`, `get_component`, `check_usage`).

Core rules summary (full text in those files governs):

- **API lookup**: verify every TSX element/prop in `.nsh/types` and Rust builder/method in matching `nsh-*` crate source. Never invent props, never silence errors with `as never`/`as any`/`@ts-ignore`. Never edit `.nsh/types` by hand. Do not patch `~/.cargo` registry or `~/.nsh/builds` sources to make a build pass — fix in our app, or report NSH upstream defects with minimal repro.
- **Version pinning**: NSH stays pinned at the project version (`0.12.0` baseline). `nsh-core`, `nsh-base`, `nsh-gpu`, and target-only `nsh-platform-macos` (`default-features = false`) must match exact version/source. No mid-phase NSH upgrades; upgrades are separate reviewed chores after reading all breaking changes at `https://nsh.dev/releases/upgrade`.
- **Reactivity**: components run once; only bindings that read changed signals re-run. Do not destructure props; read in JSX or closures. Context `use`/`Context()` reads once (provide a signal for dynamic values). One owner per state — playback and persisted settings owned by Rust `OnceLock` engine singleton (`#[module]` functions, `Signal` accessors acquired once at module/store scope, not in render bodies). Copy `Signal` values into TSX mirror signals only via listeners/accessors.
- **Handlers and props**: events take one object argument; system decisions (`closeOnEscape`, `popOnBack`, `disabled`) are props set up front, never callback return values. Controlled Dialog `open` kept in sync in `onOpenChange`.
- **Styling and `ui` layer**: semantic theme tokens only (`bg-primary`, `text-muted-foreground`, etc., roles defined in theme file first); no raw hex/RGB/HSL or palette classes in presentation code. Features import from `src/ui/` (or `nsh-longbridge` if adopted), never raw `nsh/base` controls. Every `nsh/base` part (`trackClass`, `thumbClass`, `popupClass`) styled or invisible controls result. Single SVG icon family via `ui` `Icon` — no emoji or text glyph icons (`▶`, `✕`). Monochrome SVG icon source files may use black/`currentColor` fill/stroke as **tint masks** (rendered color must always come from semantic `tintColor`/token bindings, never from presentation hex classes).
- **Design and motion**: `DESIGN.md` holds tokens, motion tokens, and each screen's motion inventory **before** screen code. Each motion line verified and reported. Respect `reduceMotion`. Semantic controls (`Select`, `Menu`, `Dialog`, `Command`) for focus/keyboard/accessibility. Every control works by keyboard with visible focus (`focus-visible:`) and role/name (`accessibilityLabel` required on icon-only buttons and unlabeled switches/selects).
- **Lists and forms**: `List` virtualized for collections that can grow (cells keep no local signal state; state keyed by item id in data). `Field` for labelled form inputs; visible labels match `accessibilityLabel`; validation on submit, errors linked via `accessibilityDescribedBy`; `onChange` payloads destructured per component type (`({ value })`, `({ checked })`).
- **Verification loop before done**: run `nsh check`, `nsh build`, `nsh test` (plus any further modes required by §4 policy for the scope — pure headless locally by default, `nsh test --target macos --headless` on `native-cloud`, scoped non-headless visual acceptance under the §4 carve-out — and `npx e2e list`/scoped `e2e` where applicable), and `cargo test` in `ext/player-core`. All must pass with zero new warnings (treat `nsh build` warnings as findings). Never leave `nsh run` processes or test apps running after finishing.

### libmpv-specific rules

- Dynamic loading via `libloading` only (never link-time `-lmpv`), with bundle `Contents/Frameworks/libmpv.2.dylib` first in release and Homebrew fallback for dev. Minimum client API 2.2 checked.
- One session lock per `PlayerSession`; acquire lock and check `is_closing` under it before any handle access. Never call mpv from inside `mpv_set_wakeup_callback` or render update callback (signal flags/condvars only). Never call blocking mpv/disk functions on the main thread or QuickJS thread.
- Free every `mpv_node` (`mpv_free_node_contents`) and string (`mpv_free`) via RAII; never leak handles/render contexts across 100-cycle open/close tests.
- Follow SPEC §7.4 SW format rule (`bgra` with zimg / `bgr0` without zimg + shader forces alpha = 1.0, 256-byte `write_texture` stride alignment), §7.3 close order (stop drawing → free render context on render thread → `mpv_terminate_destroy` on background thread with bounded timeout), §8.4 subtitle-safe turn/flip via `vf` before OSD on SW path, and `skip_rendering = 1` for hidden cells. Note `Application.on("quit")` listeners are bounded to 200 ms total — keep quit handlers non-blocking.

## 6. Safety and Environment Guardrails

- **Never run `sudo`** and never install or upgrade global tools without explicit user permission (`brew install/uninstall`, `npm i -g`, global rustup/cargo config changes). Already installed and usable without asking: `nsh` (0.12.0), `cargo`/`rustc`, `uv` (0.14.0), `ffmpeg` (9.1), `mpv`/Homebrew `libmpv` (0.42.0), `gh`, `ocr` (v1.15.1), `node`/`npm`, `bun`, `git`.
- **Filesystem boundaries**: child agents write only inside their assigned worktree, `/tmp` files for their own task, and worktree-local ignored directories. Do not modify `/tmp/gridplayer-inspect`, main checkout (during parallel work), or user directories outside explicit test temp folders. Clean up temporary diff/scratch files.
- **User data protection**: tests never touch the user's real `QSettings`, `~/Library/Preferences/vzhd1701.*`, `~/Library/Application Support` for real GridPlayer/NativePlayer profiles, or user's real clipboard — use isolated data dirs (`--user-data-dir` / fresh `open` data dir). App file deletion uses macOS Trash via `NSFileManager.trashItemAtURL:` only (never `std::fs::remove_file` on user media).
- **Git and secrets**: never force-push, never rewrite `main` history, never bypass branch protection, never commit secrets, Apple IDs/certificates/`.p12`/`.p8` keys, `packaging/.env`, or API tokens. `.e2e/`, `.nsh/`, `target/`, `node_modules/`, `testdata/`, and `.cache/` stay gitignored.
- **Upstream attribution & GPL**: preserve `LICENSE` and copyright attribution comments on code/algorithms/models ported from `vzhd1701/gridplayer` (GPL-3.0-or-later).

## 7. Local Upstream and Reference Paths

- Project main checkout: `/Users/hwj/Desktop/SI/NativePlayer`
- Upstream GridPlayer checkout for reading (read-only; pin tests to SHA `0d395209d6a59a98c64019ab0fbe92d147602f83`): `/tmp/gridplayer-inspect` when present, else `.cache/gridplayer-upstream` cloned from `https://github.com/vzhd1701/gridplayer`.
- NSH local skill references: `/Users/hwj/.agents/skills/nsh/references/`
- `open-code-review-delegate` skill: `/Users/hwj/.agents/skills/open-code-review-delegate/SKILL.md`
- `pr` skill (PR body format): `/Users/hwj/.agents/skills/pr/SKILL.md`
- `rex-subagent` skill: `/Users/hwj/.pi/agent/git/github.com/Wade11s/pi-rex-subagent/skills/rex-subagent/SKILL.md`
- `e2e` package local docs (once installed in project use project `node_modules/e2e/docs/`): `docs/desktop.mdx`, `skills/e2e/SKILL.md` and `skills/e2e/references/`
