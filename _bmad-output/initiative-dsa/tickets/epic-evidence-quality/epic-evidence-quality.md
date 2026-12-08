---
type: epic
title: "Evidence quality and operating decision"
parent: initiative-dsa
covers: [R3, R4]
sources:
  - _bmad-output/initiative-dsa/initiative-dsa.md
  - _bmad-output/initiative-dsa/migration-record.md
  - examples/workflows/README.md
refined: true
status: in-progress
---

# Evidence quality and operating decision

## Description

Adopt the live pilots and evidence analysis, then close the gaps that prevent using those results to choose a supported configuration.

## Outcome

An operator can rerun the scoring contract, inspect false-ready and timeout failure modes, and make a justified, explicit decision about a supervised, read-only pilot.

## Requirements

- R1 (parent R3; PR #38): Provide a reproducible first real-model example and label it a development reference, not an acceptance threshold.
- R2 (parent R3; PR #40): Report decision correctness and exact evidence match independently, with abstentions counted separately.
- R3 (parent R3; private v1–v2): Compare pinned model sizes on disjoint private synthetic sets and distinguish scope errors from literal-match misses.
- R4 (parent R3; private v3): Evaluate the scope- and cutoff-aware prompt and distinguish exact match from sufficient citation using frozen decisive spans.
- R5 (parent R4): Freeze operator-owned false-ready, evidence-sufficiency, abstention, and latency criteria, and make the score independently reproducible without publishing private cases.
- R6 (parent R4): Compare the old and revised prompts for both models on the same new, untouched corpus at the same deadline; report paired results and limits before selecting any model.
- R7 (parent R4): Record a go/no-go for a supervised, read-only configuration. Any supported model pin, documented configuration cutover, or scope expansion needs its own authorization and proof.

## Done when

- Exact-match and sufficient-evidence results can be reproduced from published synthetic fixtures. Private results retain only the evidence the operator authorizes, with provenance and digest checks.
- A matched holdout controls the prompt/model comparison and reports per-condition scheduled, complete, wrong, insufficient, abstained, and timed-out runs, plus latency and usage.
- The operator compares the measurements with pre-agreed thresholds and records an explicit decision, including a no-go if nothing qualifies. No private benchmark or readiness claim is implied by a closed experiment ticket.

## Boundaries

Do not reopen v1–v3 as unseen holdouts; use them only for regression and analysis. The two historical prompts changed alongside the corpus and compute load, so cross-round deltas are not causal. Sufficiency is a case-specific label, not a runtime semantic verifier. No auto-approval or model allowlist change in the evaluation tickets.

## References

- [Initiative](../../initiative-dsa.md)
- [Private evaluation provenance, aggregate results, and limits](../../migration-record.md#private-evaluations)
- [MAOS proof contract](../../../../docs/testing/proof-contract.md)

## Notes

- The operator approved the [pilot acceptance charter](tickets/story-set-invoice-pilot-acceptance-criteria-before-live-evaluation.md#approved-charter) on 2026-12-03. The evaluator recorded the 43,200-second execution cutoff before inference, but it was not separately operator-approved as the charter requires. Model support and deployment remain separate decisions.
- The observed holdout thresholds leave none of the four local candidate conditions qualifying. The historical `no_go` arithmetic is not a waiver or full charter acceptance; evidence closure is `inconclusive` and no rollout is authorized. Exact hook deadline-miss counts remain unknown: broad hook incompletion is not equivalent to timeout, while each candidate's provider maximum above 30 seconds establishes at least one late provider call. See the [2.9 disposition](tickets/story-decide-go-or-no-go-for-a-supported-supervised-pilot-plan.md) and [retrospective](epic-evidence-quality-retrospective.md).
