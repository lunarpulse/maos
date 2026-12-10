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

- The operator approved the [pilot acceptance charter](tickets/story-set-invoice-pilot-acceptance-criteria-before-live-evaluation.md#approved-charter) on 2026-12-03 and authorized the fresh v5 evaluation with a 12-hour maximum, 960 attempts, and no paid inference. The earlier v4 cutoff-approval and exact hook-deadline evidence gaps remain historical limits; they are not rewritten by v5.
- The authorized v5 evidence resolves those gaps for v5: four valid 240-attempt arms recorded typed hook deadline misses, and all four scores were independently reproduced byte for byte with eight matching plan revisions. The resulting `no_go` has no eligible settings and authorizes no rollout; this operating decision is distinct from acceptance of the epic's closure and landing gates. See the [2.9 disposition](tickets/story-decide-go-or-no-go-for-a-supported-supervised-pilot-plan.md) and [retrospective](epic-evidence-quality-retrospective.md).
- 2.6 landed in [PR #71](https://github.com/lunarpulse/maos/pull/71) after [hosted CI passed](https://github.com/lunarpulse/maos/actions/runs/48351842301). 2.7–2.9 are implemented and verified locally but await landing in [PR #72](https://github.com/lunarpulse/maos/pull/72); the epic remains in progress. The operator approved exact-head hosted CI in place of local pre-push for #72 only, with no CI waiver or additional inference.
