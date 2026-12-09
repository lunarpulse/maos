---
id: 3
type: story
title: "Worker egress usage metering"
parent: epic-26-worker-fleet-w11
covers: [R3]
sources: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-26-worker-fleet-w11.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/deferred-work.md"]
companions: []
after: ["26.1", "27.2", epic-25-proof-you-can-run-w10]
refined: true
hitl: false
risk: medium
---

# Worker egress usage metering

## Description
Worker egress usage metering — closes deferred-work "Worker CLI spend through the egress proxy does not produce cost frames"; FR73 (metering).

## Requirements
Verify: `cargo test -p maos-journey-test --test journey_fleet`.

1. **AC1 — Worker metering (R3 / FR73).** Given two authenticated Workers, when each makes a provider inference request through its egress proxy, then the cost frame records the provider's returned usage at the requesting Worker's PID. When usage is unreadable, the Worker has an explicitly unknown row, not zero spend, a missing row or a charge to the other Worker.

## Boundaries
Metering is observability, not an invoice, budget admission or ledger-to-frame reconciliation. Preserve forwarding and credential isolation. Story 24.6's bound applies only to guarded priced driver attempts and assumes the provider honors its output ceiling.

## References
- parent — _bmad-output/initiative-maos/tickets/epic-26-worker-fleet-w11/epic-26-worker-fleet-w11.md, Requirements R3
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-26-worker-fleet-w11.md, section 26-3-worker-egress-usage-metering
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 26-3-worker-egress-usage-metering
- provenance — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/deferred-work.md

## Notes
- Original size M; kernel-Δ forecast 0; writes its part of the ADR-046 amendment.
- Decision (operator 2026-12-10, as recommended): D-26-3-01 permits a bounded observer on the authenticated proxy response stream; unreadable usage is unknown, never zero. Reading response bytes does not guarantee a recognizable usage record. See the [plan](story-worker-egress-usage-metering-plan.md#implementation-notes).
- Waits on 26.1 for the shared fleet journey; 27.2 supplies the usage-count semantics, and E25 supplies the outgoing preflight under its local-evidence ruling.
- Re-measured at `8233ef9d56`: archived `deferred-work.md:1518` → live `_bmad-output/implementation-artifacts/deferred-work.md:1519` (frozen copy `:1543`). The proxy forwards upstream body chunks without emitting usage; see the plan for measured anchors.
