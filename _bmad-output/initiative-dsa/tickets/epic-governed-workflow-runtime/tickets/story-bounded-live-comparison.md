---
id: 3
type: "story"
title: "Run a bounded live model comparison"
parent: "epic-governed-workflow-runtime"
covers: ["R3"]
sources: ["examples/workflows/README.md","https://github.com/lunarpulse/maos/pull/30"]
after: [2]
refined: true
hitl: false
risk: "high"
---

# Run a bounded live model comparison

## Description

An evaluator explicitly opts into governed live inference for comparison; runtime call limits, metering, and abstentions are visible without activating the candidate.

## Requirements

- R3 (parent epic): The real driver against a local test server enforces exact pins and the call budget, reports soft failures independently, and aborts without a report on governance failure.

## Boundaries

Historical scope only. This ticket does not authorize new live calls, deployment, or changes to supported models.

## References

- [Parent epic](../epic-governed-workflow-runtime.md)
- [Closure witness](../../../migration-record.md#closure-crosswalk)

## Notes

PR #30 merged as `562ab03e`. Five live CLI tests passed using the real driver and a fake local endpoint. The 12-case public replay control proved scoring and routing only, not real-model quality.
