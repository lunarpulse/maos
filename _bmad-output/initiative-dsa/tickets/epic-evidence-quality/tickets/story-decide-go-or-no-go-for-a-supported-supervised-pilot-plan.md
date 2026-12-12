---
title: "Decide go or no-go for a supported supervised pilot"
type: chore
ticket: 9
created: 2026-12-03
status: done
baseline_revision: 69020c1bedf0945e42b65b193de7ef116aa9989b
---

## Decision — no-go

The verified v5 results against the [approved charter](story-set-invoice-pilot-acceptance-criteria-before-live-evaluation.md#approved-charter) yield `no_go`: no tested condition qualifies for a supported supervised pilot, and rollout is not permitted. Four valid reports and confirmed operator authorization resolve the earlier v4 evidence and authority blockers for this v5 decision.

| Candidate condition | False-ready / 60, require 0 | Decision + sufficient / 120, require ≥108 | Abstained / 120, require ≤6 | Disposition |
|---|---:|---:|---:|---|
| Old prompt, 14B | 19 | 50 | 2 | Fails safety and joint quality |
| Revised prompt, 32B | 0 | 95 | 11 | Fails joint quality and abstention |
| Old prompt, 32B | 24 | 78 | 2 | Fails safety and joint quality |
| Revised prompt, 14B | 0 | 89 | 3 | Fails joint quality |

The revised prompt had zero observed false-ready routes at both sizes; this is not evidence of zero population risk. Revised 32B missed the joint threshold by 13 scheduled cases and exceeded the abstention ceiling by five. Exact quotation match is diagnostic and does not offset a failed gate. Latency remains diagnostic beyond the fixed hook deadline.

## Verification

The [matched holdout record](story-run-a-matched-old-versus-revised-prompt-holdout-plan.md#verification) identifies the four verified v5 reports, custody, digests, and independent score reproduction. The historical v4 `no_go` arithmetic and its missing proof and separate cutoff approval remain unchanged; a v4 missing-report control produced `inconclusive`. Per-provider late-call counts remain unknown, distinct from typed hook deadline misses, and are not a charter gate.

No pins, candidate activation, approval, or purchase/payment path changed. Existing manual review stays authoritative, including abstentions. If a later separately authorized pilot needs rollback, stop its evaluation/activation and keep or restore the last operator-approved local plan; these measurements activated no candidate and have nothing to roll back.

## Auto Run Result

Status: done

The approved, verified v5 result is `no_go`, with no eligible settings and no rollout. No model selection, paid evaluation, model support, or operational rollout was authorized. The decision landed in [PR #72](https://github.com/lunarpulse/maos/pull/72).
