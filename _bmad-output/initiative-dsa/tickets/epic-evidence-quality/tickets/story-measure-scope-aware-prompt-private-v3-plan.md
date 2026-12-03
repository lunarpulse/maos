---
title: "Measure the revised prompt and sufficient evidence on private set v3"
type: feature
ticket: 5
status: done
context: ["_bmad-output/initiative-dsa/tickets/epic-evidence-quality/epic-evidence-quality.md","_bmad-output/initiative-dsa/migration-record.md"]
---

## Intent

Require issuance for the current charges by the stated cutoff and score exact match separately from a pre-registered sufficient span.

## Boundaries & Constraints

Imported as historical work, not a new implementation or acceptance run.

## Tasks & Acceptance

Match both retained reports to the frozen case hash, check the prompt and rubric checksums separately, and derive decision, exact match, sufficiency, abstention, and latency. The reports do not bind prompt or rubric digests to their plan revisions.

## Verification

Both candidate plans scored 18/24 decisions and 17/24 sufficient evidence. Exact evidence was 12/24 vs 16/24; abstentions 1/24 vs 6/24 for 14B and 32B respectively. The report completed for both after 48 calls each across the two plans. No matched old-prompt arm was run.

[Closure crosswalk](../../../migration-record.md#closure-crosswalk).
