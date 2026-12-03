---
id: 5
type: "story"
title: "Measure the revised prompt and sufficient evidence on private set v3"
parent: "epic-evidence-quality"
covers: ["R4"]
sources: ["_bmad-output/initiative-dsa/migration-record.md"]
after: [4]
refined: true
hitl: false
risk: "low"
---

# Measure the revised prompt and sufficient evidence on private set v3

## Description

Require issuance for the current charges by the stated cutoff and score exact match separately from a pre-registered sufficient span.

## Requirements

- R4 (parent epic): Match both retained reports to the frozen case hash, check the prompt and rubric checksums separately, and derive decision, exact match, sufficiency, abstention, and latency. The reports do not bind prompt or rubric digests to their plan revisions.

## Boundaries

Historical scope only. This ticket does not authorize new live calls, deployment, or changes to supported models.

## References

- [Parent epic](../epic-evidence-quality.md)
- [Closure witness](../../../migration-record.md#closure-crosswalk)

## Notes

Both candidate plans scored 18/24 decisions and 17/24 sufficient evidence. Exact evidence was 12/24 vs 16/24; abstentions 1/24 vs 6/24 for 14B and 32B respectively. The report completed for both after 48 calls each across the two plans. No matched old-prompt arm was run.
