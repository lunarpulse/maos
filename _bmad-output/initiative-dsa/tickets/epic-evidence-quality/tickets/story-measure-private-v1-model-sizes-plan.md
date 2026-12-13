---
title: "Measure three model sizes on private set v1"
type: feature
ticket: 3
status: done
context: ["_bmad-output/initiative-dsa/tickets/epic-evidence-quality/epic-evidence-quality.md","_bmad-output/initiative-dsa/migration-record.md"]
---

## Intent

Compare Llama 3.1 8B and Qwen 2.5 14B/32B on the same 24 synthetic excerpts under the initial strict prompt.

## Boundaries & Constraints

Imported as historical work, not a new implementation or acceptance run.

## Tasks & Acceptance

Each retained candidate report identifies the frozen v1 case hash and 24 scheduled cases; report exact evidence, decision, and mean call latency by model.

## Verification

The privately retained reports show candidate decisions 21/24, 22/24, and 21/24; exact evidence 10/24, 12/24, and 17/24 respectively. A slow 32B baseline call separately exposed the original token expiry. See the migration record for report custody and limits.

[Closure crosswalk](../../../migration-record.md#closure-crosswalk).
