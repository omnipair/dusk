#!/usr/bin/env bash
# Run Dusk's Kani harnesses one per process, a few at a time, each under a
# wall-clock limit. Writes one line per harness to $OUT:
#   <harness> <VERIFIED|FAILED|TIMEOUT|ERROR> <seconds>
# Usage: scripts/kani/run_harnesses.sh [jobs] [timeout-seconds] [harness...]
set -uo pipefail
cd "$(dirname "$0")/../../programs/dusk"
JOBS=${1:-2}; LIMIT=${2:-1200}; shift 2 || true
OUT=${OUT:-../../target/kani-results.tsv}
LOGS=${LOGS:-../../target/kani-logs}
mkdir -p "$LOGS"; : > "$OUT"
if [ $# -eq 0 ]; then
  set -- $(grep -ho 'fn [a-z0-9_]*()' src/tests/kani/*.rs | sed 's/fn \(.*\)()/\1/' | grep -v '^error_from_code$\|^with_values$')
fi
# Build once so parallel runs do not race on the cargo lock.
cargo kani --lib --only-codegen >/dev/null 2>&1 || true
run() {
  h=$1; start=$(date +%s)
  timeout "$LIMIT" cargo kani --lib --harness "$h" --output-format terse > "$LOGS/$h.log" 2>&1
  code=$?; secs=$(( $(date +%s) - start ))
  if [ $code -eq 124 ]; then s=TIMEOUT
  elif grep -q "VERIFICATION:- SUCCESSFUL" "$LOGS/$h.log"; then s=VERIFIED
  elif grep -q "VERIFICATION:- FAILED" "$LOGS/$h.log"; then s=FAILED
  else s=ERROR; fi
  echo -e "$h\t$s\t$secs" | tee -a "$OUT"
}
export -f run; export LIMIT OUT LOGS
printf '%s\n' "$@" | xargs -P "$JOBS" -I{} bash -c 'run {}'
