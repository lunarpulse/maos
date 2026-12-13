---
id: 2
type: "story"
title: "Report decision and exact evidence independently"
parent: "epic-evidence-quality"
covers: ["R2"]
sources: ["examples/workflows/README.md","https://github.com/lunarpulse/maos/pull/40"]
after: [1]
refined: true
hitl: false
risk: "medium"
---

# Report decision and exact evidence independently

## Description

An evaluator can distinguish a correct workflow decision from matching labeled evidence and from an abstention.

## Requirements

- R2 (parent epic): Change only a labeled quote: the decision still passes, evidence fails, and the report identifies the mismatch without disclosing the raw quote.

## Boundaries

Historical scope only. This ticket does not authorize new live calls, deployment, or changes to supported models.

## References

- [Parent epic](../epic-evidence-quality.md)
- [Closure witness](../../../migration-record.md#closure-crosswalk)

## Notes

PR #40 merged as `600511d3`. The documented report contract includes `decision_passed`, `evidence_passed`, `decision_without_evidence`, and per-case mismatched fields. Evidence in this implementation is exact field equality, not sufficiency.
