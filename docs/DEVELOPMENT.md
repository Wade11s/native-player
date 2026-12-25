# Development Guide

NativePlayer is a Native Shell (NSH) **mixed-mode** app: TSX screens
(`App.tsx`, `src/`) over the Rust nshm crate `ext/player-core`, imported by
the bare specifier `player-core`. All commands run from the repository root.

Toolchain baseline (pinned; see `AGENTS.md` §5 before upgrading anything):

- `nsh` **0.10.1** (`nsh --version`)
- Rust stable; `nsh-core`/`nsh-base` **0.10.1**, target-only
  `nsh-platform-macos` **=0.10.1** (must match `nsh-core`)

## The local loop

```sh
nsh check       # cargo check --all-targets, then tsc against .nsh/types
nsh build       # bundles; every warning is a finding (unknown classes, …)
nsh test        # cargo test of the app crates, then *.test.tsx headless
nsh test --target macos --headless   # the real AppKit host, off-screen
nsh run         # this machine's backend (AppKit); interactive, never in CI
cargo test --manifest-path ext/player-core/Cargo.toml   # crate unit tests
```

- **The first Rust build takes minutes** (NSH hosts are compiled and linked
  with the crate); later runs reuse the cached build.
- `nsh check` and `nsh build` catch different problems (`nsh check` is the
  only type check; `nsh build` sees what only the bundler knows). Run both.
- `.nsh/` (generated types, runner sources, default output) and `target/`
  are gitignored; never commit them.

## Test files and their modes

| File | Runs under | What it covers |
|---|---|---|
| `App.test.tsx` | `nsh test` **and** `nsh test --target macos --headless` | Rendering, the Rust version string, theme toggle, `ui` Switch/Slider interaction, an off-screen screenshot (real pixels on the target) |
| `App.stubs.test.tsx` | `nsh test` only (skips itself on a target) | `open`'s `modules` stand-ins replacing `PlayerCore.version` |

`open`'s `modules` stand-ins are **headless-only**: under `--target` the
option is rejected with `ERR_NSH_TEST_UNSUPPORTED`, which
`App.stubs.test.tsx` catches to skip itself. Keep it that way: files that
pass `modules` must self-skip under a target; files that must pass on both
modes never pass `modules`. Tests in both files open the app as a desktop
(`platform: "macos"`, `width`, `height`), which every desktop target honors.

Under `nsh test --target macos --headless` the windows stay off the screen
and nothing the run started is left running after it. Screenshots written by
tests go to gitignored `testdata/screenshots/`.

## Project layout

```text
App.tsx              the entry (mount, window, error boundary, shell)
nsh.json            manifest: id, window, theme, fileTypes, dependencies
theme.json          semantic tokens (cssVars: theme/light/dark) — see DESIGN.md
tsconfig.json       extends the generated .nsh/tsconfig.json
src/ui/             the app's styled layer over nsh/base (Button, Switch, …)
src/assets/icons/   the single SVG icon family
ext/player-core/    the Rust nshm crate (#[native_module("player-core")])
```

Design standards, semantic tokens and the per-screen motion inventories live
in [`DESIGN.md`](DESIGN.md); the product/engineering specification in
[`SPEC.md`](SPEC.md).

## CI

`.github/workflows/ci.yml` runs one job (`check`) on `macos-14` on every pull
request and push to `main`: it installs `nsh` 0.10.1 from the upstream
release archive (asserting the version), then runs `nsh check`, `nsh build`,
headless `nsh test --junit test-results.xml`, and the crate's `cargo test`.
