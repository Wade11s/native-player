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
| `App.test.tsx` | `nsh test` **and** `nsh test --target macos --headless` | Rendering, the Rust version string, theme toggle, `ui` Switch/Slider interaction, reduced motion, and off-screen light + dark screenshots through the app's own toggle (real pixels on the target; headless skips the capture — it draws nothing) |
| `App.stubs.test.tsx` | `nsh test` only (skips itself on a target) | `open`'s `modules` stand-ins replacing `PlayerCore.version` |
| `src/ui/gallery.test.tsx` | both modes | The whole `src/ui` layer via the gallery: reactive Button variant / Icon tone restyling after mount, Select open/choose, Dialog open/cancel/Escape/confirm, Field edit/submit with object payloads |
| `MpvLibrary.test.tsx` | `nsh test` (asserts); `nsh test --target macos --headless` (skips the module calls — native module functions are only callable from a test file in a headless run) | The `player-core` libmpv diagnostics module across the Rust → TSX bridge: required client API, `locate()` and `probe()` status shape and consistency, with or without libmpv installed |

**Never switch the macOS system appearance in tests**: `open`'s `colorScheme`
option and `app.setColorScheme` change the OS appearance on a target; the
tests use the app's own toggle (`setColorScheme` from `nsh` is surface-local)
instead. `reducedMotion` in `open` is an app-engine launch option and safe.

**Overlays on a real host show asynchronously**: a `Select` popup (or any
overlay window) is a platform window of its own, and the trigger's press
step can resolve before its rows are on screen. Always `app.waitFor` an
option's text before pressing it (with an explicit `timeout` — a real host
under load can take seconds), the pattern every later issue's Selects
(`Settings`, `Parameters`) should follow. The `nsh/base` `Select` renders
its rows as ordinary views (reachable by `text:`/`label:`), so no special
step is needed once it is shown; on macOS its popup opens with the chosen
row over the trigger (`cover` default), matching the system's pop-up
buttons.

`open`'s `modules` stand-ins are **headless-only**: under `--target` the
option is rejected with `ERR_NSH_TEST_UNSUPPORTED`, which
`App.stubs.test.tsx` catches to skip itself. Keep it that way: files that
pass `modules` must self-skip under a target; files that must pass on both
modes never pass `modules`. Tests in both files open the app as a desktop
(`platform: "macos"`, `width`, `height`), which every desktop target honors.

Under `nsh test --target macos --headless` the windows stay off the screen
and nothing the run started is left running after it. Smoke screenshots the
tests write go to gitignored `.nsh/` (`p0.1-light.png`, `p0.1-dark.png`);
curated screenshots for PRs are copied (resized ≤ 1600 px wide with `sips`)
into `docs/screenshots/p0.1/` and committed.

## libmpv (playback engine)

The engine is libmpv loaded at runtime; the crate **never** links it
(`ext/player-core` has no `build.rs` and no `#[link]`), so `cargo test` and CI
run on machines without mpv. See
[`docs/decisions/0000-libmpv-dynamic-loading.md`](decisions/0000-libmpv-dynamic-loading.md).

- **Search order** (SPEC §7.1): `NATIVEPLAYER_LIBMPV` → the bundle's
  `Contents/Frameworks/libmpv.2.dylib` → `/opt/homebrew/lib` →
  `/usr/local/lib` → `libmpv.2.dylib` by `dlopen` search.
- **`NATIVEPLAYER_LIBMPV` is authoritative**: when it is set but missing or
  unloadable, loading fails with a structured error naming that path and does
  **not** fall back to Homebrew. Example (all real-libmpv tests then self-skip
  with the structured error printed):

  ```sh
  NATIVEPLAYER_LIBMPV=/nonexistent/libmpv.2.dylib \
      cargo test --manifest-path ext/player-core/Cargo.toml --test mpv_ffi -- --nocapture
  ```

- **Tests**: `ext/player-core/tests/mpv_ffi.rs` exercises the real library
  (versions, 50 create/destroy cycles, async command round-trip, property
  observation, a software render pass) and **self-skips** when the default
  search finds no libmpv — but fails loudly on a machine that has libmpv
  installed and cannot load it. Every handle is created with `ao=null`, so the
  suite is silent by construction.
