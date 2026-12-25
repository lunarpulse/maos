#!/usr/bin/env bash
# Story 43.12 (R13): generate and replay the policy decision table.
#
#   record   Run at the BASELINE Cedar version (4.11.2) only, in a checkout whose Cargo.lock holds
#            it (a scratch worktree at the pre-move lock with the corpus and the load guard on
#            top). Writes docs/testing/operator-policy-decision-table.tsv. Refuses to run at any
#            other locked version, and refuses to overwrite an existing table (a recorded table is
#            history). The test itself repeats both refusals.
#   replay   Run the replay test: every row must decide as recorded, at whatever Cedar version
#            Cargo.lock holds. Any difference blocks story 43.12; there is no accepted-difference list.
#
# The corpus is crates/maos-pdp/tests/operator_decision_table.rs: the operator plane
# (`OperatorPolicy`) and the enterprise adapter (`CedarPolicyAdapter`, local and collective requests).
# The table's own SHA-256 is recorded in the story plan, not beside the table.
set -euo pipefail

BASELINE_VERSION="4.11.2"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TABLE="$ROOT/docs/testing/operator-policy-decision-table.tsv"

locked_version() {
  awk '$0 == "name = \"cedar-policy\"" { getline; gsub(/version = |"/, ""); print; exit }' "$ROOT/Cargo.lock"
}

case "${1:-}" in
  record)
    have="$(locked_version)"
    if [ "$have" != "$BASELINE_VERSION" ]; then
      echo "refusing to record: Cargo.lock holds cedar-policy $have, the baseline is $BASELINE_VERSION" >&2
      exit 1
    fi
    if [ -e "$TABLE" ]; then
      echo "refusing to record: $TABLE already exists" >&2
      exit 1
    fi
    mkdir -p "$(dirname "$TABLE")"
    MAOS_DECISION_TABLE_RECORD="$TABLE" \
      cargo test -p maos-pdp --test operator_decision_table operator_decision_table -- --exact
    echo "recorded $(grep -c '^DA\?	' "$TABLE") decisions at cedar-policy $have"
    sha256sum "$TABLE"
    ;;
  replay)
    echo "replaying at cedar-policy $(locked_version)"
    cargo test -p maos-pdp --test operator_decision_table
    ;;
  *)
    echo "usage: $0 record|replay" >&2
    exit 2
    ;;
esac
