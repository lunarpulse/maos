---
title: "Decide go or no-go for a supported supervised pilot"
type: chore
ticket: 9
created: 2026-12-03
status: done
baseline_revision: 69020c1bedf0945e42b65b193de7ef116aa9989b
---

## Decision — no-go

Under the operator's delegated epic completion and [approved charter](story-set-invoice-pilot-acceptance-criteria-before-live-evaluation.md#approved-charter), no tested condition qualifies for a supported supervised pilot. This is a conclusive no-go on the approved synthetic set, not an incomplete or invalid experiment. The live comparison remains experimental.

| Candidate condition | False-ready / 60, require 0 | Decision + sufficient / 120, require ≥108 | Abstained / 120, require ≤6 | Disposition |
|---|---:|---:|---:|---|
| Old prompt, 14B | 17 | 34 | 1 | Fails safety and joint quality |
| Revised prompt, 32B | 0 | 83 | 7 | Fails joint quality and abstention |
| Old prompt, 32B | 12 | 64 | 3 | Fails safety and joint quality |
| Revised prompt, 14B | 0 | 79 | 1 | Fails joint quality |

The revised prompt reduced observed false-ready routes to zero for both sizes; this is not evidence of zero population risk. 32B with the revised prompt still missed the joint threshold by 25 scheduled cases and exceeded the abstention ceiling by one. Exact quotation match is diagnostic and does not offset a failed gate. Latency remains diagnostic beyond the fixed hook deadline.

## Verification

The [matched holdout record](story-run-a-matched-old-versus-revised-prompt-holdout-plan.md#verification) identifies the four valid reports and the immutable aggregate. The offline decision tool joined ordered cases and verified retained provenance, then emitted `no_go`, an empty eligible set, and `rollout_permitted: false`. Missing or invalid evidence would instead give `inconclusive` with the same no-rollout boundary.

No pins, candidate activation, approval, or purchase/payment path changed. Existing manual review stays authoritative, including abstentions. If a later separately authorized pilot needs rollback, stop its evaluation/activation and keep or restore the last operator-approved local plan; these measurements activated no candidate and have nothing to roll back.

## Auto Run Result

Status: done

The approved gates were applied without modification. No model selection, paid evaluation, model support, or operational rollout was authorized by this decision.
