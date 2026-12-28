#!/usr/bin/env bash
# Check Dusk's Kani harnesses (programs/dusk/src/tests/kani) in one `cargo kani`
# run, with limits on time and memory per harness. When it ends, prints one
# tab-separated line per harness and writes the same to $OUT:
#   <harness> <verified|vacuous|failed|timeout|error> <seconds>
# vacuous: every check passes, but a `kani::cover!` is unreachable, so the
#   assumptions exclude a case the harness is meant to include.
# error: the solver stopped without a verdict, usually out of memory.
#
# Usage: scripts/kani/run_harnesses.sh [harness...]   (default: all)
# Environment: JOBS (2), LIMIT seconds (900), MEMORY KiB per process (6291456),
#   LOG (target/kani/harnesses.log), OUT (target/kani/harnesses.tsv).
# Exits nonzero unless every harness verifies.
# Setup: cargo install --locked kani-verifier && cargo kani setup
set -uo pipefail
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
LOG=${LOG:-$ROOT/target/kani/harnesses.log}
OUT=${OUT:-$ROOT/target/kani/harnesses.tsv}
LIMIT=${LIMIT:-900}
mkdir -p "$(dirname "$LOG")" "$(dirname "$OUT")"
options=(--lib -Z unstable-options --harness-timeout "${LIMIT}s" -j "${JOBS:-2}" --output-format terse)
for name in "$@"; do options+=(--harness "$name"); done

cd "$ROOT/programs/dusk" || exit 1
echo "running cargo kani, follow it with: tail -f $LOG" >&2
(
  ulimit -v "${MEMORY:-6291456}"
  exec cargo kani "${options[@]}"
) > "$LOG" 2>&1
code=$?

# Kani prints one block per harness, headed "Thread N:" when jobs run in
# parallel, which ends with the time it took or a timeout message.
awk -v limit="$LIMIT" '
  function report(status, seconds) {
    printf "%s\t%s\t%s\n", name[thread], status, seconds
    passed = decided = vacuous = 0
  }
  /^(Thread [0-9]+: )?Checking harness / {
    id = $1 == "Thread" ? $2 : ""
    name[id] = $NF
    gsub(/^.*::|\.+$/, "", name[id])
  }
  /^Thread [0-9]+: *$/ { thread = $2 }
  /^ \*\* [0-9]+ of [0-9]+ failed/ { decided = $2 > 0 }
  /^ \*\* [0-9]+ of [0-9]+ cover properties/ { vacuous = $2 != $4 }
  /^VERIFICATION:- SUCCESSFUL/ { passed = 1 }
  /^CBMC timed out/ { report("timeout", limit) }
  /^Verification Time: / {
    report(passed ? (vacuous ? "vacuous" : "verified") : (decided ? "failed" : "error"), sprintf("%.1f", $3))
  }
' "$LOG" | tee "$OUT"
[ -s "$OUT" ] || echo "no harness ran, see $LOG" >&2
[ "$code" -eq 0 ] && ! grep -qv "$(printf '\tverified\t')" "$OUT"
