---
id: 3
type: story
title: "Worker egress usage metering"
parent: epic-26-worker-fleet-w11
covers: [R3]
sources: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-26-worker-fleet-w11.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/deferred-work.md"]
companions: []
after: ["27.2", epic-25-proof-you-can-run-w10]
refined: false
hitl: false
risk: medium
---

# Worker egress usage metering

## Description
Worker egress usage metering — closes deferred-work "Worker CLI spend through the egress proxy does not produce cost frames"; FR73 (metering).

## Requirements
Verify: Original AC1–AC1 hold; `cargo test -p maos-journey-test --test journey_fleet` passes.

Criteria as recorded in the archived epic (section `26-3-worker-egress-usage-metering`); refinement re-measures every cite and may tighten, not add uncited criteria.

1. AC1 (command): the egress proxy emits a cost frame at the Worker's pid from the usage the provider returns; an unreadable usage is a row marked unknown.

## Boundaries
Keep the parent epic's lane rules, decision 2 and exclusions. Code cites were measured at HEAD 1a57035e: Egress proxy crates/maos-egress/src/proxy.rs; Worker CLI spend through it produces no cost frame.

## References
- parent — _bmad-output/initiative-maos/tickets/epic-26-worker-fleet-w11/epic-26-worker-fleet-w11.md, Requirements R3
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-26-worker-fleet-w11.md, section 26-3-worker-egress-usage-metering
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 26-3-worker-egress-usage-metering
- provenance — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/deferred-work.md

## Notes
- Original size M; kernel-Δ forecast 0; writes its part of the ADR-046 amendment.
- Open D-row: whether the proxy sees response bodies [INFERENCE]; resolve at refinement before acceptance criteria are final.
- Unknown: Global migration hold; epic not started. Before refinement completes, the create/refine step must re-measure every cite recorded at HEAD 1a57035e against the current base and may tighten, not add uncited, criteria.
- Re-measured 2026-11-30 at main 2398d24849a71d8f32d4c0790fe5c7b7d6011c18 (cites only; not a refinement): crates/maos-egress/src/proxy.rs present with no cost-frame emission; the deferred-work entry is _bmad-output/implementation-artifacts/deferred-work.md:1519 on main (was :1518). The D-row on response-body visibility stays open.
