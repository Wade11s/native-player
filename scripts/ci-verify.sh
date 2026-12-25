#!/usr/bin/env bash
# CI verification for NativePlayer: runs NSH's checks and tests and fails
# on ANY warning they print — `nsh check`/`nsh build` exit 0 on warnings
# (e.g. `warn App.tsx:1:1: unknown class …`), so the diagnostics are scanned
# here. Treat every warning as a finding (AGENTS.md §5).
#
# Usage:
#   ./scripts/ci-verify.sh           # the full CI run (check, build, tests)
#   ./scripts/ci-verify.sh scan FILE # only scan FILE for warning lines
set -euo pipefail

# NSH's diagnostics start with `warn `; rustc/cargo's with `warning:` or
# `warning in file…`. Both formats verified against real output (NSH
# 0.10.1 bundler warning: `warn App.tsx:6:39: unknown class …`).
readonly WARNING_PATTERN='^(warn |warning(:| in ))'

scan() {
    local log="$1"
    local status=0
    # grep: 0 = match found (bad), 1 = no match (good), >=2 = error (also bad).
    grep -nE "$WARNING_PATTERN" "$log" || status=$?
    if [ "$status" -eq 0 ]; then
        echo "::error::warnings found in $log — every warning is a finding" >&2
        return 1
    elif [ "$status" -ne 1 ]; then
        echo "::error::failed to scan $log for warnings (grep exited $status)" >&2
        return "$status"
    fi
}

if [ "${1:-}" = "scan" ]; then
    [ -n "${2:-}" ] || { echo "usage: $0 scan FILE" >&2; exit 2; }
    scan "$2"
    exit 0
fi

log_dir="${NSH_CI_LOG_DIR:-.nsh/ci-logs}"
mkdir -p "$log_dir"

echo "::group::nsh check"
nsh check 2>&1 | tee "$log_dir/check.log"
echo "::endgroup::"
scan "$log_dir/check.log"

echo "::group::nsh build"
nsh build 2>&1 | tee "$log_dir/build.log"
echo "::endgroup::"
scan "$log_dir/build.log"

echo "::group::nsh test"
nsh test --junit test-results.xml 2>&1 | tee "$log_dir/test.log"
echo "::endgroup::"
scan "$log_dir/test.log"

echo "::group::cargo test (player-core)"
cargo test --locked --manifest-path ext/player-core/Cargo.toml 2>&1 | tee "$log_dir/cargo-test.log"
echo "::endgroup::"
scan "$log_dir/cargo-test.log"

echo "OK: no warnings, all checks and tests passed"
