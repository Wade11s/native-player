#!/usr/bin/env bash
# Generate the local test clips the P0.3 benchmark and offline checks play
# (SPEC §4.5): H.264 `testsrc2` with motion, one per grid cell, in gitignored
# `testdata/` — video files are never committed.
#
# Usage:
#   ./scripts/make_test_media.sh            # 16 clips, 30 s, 1920×1080 30 fps
#   ./scripts/make_test_media.sh 4 10       # 4 clips of 10 s
#
# Each clip has a different hue so a cell's picture is identifiable in a
# screenshot, and a silent AAC track so the file is a normal audio+video
# source (`ao=null` keeps every automated run inaudible).
set -euo pipefail

count="${1:-16}"
duration="${2:-30}"
width="${3:-1920}"
height="${4:-1080}"
rate="${5:-30}"

command -v ffmpeg >/dev/null 2>&1 || {
    echo "error: ffmpeg is not on PATH (SPEC §4.5 generates test media with it)" >&2
    exit 1
}

cd "$(dirname "$0")/.."
out_dir="testdata"
mkdir -p "$out_dir"

for index in $(seq 0 $((count - 1))); do
    clip="$out_dir/clip-$((index + 1)).mp4"
    # Reuse what is already there: a 30 s 1080p encode takes a few seconds.
    if [ -f "$clip" ] && [ "${FORCE:-0}" != "1" ]; then
        echo "keep  $clip"
        continue
    fi
    hue=$((index * 360 / count))
    ffmpeg -hide_banner -loglevel error -y \
        -f lavfi -i "testsrc2=size=${width}x${height}:rate=${rate}" \
        -f lavfi -i "anullsrc=channel_layout=stereo:sample_rate=48000" \
        -t "$duration" \
        -vf "hue=h=${hue}" \
        -c:v libx264 -preset veryfast -pix_fmt yuv420p -g $((rate * 2)) \
        -c:a aac -b:a 64k -shortest \
        -movflags +faststart \
        "$clip"
    echo "made  $clip"
done

echo "test clips in $PWD/$out_dir:"
ls -lh "$out_dir"/clip-*.mp4 | tail -n "$count"

# A 60 fps clip with a large GOP, for the frame-step and key-frame-seek checks
# (P2.1, issue #16): `testsrc` draws its own frame counter and timecode, so no
# font or drawtext filter is needed. The key frame every 120 frames (2 s) makes
# a key-frame seek land clearly short of its target — the case the forward
# guard exists for — where the 2 s GOP also makes a fast seek near the end
# travel back to the previous key frame rather than to the start.
#
#   ./scripts/make_test_media.sh   # also writes testdata/frame-counter.mp4
frame_counter="$out_dir/frame-counter.mp4"
if [ -f "$frame_counter" ] && [ "${FORCE:-0}" != "1" ]; then
    echo "keep  $frame_counter"
else
    ffmpeg -hide_banner -loglevel error -y \
        -f lavfi -i "testsrc=duration=6:rate=60:size=320x180" \
        -c:v libx264 -preset ultrafast -g 120 -pix_fmt yuv420p \
        -movflags +faststart \
        "$frame_counter"
    echo "made  $frame_counter (60 fps, key frame every 120 frames)"
fi
