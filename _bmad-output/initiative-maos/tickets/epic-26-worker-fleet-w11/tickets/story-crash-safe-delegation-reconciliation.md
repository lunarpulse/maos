---
id: 2
type: story
title: "Crash-safe delegation reconciliation"
parent: epic-26-worker-fleet-w11
covers: [R2]
sources: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-26-worker-fleet-w11.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/RELEASE-HOLDS.md"]
companions: []
after: []
refined: false
hitl: false
risk: medium
---

# Crash-safe delegation reconciliation

## Description
Crash-safe delegation reconciliation — closes RELEASE-HOLDS row 10.

## Requirements
Verify: Original AC1 holds on a signed-T3 substrate with no skipped witness: `cargo test --locked -p maos-bin --test two_host_delegation_2b` passes, including the pre-launch crash cut (zero Worker launches), the post-launch crash cut (one launch, no relaunch) and preservation of a sealed non-success verdict, each orphan settled only against one durable origin receipt. Landing also requires `cargo run --locked -p xtask -- prepush` exit 0, the hosted signed-T3 matrix on the final tree and committed proven-red evidence under docs/testing/proof-contract.md; RELEASE-HOLDS row 10 stays open until then. The epic exit `journey_fleet` is created and owned by 26.1 and is not a 26.2 criterion.

Criteria as recorded in the archived epic (section `26-2-crash-safe-delegation-reconciliation`); refinement re-measures every cite and may tighten, not add uncited criteria.

1. AC1 (command): after a kill between journal(Written) and the spawn, the next boot re-dispatches the task or delivers task.orphaned to the originator.

## Boundaries
Keep the parent epic's lane rules, decision 2 and exclusions. Code cites were measured at HEAD 1a57035e: Row 10: the delegation crash window between journal(Written) and the Worker spawn is bounded, not closed.

## References
- parent — _bmad-output/initiative-maos/tickets/epic-26-worker-fleet-w11/epic-26-worker-fleet-w11.md, Requirements R2
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-26-worker-fleet-w11.md, section 26-2-crash-safe-delegation-reconciliation
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 26-2-crash-safe-delegation-reconciliation
- provenance — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/RELEASE-HOLDS.md

## Notes
- Original size M; kernel-Δ forecast 0.
- Unknown: Pulled forward by operator 2026-11-30 into the next bundled release (no E25 wait). Refinement must re-measure cites, settle whether the 19-6 re-dispatch / task.orphaned machinery applies to the j1 delegation path, and preflight in place of the E25 retrospective.
- Re-measured 2026-11-30 at main 2398d24849a71d8f32d4c0790fe5c7b7d6011c18 (cites only; not a refinement): RELEASE-HOLDS row 10 now RELEASE-HOLDS.md:88 (was :84); still bounded, not closed. The 19-6 orchestrator-root re-dispatch and task.orphaned machinery (crates/maos-bin/src/orchestrator_root.rs:742-778, :945-968) exists for epic sections; reuse for the j1 delegation path is unverified [INFERENCE].
