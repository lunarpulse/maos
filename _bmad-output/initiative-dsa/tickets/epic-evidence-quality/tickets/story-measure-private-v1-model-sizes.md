---
id: 3
type: "story"
title: "Measure three model sizes on private set v1"
parent: "epic-evidence-quality"
covers: ["R3"]
sources: ["_bmad-output/initiative-dsa/migration-record.md"]
after: [2]
refined: true
hitl: false
risk: "low"
---

# Measure three model sizes on private set v1

## Description

Compare Llama 3.1 8B and Qwen 2.5 14B/32B on the same 24 synthetic excerpts under the initial strict prompt.

## Requirements

- R3 (parent epic): Each retained candidate report identifies the frozen v1 case hash and 24 scheduled cases; report exact evidence, decision, and mean call latency by model.

## Boundaries

Historical scope only. This ticket does not authorize new live calls, deployment, or changes to supported models.

## References

- [Parent epic](../epic-evidence-quality.md)
- [Closure witness](../../../migration-record.md#closure-crosswalk)

## Notes

The privately retained reports show candidate decisions 21/24, 22/24, and 21/24; exact evidence 10/24, 12/24, and 17/24 respectively. A slow 32B baseline call separately exposed the original token expiry. See the migration record for report custody and limits.
