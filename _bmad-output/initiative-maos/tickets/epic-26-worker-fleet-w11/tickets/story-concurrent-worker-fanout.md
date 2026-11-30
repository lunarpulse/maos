---
id: 1
type: story
title: "Concurrent Worker fan-out"
parent: epic-26-worker-fleet-w11
covers: [R1]
sources: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-26-worker-fleet-w11.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml"]
companions: []
after: [epic-25-proof-you-can-run-w10]
refined: false
hitl: false
risk: high
---

# Concurrent Worker fan-out

## Description
Concurrent Worker fan-out — closes NFR-Perf-8.

## Requirements
Verify: Original AC1–AC3 hold; `cargo test -p maos-journey-test --test journey_fleet` passes.

Criteria as recorded in the archived epic (section `26-1-concurrent-worker-fanout`); refinement re-measures every cite and may tighten, not add uncited criteria.

1. AC1 (command): `maos run <topology> --epic <file> --parallel N` runs up to N declared-independent sections at once; N = 1 keeps today's order. Creates `cargo test -p maos-journey-test --test journey_fleet` (exit line 1).
2. AC2: with the fixture CLI and N = 50, zero tasks are dropped; latency is recorded, not gated.
3. AC3: dependent sections still receive the prior distillate.

## Boundaries
Keep the parent epic's lane rules, decision 2 and exclusions. Code cites were measured at HEAD 1a57035e: Each Worker runs inside block_in_place (crates/maos-bin/src/main.rs:5661); fixture CLI worker-cli-fixture in SUPPORTED_WORKER_CLIS (crates/maos-bin/src/worker_cli.rs:943-944).

## References
- parent — _bmad-output/initiative-maos/tickets/epic-26-worker-fleet-w11/epic-26-worker-fleet-w11.md, Requirements R1
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-26-worker-fleet-w11.md, section 26-1-concurrent-worker-fanout
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 26-1-concurrent-worker-fanout

## Notes
- Original size L; kernel-Δ forecast 0.
- Unknown: Global migration hold; epic not started. Before refinement completes, the create/refine step must re-measure every cite recorded at HEAD 1a57035e against the current base and may tighten, not add uncited, criteria.
- Re-measured 2026-11-30 at main 2398d24849a71d8f32d4c0790fe5c7b7d6011c18 (cites only; not a refinement): the Worker call inside block_in_place is now crates/maos-bin/src/main.rs:5977 (was :5661); SUPPORTED_WORKER_CLIS unchanged at crates/maos-bin/src/worker_cli.rs:943-944; no --parallel flag; crates/maos-journey-test/tests/journey_fleet.rs absent (exit still red).
