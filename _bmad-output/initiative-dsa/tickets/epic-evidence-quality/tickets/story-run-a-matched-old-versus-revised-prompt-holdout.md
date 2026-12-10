---
id: 8
type: story
title: "Run a matched old-versus-revised prompt holdout"
parent: epic-evidence-quality
covers: [R6]
after: [7]
refined: true
hitl: true
risk: medium
---

# Run a matched old-versus-revised prompt holdout

## Description

Compare both prompts with both Qwen sizes on one new sealed corpus, using the same routing, pinned builds and weights, scoring, and 30-second deadline. Record enough environment and run-order data to interpret latency without reusing v1–v3 as unseen.

## Requirements

1. **Blind paired sample (R6).** Given v1–v4 have been seen, when the evaluator prepares v5, then an independent review confirms the approved 120-case, four-stratum allocation and decisive spans. Freeze case, rubric, and original prompt hashes before executing any arm.
2. **Comparable conditions (R6).** Given the approved charter, when both prompts are applied to both models, then all four conditions use one repeat, the same case order, plans, CPU allocation, runtime build, quantization, and 30-second hook deadline. Record execution order, model and binary identities, the exact rendered catalogs, plan digests, timing, and provenance for each report.
3. **Bounded live execution (R6).** Given the operator authorizes local evaluation under the charter, when the experiment starts, then use loopback inference only, with no warm-up calls or retries. Record every attempted call even if a whole condition fails, and stop at the approved call and time limits. An invalid or missing condition stays visible and cannot become an eligible result.
4. **Auditable output (R6).** Given the four condition records, when the evaluator analyzes the results, then report per-condition paired decisions, false-ready, exact, sufficient, abstention by reason, missed deadlines, actual latency including settled late calls, and usage. Preserve reports and provenance outside Git, and delete temporary inference runtime and weights after verification.

## Boundaries

No deployment, paid provider, threshold changes, model enablement, or publishing of any case-level artifact. Keep fixed order and account for order or cold-start effects; this single-machine experiment does not establish production latency.

## References

- parent — [Evidence quality and operating decision](../epic-evidence-quality.md#requirements), R6
- charter — [Approved acceptance gates and measurement restrictions](story-set-invoice-pilot-acceptance-criteria-before-live-evaluation.md#approved-charter)
- scorer — [Receipt-bound reproducibility contract](story-make-the-private-evaluation-reproducible-without-publishing.md#requirements)
- runtime — [Governed live evaluation](../../../../../examples/workflows/README.md#measure-a-candidate-with-a-live-model-explicit-bounded)
