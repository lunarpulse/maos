---
title: "Run a bounded live model comparison"
type: feature
ticket: 3
status: done
context: ["_bmad-output/initiative-dsa/tickets/epic-governed-workflow-runtime/epic-governed-workflow-runtime.md","examples/workflows/README.md"]
---

## Intent

An evaluator explicitly opts into governed live inference for comparison; runtime call limits, metering, and abstentions are visible without activating the candidate.

## Boundaries & Constraints

Imported as historical work, not a new implementation or acceptance run.

## Tasks & Acceptance

The real driver against a local test server enforces exact pins and the call budget, reports soft failures independently, and aborts without a report on governance failure.

## Verification

PR #30 merged as `562ab03e`. Five live CLI tests passed using the real driver and a fake local endpoint. The 12-case public replay control proved scoring and routing only, not real-model quality.

[Closure crosswalk](../../../migration-record.md#closure-crosswalk).
