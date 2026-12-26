#!/usr/bin/env bash
# The P2.8 hardware-decoding benchmark driver (issue #23, SPEC §13.2).
#
# Two halves, on purpose:
#
# 1. **Off-screen, silent, headless** — the numbers this repository can measure
#    on any Mac (and in CI) without a window, a display link or a user's
#    pointer: `cargo test --release --test hwdec_real_session` with the app's own
#    playback options, `ao=null`, and libmpv's software renderer into memory.
#    That is what `--run` executes, and `scripts/bench_hwdec_aggregate.py` turns
#    its `CPU TABLE` / `CHURN` lines into the Markdown table.
# 2. **Windowed release grid** — the 1/9/16 × 1080p30 and 4 × 4K30 rows the
#    issue asks for. Those need a real `gpuView` on a display and a release
#    build with the window frontmost; they are **deferred to the native-cloud
#    workflow** (AGENTS.md §4's local-Mac rule) and this script only prints the
#    exact commands, never runs them.
#
# The default is `--plan`: it prints the whole matrix and every command, spawns
# nothing and writes nothing. `--run` requires the explicit flag, refuses under
# a headless CI policy and needs `ALLOW_NATIVE_RUN=1` for the (nonexistent
# here) windowed step — so a stray invocation can never open a window on a
# developer's machine.
#
# Usage:
#   ./scripts/bench_playback.sh              # the plan (same as --plan)
#   ./scripts/bench_playback.sh --plan       # the plan
#   ./scripts/bench_playback.sh --media      # only generate the clips
#   ./scripts/bench_playback.sh --run        # generate + measure off screen
#   ./scripts/bench_playback.sh --help
set -euo pipefail

cd "$(dirname "$0")/.."

media_dir="${NATIVEPLAYER_BENCH_DIR:-/tmp/nativeplayer-bench-media}"
results_dir="${NATIVEPLAYER_BENCH_RESULTS:-/tmp/nativeplayer-bench-results}"
mode="plan"

usage() {
    cat <<'EOF'
usage: bench_playback.sh [--plan | --media | --run] [--help]

  --plan   Print the benchmark matrix, the exact media-generation commands and
           the exact measurement commands. Spawns nothing (the default).
  --media  Generate the benchmark clips with ffmpeg into
           ${NATIVEPLAYER_BENCH_DIR:-/tmp/nativeplayer-bench-media}.
  --run    Generate the clips, run the off-screen silent measurement in a
           release build, aggregate the results into ${NATIVEPLAYER_BENCH_RESULTS}
           and print the Markdown table. Never opens a window.

Environment:
  NATIVEPLAYER_BENCH_DIR      where the clips go (default /tmp/nativeplayer-bench-media)
  NATIVEPLAYER_BENCH_RESULTS  where the results go (default /tmp/nativeplayer-bench-results)
  NATIVEPLAYER_BENCH_DRY_RUN  "1" forces --plan
  NATIVEPLAYER_HEADLESS_POLICY "1" refuses --run (set by headless CI wrappers)
  ALLOW_NATIVE_RUN            "1" is required for the deferred windowed step
EOF
}

plan() {
    cat <<EOF
NativePlayer P2.8 hardware-decoding benchmark plan (nothing is executed here)

Build (release: a debug build's wgpu/shader work makes every CPU number
unrepresentative — see docs/benchmarks/p2.8-hardware-decoding.md):
  nsh build --release
  cargo build --release --locked --manifest-path ext/player-core/Cargo.toml

Media (generated with ffmpeg, gitignored, ${media_dir}):
  ffmpeg -hide_banner -y -f lavfi -i testsrc2=size=1920x1080:rate=30 -t 60 \\
         -c:v libx264 -preset veryfast -b:v 8M -pix_fmt yuv420p \\
         ${media_dir}/1080p30-01..16.mp4
  ffmpeg -hide_banner -y -f lavfi -i testsrc2=size=3840x2160:rate=30 -t 60 \\
         -c:v libx265 -preset veryfast -b:v 20M -pix_fmt yuv420p10le -tag:v hvc1 \\
         ${media_dir}/2160p30-01..04.mp4
  (each clip gets one audio stream so the grid behaves like a real playlist)

Measured off screen, silently, headless (this repository can run it anywhere;
the probe itself runs both decode modes, 1 and 4 streams):
  cargo test --release --locked --manifest-path ext/player-core/Cargo.toml \\
    --test hwdec_real_session -- --nocapture --test-threads=1

Matrix (decode_mode × grid × resolution × streams):

  | grid        | streams | resolution | decode_mode      | hwdec value        |
  |-------------|---------|------------|------------------|--------------------|
  | single      | 1       | 1920x1080  | software         | no                 |
  | single      | 1       | 1920x1080  | auto             | videotoolbox-copy  |
  | 3x3         | 9       | 1920x1080  | software         | no                 |
  | 3x3         | 9       | 1920x1080  | auto             | videotoolbox-copy  |
  | 4x4         | 16      | 1920x1080  | software         | no                 |
  | 4x4         | 16      | 1920x1080  | auto             | videotoolbox-copy  |
  | 2x2         | 4       | 3840x2160  | software         | no                 |
  | 2x2         | 4       | 3840x2160  | auto             | videotoolbox-copy  |

Deferred to native-cloud (windowed release runs, NOT executed by this script):
  nsh run --target macos --release   # 60 s per configuration, then read the
                                     # process %CPU/RSS and mpv's time-pos slope
  Target: >= 40 % lower process CPU at 9 x 1080p30 with decode_mode=auto.
  Also deferred: the tear-free drag check and the light/dark screenshots.

Aggregation:
  python3 scripts/bench_hwdec_aggregate.py --self-test
  python3 scripts/bench_hwdec_aggregate.py --input ${results_dir}/samples.json \\
      --format md
EOF
}

