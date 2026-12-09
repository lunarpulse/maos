---
id: 6
type: story
title: "Set invoice pilot acceptance criteria before live evaluation"
parent: epic-evidence-quality
covers: [R5]
after: [5]
sources:
  - _bmad-output/initiative-dsa/tickets/epic-evidence-quality/epic-evidence-quality.md
  - _bmad-output/initiative-dsa/migration-record.md
  - examples/workflows/README.md
refined: true
hitl: true
risk: medium
---

# Set invoice pilot acceptance criteria before live evaluation

## Description

The operator signs a dated charter that fixes what qualifies for the supervised, read-only invoice pilot before any held-out response is seen. The charter gives the scorer (2.7), matched experiment (2.8), and go/no-go review (2.9) the same thresholds and measurement rules.

## Requirements

1. **Measurable pilot gates (R5).** **Given** a supervised, read-only routing pilot, **when** the operator reviews the charter, **then** it states approved safety, quality, and abstention thresholds, plus the latency deadline and how latency is measured. It defines denominators and examples of what fails each gate. No score compensates for a failed gate.
2. **Matched design specification (R5).** **Given** the previously examined v1–v3 sets, **when** the charter is signed, **then** it fixes the sampling rules, strata, distinct-case counts, independent reviewer role, digest manifest, one-repeat design, pinned configuration, and uncertainty method. In 2.8, not 2.6, the evaluator seals the actual cases, labels, rubric, and prompt digests, and confirms the reviewer sign-off and pinned model/build digests before inference. All four conditions use identical cases; v1–v3 are regression-only.
3. **Bounded and auditable execution (R5).** **Given** a planned live comparison, **when** the operator signs the charter, **then** it records both a calculated call cap and a monetary cap, what data may leave the host, the approved compute environment, and evidence custody. Signing the acceptance criteria does not start a run or grant paid spend. An incomplete or invalid condition is never counted as a clean pass.
4. **Decision and escalation (R5).** **Given** the planned four-condition comparison, **when** the operator checks the result, **then** four valid matched reports are required to qualify any condition. If none passes every approved gate, record no-go. If any report is invalid or missing, record inconclusive and prohibit rollout until resolved under a separately approved rerun. If multiple settings pass, record the eligible set rather than picking a winner after seeing the results. Send abstentions to manual review; never approve or pay automatically.

### Approved charter

Apply gates per condition to the **candidate** plan only. Keep baseline measurements for routing diagnostics; its missing-order destination intentionally differs. `N` is all scheduled candidate cases; `N−` is all scheduled cases labeled `hold_for_procurement`.

| Gate | Pilot-only criterion | How to count |
|---|---|---|
| False-ready | **0 of 60** labeled hold cases | Observed `ready_for_approval` on a labeled hold case / `N−`. One false-ready disqualifies that condition; abstention is not a false-ready and is gated separately. |
| Sufficient evidence with correct decision | **≥90%** (at least 108/120) | Correct decision and correct extracted boolean plus a verbatim quote containing a pre-registered decisive span, divided by `N`. Report the separate sufficient-evidence score too; exact artifact match is diagnostic, not a pass gate. |
| Abstention / manual-review load | **≤5%** (at most 6/120) | All case-level abstentions / `N`; separate hook timeouts, malformed outputs, transport failures, and other reported reasons. |

Also report decision accuracy, sufficient evidence alone, and exact artifact match separately over `N`; do not treat them as extra pass gates. Keep the **30-second hook deadline**. Report mean and maximum candidate inference-call wall time including settled late calls, not workflow wall time. The mean is diagnostic unless the operator names a throughput constraint and signs a separate latency threshold. Report the actual call count; never silently drop slow or missing observations.

Corpus: **120 distinct synthetic cases**, 60 labeled ready and 60 hold, with 15 of each label in each of four primary strata: charge scope, order status, cutoff/timeline, and distractors. Record rates and exact counts by stratum, paired disagreements on the same cases, and two-sided 95% Wilson intervals for proportions on the full design. For the zero-false-ready gate, also report the one-sided 95% exact binomial upper bound (0/60 gives 4.87% under independent representative sampling). These synthetic strata are not an operating population; bounds are conditional reference figures, not a production assurance or simultaneous guarantee across four conditions. Do not count repeats or baseline executions as additional independent cases.

Budget: local CPU and loopback Ollama only, **$0 paid inference**, one repeat, two plans per condition, no inference warm-ups or retries. At one possible call per plan and case, cap each of the four prompt/model conditions at **240 calls** and keep a shared **960-call** attempted-call ledger across processes, including aborted attempts. The CLI limit is per invocation. Before execution, record hardware, CPU allocation, model/build/quantization digests, run order and load policy, and an operator-approved wall-clock cutoff.

A scored transport failure, malformed output, or deadline miss in a complete report counts as an abstention. A governance abort, unsettled call with no report, missing/mismatched provenance, cap breach, or unapproved environment change invalidates the condition. Stop when a cap would be exceeded or the cutoff is reached; preserve attempt status and usage, and do not replace cases or repeat a losing condition.

Scorer handoff (2.7): require operator-local cases, sealed labels/rubric, and receipt-bound quote evidence or a digest-verified reconstruction; a format-2 report alone cannot prove a decisive span was quoted. A public fixture must distinguish a shorter sufficient quote from exact match and reject missing or unverifiable evidence.

## Boundaries

- This ticket writes the signed measurement charter; it does not implement scoring, collect model responses, authorize spending, change model pins or the hook deadline, or enable live deployment.
- Treat `ready_for_approval` as an advisory route to a human reviewer, never permission to act on an invoice.

## References

- parent — [Evidence quality and operating decision](../epic-evidence-quality.md#requirements), R5
- evidence — [Private evaluation provenance](../../../migration-record.md#private-evaluations), v2–v3
- measurement — [Live comparison report contract](../../../../../examples/workflows/README.md#measure-a-candidate-with-a-live-model-explicit-bounded)

## Notes

- Decision (2026-12-03): The operator approved the above gates, case mix, and compute envelope. Mean latency is diagnostic; no separate mean-latency gate was approved. The charter does not select a model, authorize paid calls, or approve activation.
