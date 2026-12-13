---
title: "Report decision and exact evidence independently"
type: feature
ticket: 2
status: done
context: ["_bmad-output/initiative-dsa/tickets/epic-evidence-quality/epic-evidence-quality.md","examples/workflows/README.md"]
---

## Intent

An evaluator can distinguish a correct workflow decision from matching labeled evidence and from an abstention.

## Boundaries & Constraints

Imported as historical work, not a new implementation or acceptance run.

## Tasks & Acceptance

Change only a labeled quote: the decision still passes, evidence fails, and the report identifies the mismatch without disclosing the raw quote.

## Verification

PR #40 merged as `600511d3`. The documented report contract includes `decision_passed`, `evidence_passed`, `decision_without_evidence`, and per-case mismatched fields. Evidence in this implementation is exact field equality, not sufficiency.

[Closure crosswalk](../../../migration-record.md#closure-crosswalk).