require_tool() {
    command -v "$1" >/dev/null 2>&1 || {
        echo "error: $1 is not on PATH" >&2
        exit 1
    }
}

encoder_available() {
    ffmpeg -hide_banner -encoders 2>/dev/null | grep -q " $1 "
}

generate_media() {
    require_tool ffmpeg
    mkdir -p "$media_dir"

    local encoder="libx264"
    encoder_available libx264 || encoder="mpeg4"

    local index
    for index in $(seq 1 16); do
        local clip
        clip="$(printf '%s/1080p30-%02d.mp4' "$media_dir" "$index")"
        if [ -f "$clip" ]; then
            echo "keep  $clip"
            continue
        fi
        local hue=$((index * 22))
        if [ "$encoder" = "libx264" ]; then
            ffmpeg -hide_banner -loglevel error -y \
                -f lavfi -i "testsrc2=size=1920x1080:rate=30" \
                -f lavfi -i "anullsrc=channel_layout=stereo:sample_rate=48000" \
                -t 60 -vf "hue=h=$hue" \
                -c:v libx264 -preset veryfast -b:v 8M -pix_fmt yuv420p -g 60 \
                -c:a aac -b:a 64k -shortest -movflags +faststart "$clip"
        else
            ffmpeg -hide_banner -loglevel error -y \
                -f lavfi -i "testsrc2=size=1920x1080:rate=30" \
                -f lavfi -i "anullsrc=channel_layout=stereo:sample_rate=48000" \
                -t 60 -vf "hue=h=$hue" \
                -c:v mpeg4 -q:v 5 -pix_fmt yuv420p -g 60 \
                -c:a aac -b:a 64k -shortest -movflags +faststart "$clip"
        fi
        echo "made  $clip"
    done

    local hevc="libx265"
    if ! encoder_available libx265; then
        echo "error: no HEVC encoder (libx265 or hevc_videotoolbox) for the 4K rows" >&2
        exit 1
    fi
    for index in $(seq 1 4); do
        local clip
        clip="$(printf '%s/2160p30-%02d.mp4' "$media_dir" "$index")"
        if [ -f "$clip" ]; then
            echo "keep  $clip"
            continue
        fi
        ffmpeg -hide_banner -loglevel error -y \
            -f lavfi -i "testsrc2=size=3840x2160:rate=30" \
            -f lavfi -i "anullsrc=channel_layout=stereo:sample_rate=48000" \
            -t 30 \
            -c:v "$hevc" -preset veryfast -b:v 20M -pix_fmt yuv420p10le -tag:v hvc1 \
            -c:a aac -b:a 64k -shortest -movflags +faststart "$clip"
        echo "made  $clip"
    done
}

run_headless() {
    if [ "${NATIVEPLAYER_HEADLESS_POLICY:-0}" = "1" ]; then
        echo "error: --run refuses under NATIVEPLAYER_HEADLESS_POLICY=1" >&2
        exit 1
    fi
    if [ "${NATIVEPLAYER_BENCH_DRY_RUN:-0}" = "1" ]; then
        echo "error: --run refuses under NATIVEPLAYER_BENCH_DRY_RUN=1 (use --plan)" >&2
        exit 1
    fi
    require_tool cargo
    require_tool ps
    generate_media
    mkdir -p "$results_dir"
    local log="$results_dir/hwdec_real_session.log"
    echo "measuring off screen (release, silent, no window) -> $log"
    # The windowed part is deferred and deliberately not run here.
    if [ "${ALLOW_NATIVE_RUN:-0}" != "1" ]; then
        echo "note: the windowed grid rows are deferred (set ALLOW_NATIVE_RUN=1 to"
        echo "      be told the exact commands; this script never opens a window)."
    fi
    cargo test --release --locked --manifest-path ext/player-core/Cargo.toml \
        --test hwdec_real_session -- --nocapture --test-threads=1 2>&1 | tee "$log"
    python3 scripts/bench_hwdec_aggregate.py \
        --from-test-log "$log" --format md --json-out "$results_dir/samples.json"
}

while [ $# -gt 0 ]; do
    case "$1" in
        --plan) mode="plan" ;;
        --media) mode="media" ;;
        --run) mode="run" ;;
        --help | -h) usage; exit 0 ;;
        *)
            echo "error: unknown argument $1" >&2
            usage >&2
            exit 2
            ;;
    esac
    shift
done

if [ "${NATIVEPLAYER_BENCH_DRY_RUN:-0}" = "1" ]; then
    mode="plan"
fi

case "$mode" in
    plan) plan ;;
    media) generate_media ;;
    run) run_headless ;;
esac
