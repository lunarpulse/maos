#!/usr/bin/env bash
# Story 43.14 — run everything the crash and model report reads, on this tree, and write the report.
#
#   okr-inputs.sh OUT SHIPPED_MAOS
#
# OUT is the report file; SHIPPED_MAOS the released Linux amd64 Host, scanned for crash points. Needs
# Linux x86-64, the wasm32-wasip2 target and, once, the network for the pinned TLC, JRE and cvc5.
set -euo pipefail
out=$(realpath -m "${1:?usage: okr-inputs.sh OUT SHIPPED_MAOS}")
shipped=$(realpath "${2:?usage: okr-inputs.sh OUT SHIPPED_MAOS}")
cd "$(dirname "${BASH_SOURCE[0]}")/.."
target=$(realpath -m "${CARGO_TARGET_DIR:-target}")
work="$target/okr-report"
graded="$target/tmp/task-crash-graded"
# Nothing of an earlier run may stand in for this one.
rm -rf "$work" "$graded"
mkdir -p "$work/inputs"
in="$work/inputs"

git rev-parse HEAD > "$in/revision.txt"
cargo run --locked -p xtask -- build-test-fixtures
cargo test --locked -p maos-bin --features crash-points --test task_crash -- --ignored
python3 packaging/okr-report.py merge-crash --graded "$graded" --out "$work/crash"
# The fixture digest the register froze, not one computed from the tree being graded.
tree=$(python3 - <<'PY'
import tomllib
rows = tomllib.load(open("xtask/frozen-fixtures.toml", "rb"))["fixture"]
print(next(row["tree_sha256"] for row in rows if row["path"].endswith("task-crash-v1")))
PY
)
cargo run --locked -p maos-eval --bin task_crash_eval -- \
  --fixture crates/maos-eval/fixtures/task-crash-v1 --results "$work/crash/results.json" --mode grade \
  --expect-tree-sha256 "$tree" --source-root . --evidence-dir "$work/crash/evidence" \
  --out "$in/crash-report.json"
cp "$work/crash/results.json" "$in/crash-results.json"
cargo run --locked -p xtask -- check-trace "$graded"/*/traces/*.jsonl --json > "$in/trace.json"

docs/formal/fetch-tools.sh "$work/formal-tools"
FORMAL_TOOLS="$work/formal-tools" FORMAL_REPORTS="$work/formal-reports" docs/formal/run.sh all
cp "$work/formal-reports/summary.tsv" "$in/model-summary.tsv"

scripts/policy-toolchain.sh fetch-cvc5 "$work/cvc5"
CI=true POLICY_CHECK_CVC5="$work/cvc5/cvc5" \
  cargo test --locked -p maos-policy-check -p maos-bin --test analysis --test gate_e2e --test policy_gate \
  2>&1 | tee "$in/policy-tests.log"

cargo run --locked -p xtask -- check-kernel-baseline --json > "$in/kernel-baseline.json"
cargo run --locked -p xtask -- kloc-check --json > "$in/kloc.json"
previous=$(git describe --tags --abbrev=0 --match 'v[0-9]*' HEAD^)
lines=$(git show "$previous:xtask/kernel-core-baseline.toml" | sed -n 's/^src_lines = //p')
printf '{"tag": "%s", "source_lines": %d}\n' "$previous" "${lines:?no kernel pin at $previous}" > "$in/kernel-previous.json"

python3 packaging/okr-report.py build --inputs "$in" --shipped-binary "$shipped" --out "$out"