- **C ABI ground truth**: `scripts/verify_mpv_ffi_layout.sh` compiles
  `scripts/mpv-abi-probe.c` against the installed headers and writes
  `ext/player-core/tests/fixtures/mpv_abi_layout.json` (struct
  sizes/alignments/offsets, enum constants, primitive sizes). `cargo test`
  checks the Rust bindings against that committed fixture, so CI needs neither
  Homebrew nor the headers. After a libmpv upgrade:

  ```sh
  ./scripts/verify_mpv_ffi_layout.sh          # regenerate + commit the fixture
  ./scripts/verify_mpv_ffi_layout.sh --check  # fails when it is stale
  ```

## Video `gpuView` bridge (P0.3)

`ext/player-core/src/render/` renders libmpv's software frames into NSH
`gpuView` (wgpu) surfaces; the measured results and the mounting decision are
in [`docs/spike/p0.3-render-benchmark.md`](spike/p0.3-render-benchmark.md) and
[`docs/decisions/0001-gpuview-video-mounting.md`](decisions/0001-gpuview-video-mounting.md).

- **Renderer**: registered in `lib.rs` as `registry.gpu_renderer("nativeplayer/video", …)`.
  TSX declares it with `gpuView("nativeplayer/video", { props: ["sourceId", "cells", "visible"] })`:
  one view per cell (`sourceId`), or one view for a whole grid (`cells`, a
  `[{ id, x, y, w, h }]` array of `0..1` rectangles).
- **Sources are module owned** (`VideoGrid` module / `SourceRegistry`): opening
  a source creates one mpv core with two threads (one `mpv_wait_event` thread,
  one render worker that owns the `mpv_render_context`); a view mount only
  attaches a `GpuWaker`. Closing frees the render context on the render worker,
  then terminates the core on a background thread with a 5 s bound.
- **Tests**: `cargo test` covers the pure parts (stride/format/quad math, the
  frame ring, option sets, the quiet-period rule) with no GPU and no libmpv, so
  CI stays green without either.
- **Benchmark and soak** (dev machine only, never CI):

  ```sh
  ./scripts/make_test_media.sh 16 30            # gitignored testdata/clip-*.mp4
  ./scripts/bench_render.sh                     # 1/4/9/16 × per-cell/shared
  NATIVEPLAYER_SOAK=1 nsh test bench/soak.test.tsx --target macos --headless
  ```

  `bench/RenderBenchApp.tsx` is an entry, not a `*.test.tsx`, so the default
  `nsh test` never decodes video. `bench/soak.test.tsx` is a test file but
  returns immediately unless the app reports `soak:on` (from
  `NATIVEPLAYER_SOAK=1` via `VideoGrid.benchPlan()`). Both run off screen in the
  native host.

## Project layout

```text
App.tsx              the entry (mount, window, error boundary, shell)
nsh.json            manifest: id, window, theme, fileTypes, dependencies
theme.json          semantic tokens (cssVars: theme/light/dark) — see DESIGN.md
tsconfig.json       extends the generated .nsh/tsconfig.json
src/ui/             the app's styled layer over nsh/base (Button, Switch, …)
src/assets/icons/   the single SVG icon family
ext/player-core/    the Rust nshm crate (#[native_module("player-core")])
ext/player-core/src/render/   libmpv SW frames → gpuView (wgpu) bridge
bench/              the P0.3 benchmark entry and its soak test (not CI)
```

Design standards, semantic tokens and the per-screen motion inventories live
in [`DESIGN.md`](DESIGN.md); the product/engineering specification in
[`SPEC.md`](SPEC.md).

## CI

`.github/workflows/ci.yml` runs one job (`check`) on an arm64 `macos-15`
runner on every pull request and push to `main`. It installs `nsh` 0.10.1
from the upstream release archive (asserting both `uname -m` = `arm64` and
the version), restores the `CARGO_TARGET_DIR` cache (the NSH host builds),
and runs everything through `scripts/ci-verify.sh` — which runs `nsh check`,
`nsh build`, headless `nsh test --junit test-results.xml`, and
`cargo test --locked`, and **fails on any warning** those tools print
(they exit 0 on warnings themselves). Its `scan` mode exists for
self-testing the warning matcher:

```sh
./scripts/ci-verify.sh            # the full CI run, locally
./scripts/ci-verify.sh scan FILE  # only scan FILE for warning lines
```
