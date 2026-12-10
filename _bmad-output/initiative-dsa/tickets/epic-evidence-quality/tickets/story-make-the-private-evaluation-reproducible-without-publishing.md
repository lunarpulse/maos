---
id: 7
type: story
title: "Make the private evaluation reproducible without publishing cases"
parent: epic-evidence-quality
covers: [R5]
after: [6]
refined: true
hitl: false
risk: medium
---

# Make the private evaluation reproducible without publishing cases

## Description

A clean checkout can score public fixtures and separately supplied private cases, rubric, and reports. The scorer verifies receipt-bound quotes or reconstructs them against the receipt digest; it rejects missing or mismatched evidence.

## Requirements

1. **Independent evidence scoring (R5).** Given a completed receipt bound to the source and actual extracted artifact, when a shorter verbatim quote contains a registered decisive span and the boolean is correct, then sufficiency passes even if exact match fails. Omitting that decisive span or returning a wrong boolean fails sufficiency. Score decision and exact match separately.
2. **Failures and denominators (R5).** Given labeled scheduled cases and a complete comparison, when a case abstains, then it remains in the denominators, earns no decision/evidence credit, and is counted under its reported reason. A ready route on a labeled hold case counts as false-ready. Latency uses reported actual calls and includes settled late calls.
3. **Fail closed on invalid evidence (R5).** Given an altered input, rubric, report, revision, receipt digest, missing quote binding, or inconsistent summary, when the scorer verifies the supplied bundle, then it refuses it, emits no aggregate, and returns nonzero.
4. **Private by default (R5).** Given synthetic or operator-local inputs, when the scorer runs from a clean checkout using Python's standard library, then aggregate output contains no excerpts, labels, exact quotes, or case IDs. An explicit private output option may return ordered per-case flags for paired analysis, not quotations.

## Boundaries

No network, models, live dispatch, policy change, or Git publication of private artifacts. The operator-owned manifest binds the run files to the known execution; it is not an attestation against an operator who can rewrite both files and the manifest.

## References

- parent — [Evidence quality and operating decision](../epic-evidence-quality.md#requirements), R5
- charter — [Approved evaluation contract](story-set-invoice-pilot-acceptance-criteria-before-live-evaluation.md#approved-charter)
- input — [Live comparison report contract](../../../../../examples/workflows/README.md#measure-a-candidate-with-a-live-model-explicit-bounded)
