---
id: 4
type: story
title: "Worker workspace size cap"
parent: epic-26-worker-fleet-w11
covers: [R4]
sources: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-26-worker-fleet-w11.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/RELEASE-HOLDS.md"]
companions: []
after: []
refined: true
hitl: false
risk: low
---

# Worker workspace size cap

## Description
Worker workspace size cap — closes RELEASE-HOLDS row 20.

## Requirements
1. **AC1 — bound the Worker's writes at T3 spawn (R4).** Given a fresh workspace with a finite hard capacity and spare capacity on the filesystem holding the audit store, when a T3 Worker writes within the limit and then attempts to exceed it across files, the first output survives exit, but the excess cannot be persisted beyond the cap. The Worker cannot consume the backing filesystem's remaining space through this workspace; an independent audit write still succeeds. If the bound cannot be established, the Worker does not start. Commit a bounded over-cap write vector and show it fails with the actual cap disabled, not merely when a warning or an argv token is absent.

Verify at integration with the epic's single hermetic exit: `cargo test -p maos-journey-test --test journey_fleet` (created by 26.1).

## Boundaries
Keep the default and configured workspace roots, retained output and effect evidence, purge/residue reporting, and the post-run low-space warning. The warning, a different root, or a post-exit size check is not a cap. No fleet-wide retention quota or guarantee against unrelated writers; no change to image custody, no-pull policy, or the parent's lane exclusions.

## References
- parent — _bmad-output/initiative-maos/tickets/epic-26-worker-fleet-w11/epic-26-worker-fleet-w11.md, Requirements R4
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-26-worker-fleet-w11.md, section 26-4-worker-workspace-size-cap
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 26-4-worker-workspace-size-cap
- provenance — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/RELEASE-HOLDS.md
- release hold — `RELEASE-HOLDS.md:100`, Worker workspaces (not the separate pin-file row numbered 20).

## Notes
- Original size S–M; kernel-Δ forecast 0.
- Decisions: operator pull-forward, 2026-11-30; no E25 wait. On 2026-12-10, as recommended, the operator ruled for per-workspace project quotas rather than bounded mounts with copy-out, and explicit operator-provisioned limits with launch refused if absent or unverifiable. The adjacent plan records the story-specific preflight and rulings.
- Cite correction at `8233ef9d56`: live hold `:94` → `:98` → `:100`; frozen archive row `:101`. The hold remains open pending implementation and the proven-red vector.
