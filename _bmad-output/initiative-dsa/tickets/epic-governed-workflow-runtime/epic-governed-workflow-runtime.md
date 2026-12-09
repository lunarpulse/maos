---
type: epic
title: "Governed workflow runtime"
parent: initiative-dsa
covers: [R1, R2]
sources:
  - _bmad-output/initiative-dsa/initiative-dsa.md
  - examples/workflows/SESSION-HANDOFF.ko.md
  - examples/workflows/README.md
after: []
refined: true
status: in-progress
---

# Governed workflow runtime

## Description

Adopt the merged proof of local TOML workflow authoring, governed evidence handoff, and read-only candidate evaluation.

## Outcome

An operator can plan and approve a local workflow, exercise typed handoff with strict replay, and measure an unapplied candidate using explicitly bounded live inference.

## Requirements

- R1 (parent R1; PRs #24 and #25): Approve a digest-bound local topology; enforce current catalog permissions and typed, audited handoff.
- R2 (parent R1; PR #26): Compare baseline and candidate against identical labels without changing the deployment or exposing raw evidence in the comparison report.
- R3 (parent R2; PR #30): Use live inference only in `compare`; enforce exact pins and an explicit call cap; report metering and bounded outcome reasons.
- R4 (parent R2; PR #42): Abstain after the 30-second hook limit and drain in-flight work for up to 120 seconds with a valid call token; fail closed if the call does not settle.

## Done when

- The landed proof covers local execution, handoff authorization, no activation during comparison, and live call bounds.
- A delayed but settled provider response can yield an abstention and a complete comparison report; an unsettled response still fails closed.
- Operator closure records the exit evidence and remaining limitations. The imported leaves are done; this migration does not claim a separate epic retrospective.

## Boundaries

Single-host CLI, catalog-backed agents, no external effects, no kernel or ABI expansion. Runtime validates a nonblank verbatim substring, not whether it semantically supports a decision.

## References

- [Initiative](../../initiative-dsa.md)
- [Original handoff](../../../../examples/workflows/SESSION-HANDOFF.ko.md)
- [Migration evidence](../../migration-record.md#closure-crosswalk)
