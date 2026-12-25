#!/usr/bin/env bash
# Temporary local-Mac safety wrapper: runs ONLY pure headless nsh tests and refuses
# any native --target or --headed flag so tests never steal the user's mouse/focus.
set -euo pipefail

for arg in "$@"; do
  case "$arg" in
    --target|--target=*|--headed)
      echo "error: native/--headed test runs are disabled on the local Mac (temporary owner rule: they steal mouse and frontmost window)." >&2
      echo "Use pure headless ./scripts/ci-verify.sh or scripts/test-local-headless.sh [path], or dispatch native-cloud on a GitHub runner." >&2
      exit 2
      ;;
  esac
done

exec nsh test "$@"
