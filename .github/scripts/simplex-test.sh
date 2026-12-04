#!/usr/bin/env bash
# Runs `simplex test` in the current directory and fails when the tests fail.
#
# Usage: simplex-test.sh <label> [simplex test options...]
#
# `simplex test` wraps `cargo nextest` but always exits 0: it only prints
# `Exit Status: <code>` (dropping nextest's output on failure) or
# `Process terminated.` when nextest is killed by a signal. Until that is fixed
# upstream, guard the run two ways:
#   1. Capture the real exit code of `simplex test` via ${PIPESTATUS[0]} — `tee`
#      would otherwise mask it, since a pipeline's exit status is the last
#      command's.
#   2. Grep the captured log for the wrapper's own status lines (becomes
#      redundant once the wrapper propagates the exit code, but harmless).
# `set +e` around the pipeline is required so the script does not abort before
# we can read $rc.
set -euo pipefail

label="$1"
shift

# The log is only read below, so it lives outside the repository
log="$(mktemp -t "simplex-${label}.XXXXXX")"
trap 'rm -f "$log"' EXIT

set +e
simplex test "$@" 2>&1 | tee "$log"
rc=${PIPESTATUS[0]}
set -e

if [ "$rc" -ne 0 ] || grep -Eq '^(Exit Status: [1-9]|Process terminated)' "$log"; then
  echo "::error::simplex test (${label}) failed (rc=$rc)"
  exit 1
fi
