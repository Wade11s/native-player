#!/usr/bin/env bash
# Local pure-headless test wrapper (AGENTS.md §4): refuses native --target or
# --headed flags so routine local runs never take window focus. For scoped
# visual-acceptance runs, follow AGENTS.md §4 directly or dispatch native-cloud.
set -euo pipefail

for arg in "$@"; do
  case "$arg" in
    --target|--target=*|--headed)
      echo "error: scripts/test-local-headless.sh runs pure headless tests only (no --target or --headed)." >&2
      echo "Use ./scripts/ci-verify.sh or scripts/test-local-headless.sh [path], follow the AGENTS.md §4 visual-acceptance carve-out, or dispatch native-cloud." >&2
      exit 2
      ;;
  esac
done

exec nsh test "$@"
