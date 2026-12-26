# Scenario — hardware decoding and Reload All (P2.8, issue #23)

What a human (or the native-cloud workflow) walks through to accept the
hardware-decoding path. The automated halves live in
`ext/player-core/tests/hwdec_*` and `src/features/decoding/Decoding.test.tsx`;
this file is the part that needs a display and real files, and it says exactly
which rows are **N** (native-cloud only, not runnable on the development Mac
under AGENTS.md §4's local rule).

Setup: a release build (`nsh build --release`), the benchmark clips from
`./scripts/bench_playback.sh --media`, and a clean `--user-data-dir` (never the
developer's real settings).

## 1. Decode Mode and the decoder row

| step | expected | local | native-cloud |
| --- | --- | --- | --- |
| Open Settings → Playback/Decoding | "Decode Mode: Auto" with "Hardware & software decoding (VideoToolbox)" | headless test | **N** |
| Play one 1080p H.264 file, `decode_mode = auto` | the decoder row shows `videotoolbox-copy`; `hwdec-current` never `videotoolbox` | `cargo test --test hwdec_real_session copy_back_*` | **N** |
| Switch to "Software" | the row shows `no` for files opened afterwards | headless test | **N** |
| Play a file VideoToolbox cannot decode (FFV1) | one non-blocking notice ("… software decoding"), video keeps playing, no black screen and no hang | `cargo test --test hwdec_real_session an_unsupported_codec_*` | **N** |

## 2. Reload All preserves the cells

| step | expected | local | native-cloud |
| --- | --- | --- | --- |
| With 3 cells playing (one paused, one looping, one 1.25×), switch the mode and press **Reload All** | every cell keeps its file; position within 0.5 s; the paused one stays paused; volume, cap, mute, rate, loop and the picture's aspect all unchanged | headless test (`src/features/decoding/Decoding.test.tsx`) + `cargo test --test hwdec_policy` | **N** |
| Press it again mid-reload | the button is disabled while a run is in flight; the status line says how many cells are still loading; nothing is closed | headless test | **N** |
| Drag a cell divider during playback on the copy-back path | no tearing or flicker | — | **N** (visual, deferred) |
| Take light and dark screenshots of the section | tokens only, no raw colours | — | **N** (deferred) |

## 3. Hidden cells and resume

| step | expected | local | native-cloud |
| --- | --- | --- | --- |
| Hide a cell playing on the copy-back path (switch to another tab/cell) | the cell keeps draining frames (`skip_rendering`) without stalling audio; showing it again resumes drawing at once | `cargo test --test windowing_hidden_cells` (the SW drain path the decode mode does not change) | **N** |
| Bring the window back | no burst of stale frames, position continuous | — | **N** |

## 4. Colour channels (the issue's BGRA question)

| step | expected | local | native-cloud |
| --- | --- | --- | --- |
| Play a red-left/blue-right clip with `decode_mode = software`, then `auto` | red stays red, blue stays blue in both | `cargo test --test hwdec_real_session the_bgra_channel_order_*` (measures the renderer's own BGRA bytes: (254, 0, 0) and (0, 0, 255) on both paths) | **N** (visual confirmation) |

## 5. Memory over churn

| step | expected | local | native-cloud |
| --- | --- | --- | --- |
| Add and close 100 videos (copy-back path) | RSS returns near the baseline: the test prints `CHURN RSS baseline_mb/final_mb/delta_mb` and the measured delta is a few MB, never GB | `cargo test --test hwdec_real_session a_hundred_open_close_*` | **N** (with the real window) |

## 6. Grid load (the issue's target)

| step | expected | local | native-cloud |
| --- | --- | --- | --- |
| 9 × 1080p30, `auto` vs `software`, 60 s each, release, window frontmost | ≥ 40 % lower process CPU with `auto`, measured playback rate within 1 % of real time, no dropped-frame growth | — | **N** (deferred: to be measured on native-cloud release runs) |
| 16 × 1080p30 and 4 × 4K30 | recorded, no target; 4K copy-back is budgeted to 2 cells | — | **N** (deferred) |

Every **N** row is deferred to the native-cloud workflow and is not claimed as
verified by this repository.
