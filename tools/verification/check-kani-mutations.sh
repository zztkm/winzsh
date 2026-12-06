#!/usr/bin/env bash
# Check that the production proof fails on two intentional, isolated defects.
set -euo pipefail
repo=$(cd -- "$(dirname -- "$0")/../.." && pwd)
out=${1:-"$repo/target/verification"}
mkdir -p -- "$out"
out=$(cd -- "$out" && pwd)
sandbox=$(mktemp -d)
trap 'rm -rf -- "$sandbox"' EXIT
mkdir -p "$sandbox/tools/verification/src" "$sandbox/src/console/layout"
cp "$repo/tools/verification/"{Cargo.toml,Cargo.lock} "$sandbox/tools/verification/"
cp "$repo/tools/verification/src/lib.rs" "$sandbox/tools/verification/src/"
rows=src/console/layout/rows.rs

check_mutation() {
    local name=$1 old=$2 new=$3 expect=$4 log="$out/kani-$1.log"
    python3 - "$repo/$rows" "$sandbox/$rows" "$old" "$new" <<'PY'
from pathlib import Path
import sys

src, dst, old, new = sys.argv[1:]
text = Path(src).read_text(encoding="utf-8")
if text.count(old) != 1:
    raise SystemExit("mutation anchor must match exactly once")
Path(dst).write_text(text.replace(old, new), encoding="utf-8")
PY
    local status=0
    (
        cd -- "$sandbox"
        export CARGO_TARGET_DIR="$sandbox/target-$name"
        timeout 90s cargo kani --manifest-path tools/verification/Cargo.toml \
            --harness cell_step_preserves_row_budget
    ) >"$log" 2>&1 || status=$?
    if [[ $status != 1 ]] || ! grep -q 'VERIFICATION:- FAILED' "$log" ||
        ! grep -E "^Failed Checks:.*$expect" "$log"; then
        printf 'No expected counterexample for %s (exit %s); see %s\n' "$name" "$status" "$log" >&2
        return 1
    fi
    printf 'Detected %s; see %s\n' "$name" "$log"
}

check_mutation overflow 'cells > width - col' 'col + cells > width' 'overflow'
check_mutation exact-fit 'col == width' 'col > width' 'wrap decision'
