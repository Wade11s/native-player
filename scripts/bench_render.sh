#!/usr/bin/env bash
# The P0.3 multi-instance render benchmark: local 1080p30 clips decoded by
# libmpv's software renderer into NSH `gpuView` (wgpu) surfaces, measured for
# both mounting strategies the issue asks about.
#
# This script is NOT part of CI (`./scripts/ci-verify.sh` never calls it): it
# needs Homebrew libmpv, a GPU, local video files and a few minutes.
#
# What it runs per configuration, off screen (`--headless`: the AppKit window
# is real but never reaches the screen, and no host is left running):
#
#   nsh test bench/RenderBenchApp.tsx --target macos --headless
#
# with steps on stdin that start a configuration, wait for the app's
# `RESULT {...}` line (mode, cells, per-stream fps, `time-pos` advance and the
# process's own CPU time) and take a screenshot, while this script samples the
# host's RSS once a second.
#
# Usage:
#   ./scripts/bench_render.sh                     # 1/4/9/16 × per-cell/shared
#   ./scripts/bench_render.sh --duration 20       # a 20 s measured window
#   ./scripts/bench_render.sh --counts 4,16       # a subset
#   ./scripts/bench_render.sh --modes per-cell
#
# Results: `.nsh/bench/results.jsonl` (one RESULT object per line),
# `.nsh/bench/<mode>-<cells>.png` screenshots and `.nsh/bench/<mode>-<cells>.log`
# full transcripts. Nothing here is committed except the report written by hand
# into `docs/spike/p0.3-render-benchmark.md`.
set -euo pipefail

cd "$(dirname "$0")/.."

duration_s=15
counts="1,4,9,16"
modes="per-cell,shared"
out_dir=".nsh/bench"
entry="bench/RenderBenchApp.tsx"

while [ $# -gt 0 ]; do
    case "$1" in
    --duration)
        duration_s="$2"
        shift 2
        ;;
    --counts)
        counts="$2"
        shift 2
        ;;
    --modes)
        modes="$2"
        shift 2
        ;;
    -h|--help)
        sed -n '2,30p' "$0"
        exit 0
        ;;
    *)
        echo "unknown argument: $1" >&2
        exit 2
        ;;
    esac
done

if [ "$duration_s" -gt 25 ] || [ "$duration_s" -lt 1 ]; then
    echo "::error::--duration must be 1..25 s: an entry run's implicit test has a 30 s budget (use the soak test for long runs)" >&2
    exit 2
fi

# Local media: generated, never committed (SPEC §4.5).
shopt -s nullglob
clip_files=(testdata/clip-*.mp4)
shopt -u nullglob
clips="${#clip_files[@]}"
if [ "$clips" -lt 16 ]; then
    echo "generating test clips (16 × 30 s, 1920×1080@30)…"
    ./scripts/make_test_media.sh 16 30 >/dev/null
fi

mkdir -p "$out_dir"
: >"$out_dir/results.jsonl"
: >"$out_dir/table.md"

host_pattern="nsh-app-player-core-macos-host"
rss_kb=0
sampler_pid=""
steps_dir="$(mktemp -d "${TMPDIR:-/tmp}/np-bench-steps.XXXXXX")"

start_rss_sampler() {
    rm -f "$out_dir/rss.txt"
    (
        while :; do
            pid="$(pgrep -f "$host_pattern" | head -1 || true)"
            if [ -n "$pid" ]; then
                ps -o rss= -p "$pid" 2>/dev/null >>"$out_dir/rss.txt" || true
            fi
            sleep 1
        done
    ) &
    sampler_pid=$!
}

stop_rss_sampler() {
    if [ -n "$sampler_pid" ]; then
        kill "$sampler_pid" 2>/dev/null || true
        wait "$sampler_pid" 2>/dev/null || true
        sampler_pid=""
    fi
    rss_kb="$(awk 'BEGIN { max = 0 } { if ($1 > max) max = $1 } END { print max }' "$out_dir/rss.txt" 2>/dev/null || echo 0)"
    rss_kb="${rss_kb:-0}"
}

trap 'stop_rss_sampler; rm -rf "$steps_dir"' EXIT

{
    printf '%s\n' '| mode | cells | per-stream fps (min/mean) | total fps | playback rate | CPU % | peak RSS | errors |'
    printf '%s\n' '| --- | --- | --- | --- | --- | --- | --- | --- |'
} >>"$out_dir/table.md"

run_config() {
    local mode="$1" cells="$2"
    local slug="$out_dir/$mode-$cells"
    local steps="$steps_dir/$mode-$cells.txt"

    cat >"$steps" <<EOF
await app.setViewport(1280, 800)
await app.press("id:run-$mode-$cells")
await app.waitFor("text:/RESULT/", { timeout: 29000 })
console.log("OUT", app.texts().find((text) => text.startsWith("RESULT")))
await app.screenshot("$out_dir/$mode-$cells.png")
EOF

    echo "== $mode × $cells =="
    start_rss_sampler
    if ! NATIVEPLAYER_BENCH_DURATION_MS=$((duration_s * 1000)) \
        nsh test "$entry" --target macos --headless <"$steps" >"$slug.log" 2>&1; then
        stop_rss_sampler
        echo "::error::$mode × $cells failed; see $slug.log" >&2
        tail -20 "$slug.log" >&2
        return 1
    fi
    stop_rss_sampler

    local result
    result="$(grep -o 'RESULT {.*}' "$slug.log" | head -1 | sed 's/^RESULT //')"
    if [ -z "$result" ]; then
        echo "::error::$mode × $cells printed no RESULT line; see $slug.log" >&2
        tail -20 "$slug.log" >&2
        return 1
    fi
    printf '%s\n' "$result" >>"$out_dir/results.jsonl"

    # One row, from the RESULT JSON (jq-free: python3 is on every dev Mac).
    python3 - "$result" "$mode" "$cells" "$rss_kb" "$out_dir/table.md" <<'PY'
import json
import sys

raw, mode, cells, rss_kb, table = sys.argv[1:6]
data = json.loads(raw)
streams = data["perStream"]
fps = [stream["fps"] for stream in streams]
rate = [stream["rate"] for stream in streams]
errors = data.get("errors", [])
row = (
    f"| {mode} | {cells} | {min(fps):.2f} / {sum(fps) / len(fps):.2f} "
    f"| {data['totalFps']:.2f} | {sum(rate) / len(rate):.3f} "
    f"| {data['cpuPercent']:.1f} | {int(rss_kb) / 1024:.0f} MB "
    f"| {'; '.join(errors) if errors else 'none'} |\n"
)
with open(table, "a", encoding="utf-8") as out:
    out.write(row)
print(row, end="")
PY
}

for mode in ${modes//,/ }; do
    for cells in ${counts//,/ }; do
        run_config "$mode" "$cells"
    done
done

echo
echo "table:     $out_dir/table.md"
echo "results:   $out_dir/results.jsonl"
echo "screenshots: $out_dir/*.png"
echo "hosts left running: $(pgrep -f "$host_pattern" | wc -l | tr -d ' ')"
