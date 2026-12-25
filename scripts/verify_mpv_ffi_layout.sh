#!/usr/bin/env bash
# Regenerate (or verify) the committed libmpv C ABI description that
# `cargo test` checks the Rust `#[repr(C)]` bindings against.
#
# Why this is not part of `cargo test`: it needs the mpv development headers
# (`mpv/client.h`, `mpv/render.h`) and a C compiler. CI runners have neither,
# so the ground truth is committed as
# `ext/player-core/tests/fixtures/mpv_abi_layout.json` and the Rust tests
# verify sizes, offsets and constants against it (SPEC §7.1, AGENTS.md §4).
#
# Usage:
#   scripts/verify_mpv_ffi_layout.sh            # regenerate the fixture
#   scripts/verify_mpv_ffi_layout.sh --check    # fail if it is out of date
#   MPV_INCLUDE_DIR=/usr/local/include scripts/verify_mpv_ffi_layout.sh
#
# Run it after upgrading libmpv (Homebrew `mpv`, MPVKit) and commit both the
# fixture and any binding change the new header requires.
set -euo pipefail

readonly root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
readonly include_dir="${MPV_INCLUDE_DIR:-/opt/homebrew/include}"
readonly fixture="$root/ext/player-core/tests/fixtures/mpv_abi_layout.json"
readonly probe_source="$root/scripts/mpv-abi-probe.c"
readonly mode="${1:-write}"

if [ ! -f "$include_dir/mpv/client.h" ] || [ ! -f "$include_dir/mpv/render.h" ]; then
    echo "::error::mpv headers not found under $include_dir (set MPV_INCLUDE_DIR)" >&2
    echo "hint: brew install mpv, or point MPV_INCLUDE_DIR at an MPVKit header set" >&2
    exit 2
fi
command -v cc >/dev/null || { echo "::error::a C compiler (cc) is required" >&2; exit 2; }
command -v python3 >/dev/null || { echo "::error::python3 is required" >&2; exit 2; }

work_dir="$(mktemp -d "${TMPDIR:-/tmp}/nativeplayer-mpv-abi.XXXXXX")"
trap 'rm -rf "$work_dir"' EXIT

cc -std=c11 -Wall -Wextra -Werror -I"$include_dir" \
    -o "$work_dir/mpv-abi-probe" "$probe_source"
"$work_dir/mpv-abi-probe" > "$work_dir/probe.txt"

python3 - "$work_dir/probe.txt" "$include_dir" > "$work_dir/mpv_abi_layout.json" <<'PY'
import json
import sys

probe_path, include_dir = sys.argv[1], sys.argv[2]
document = {
    "generated_by": "scripts/verify_mpv_ffi_layout.sh",
    "include_dir": include_dir,
    "note": (
        "Ground truth for ext/player-core/src/ffi/abi.rs, produced from the "
        "installed mpv headers by scripts/mpv-abi-probe.c. Regenerate with "
        "scripts/verify_mpv_ffi_layout.sh after a libmpv upgrade."
    ),
    "structs": {},
    "constants": {},
    "primitives": {},
}

with open(probe_path, encoding="utf-8") as probe:
    for line in probe:
        fields = line.rstrip("\n").split("\t")
        if not fields or fields[0] == "":
            continue
        kind = fields[0]
        if kind == "struct" and fields[2] == "size":
            entry = document["structs"].setdefault(fields[1], {"offsets": {}})
            entry["size"] = int(fields[3])
            entry["align"] = int(fields[5])
        elif kind == "struct" and fields[2] == "offset":
            entry = document["structs"].setdefault(fields[1], {"offsets": {}})
            entry["offsets"][fields[3]] = int(fields[4])
        elif kind == "const":
            value = fields[2]
            document["constants"][fields[1]] = (
                int(value) if value.lstrip("-").isdigit() else value
            )
        elif kind == "primitive":
            document["primitives"][fields[1]] = int(fields[2])
        else:
            raise SystemExit(f"unexpected probe line: {line!r}")

document["client_api_version"] = document["constants"]["MPV_CLIENT_API_VERSION"]
print(json.dumps(document, indent=2, sort_keys=True))
PY

if [ "$mode" = "--check" ]; then
    if ! diff -u "$fixture" "$work_dir/mpv_abi_layout.json"; then
        echo "::error::$fixture is out of date; regenerate it with $0" >&2
        exit 1
    fi
    echo "OK: $fixture matches the headers in $include_dir"
    exit 0
fi

mkdir -p "$(dirname "$fixture")"
cp "$work_dir/mpv_abi_layout.json" "$fixture"
echo "wrote $fixture from $include_dir"
