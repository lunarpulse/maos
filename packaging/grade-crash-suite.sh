#!/usr/bin/env bash
# Stories 43.14 and 43.15 — grade every frozen case of `task-crash-v1` as one run.
#
#   grade-crash-suite.sh WORK OUT
#
# Merges the per-case results the crash suite left under the target directory into WORK and grades them with
# `task_crash_eval --mode grade` into OUT. Exit 1 on a fatal finding. Run it after the suite, from the tree root.
set -euo pipefail
work=${1:?usage: grade-crash-suite.sh WORK OUT}
out=${2:?usage: grade-crash-suite.sh WORK OUT}
graded="${CARGO_TARGET_DIR:-target}/tmp/task-crash-graded"
python3 packaging/okr-report.py merge-crash --graded "$graded" --out "$work"
# The fixture digest the register froze, not one computed from the tree being graded.
tree=$(python3 - <<'PY'
import tomllib
rows = tomllib.load(open("xtask/frozen-fixtures.toml", "rb"))["fixture"]
print(next(row["tree_sha256"] for row in rows if row["path"].endswith("task-crash-v1")))
PY
)
cargo run --locked -p maos-eval --bin task_crash_eval -- \
  --fixture crates/maos-eval/fixtures/task-crash-v1 --results "$work/results.json" --mode grade \
  --expect-tree-sha256 "$tree" --source-root . --evidence-dir "$work/evidence" --out "$out"
