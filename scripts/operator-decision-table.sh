#!/usr/bin/env bash
# Story 43.12 (R13): generate, verify and replay the operator-policy decision table.
#
#   record   Run at the BASELINE Cedar version (4.11.2) only. Writes
#            docs/testing/operator-policy-decision-table.tsv and its SHA-256 file.
#            Refuses to run when Cargo.lock holds any other cedar-policy version, and
#            refuses to overwrite a table that already exists (a recorded table is history).
#   verify   Check the table file against its recorded digest and its recorded baseline
#            version. Needs no cargo and no network.
#   replay   Run the replay test: every row must decide as recorded, at whatever Cedar
#            version Cargo.lock holds. A difference blocks story 43.12.
#
# The corpus itself is crates/maos-pdp/tests/operator_decision_table.rs.
set -euo pipefail

BASELINE_VERSION="4.11.2"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TABLE="$ROOT/docs/testing/operator-policy-decision-table.tsv"
DIGEST="$TABLE.sha256"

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
    (cd "$(dirname "$TABLE")" && sha256sum "$(basename "$TABLE")" > "$(basename "$DIGEST")")
    echo "recorded $(grep -c '^D' "$TABLE") decisions at cedar-policy $have"
    cat "$DIGEST"
    ;;
  verify)
    (cd "$(dirname "$TABLE")" && sha256sum --check --strict "$(basename "$DIGEST")")
    if ! grep -qx "# recorded-with: cedar-policy $BASELINE_VERSION" "$TABLE"; then
      echo "the table was not recorded at cedar-policy $BASELINE_VERSION" >&2
      exit 1
    fi
    ;;
  replay)
    echo "replaying at cedar-policy $(locked_version)"
    cargo test -p maos-pdp --test operator_decision_table
    ;;
  *)
    echo "usage: $0 record|verify|replay" >&2
    exit 2
    ;;
esac
