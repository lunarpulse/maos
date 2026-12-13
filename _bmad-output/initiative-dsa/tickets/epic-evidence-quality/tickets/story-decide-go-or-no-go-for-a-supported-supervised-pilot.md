---
id: 9
type: story
title: "Decide go or no-go for a supported supervised pilot"
parent: epic-evidence-quality
covers: [R7]
after: [8]
refined: true
hitl: true
risk: medium
---

# Decide go or no-go for a supported supervised pilot

## Description

Apply the pre-agreed thresholds to the matched results and record a recommendation, including a no-go if neither setting qualifies. Record operator approval separately before any model allowlist change, routing cutover, or broader evaluation.

## Requirements

1. **Reproducible gate application (R7).** Given four valid matched reports, when the evaluator applies the approved charter to each candidate, then the decision names the corpus and score evidence, each gate and denominator, and all eligible settings. If none qualify, record no-go. Do not choose one setting from an eligible set without a separate operator decision.
2. **Incomplete evidence (R7).** Given any missing, invalid, or unpaired report, when the decision is written, then record inconclusive and identify the missing criterion. Do not select a subset of arms or change the gates.
3. **No implied rollout (R7).** Given any result, when the signed-off decision is recorded, then it states that deployment remains unchanged, describes the manual-review boundary and verification limits, and identifies the rollback boundary for any later authorized pilot. The decision itself introduces no supported pin, route activation, or outside effect.

## Boundaries

The operator delegated application of the approved gates for this epic; model selection, a change to enabled models, and any rollout remain independently authorized actions.

## References

- parent — [Evidence quality and operating decision](../epic-evidence-quality.md#requirements), R7
- charter — [Approved go/no-go criteria](story-set-invoice-pilot-acceptance-criteria-before-live-evaluation.md#approved-charter)
- evidence — [Matched private holdout](story-run-a-matched-old-versus-revised-prompt-holdout.md#requirements)
