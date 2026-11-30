---
id: 1
type: story
title: "Operator principal and door authorization"
parent: epic-24-multi-operator-control-plane-w9
covers: [R1]
sources: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-24-multi-operator-control-plane-w9.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/RELEASE-HOLDS.md"]
companions: []
after: []
refined: false
hitl: false
risk: high
---

# Operator principal and door authorization

## Description
Operator principal and door authorization — closes FR70, NFR-Ops-13, RELEASE-HOLDS v2.2 row 2.

## Requirements
Verify: Original AC1–AC4 hold; `cargo test -p maos-bin --test operator_plane_24` passes.

Criteria as recorded in the archived epic (section `24-1-operator-principal-and-door-authz`); refinement re-measures every cite and may tighten, not add uncited criteria.

1. AC1 (command): under SSO each door request carries an assertion and the principal is written into the completion row and the Approval Decision Log. Creates `cargo test -p maos-bin --test operator_plane_24` (exit line 1), which each later Epic 24 story extends.
2. AC2: Cedar evaluates operator × verb × target before submit; a deny is a typed 403 and a journal row.
3. AC3: without SSO the single bearer is one operator, and the output says so.
4. AC4: the legal-hold-release and collective-erase one-shots require the operator axis.

## Boundaries
Keep the parent epic's lane rules, decision 2 and exclusions. Code cites were measured at HEAD 1a57035e: One shared bearer compared in constant time (crates/maos-control/src/lib.rs:1064); loopback only (:697).

## References
- parent — _bmad-output/initiative-maos/tickets/epic-24-multi-operator-control-plane-w9/epic-24-multi-operator-control-plane-w9.md, Requirements R1
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-24-multi-operator-control-plane-w9.md, section 24-1-operator-principal-and-door-authz
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 24-1-operator-principal-and-door-authz
- provenance — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/RELEASE-HOLDS.md

## Notes
- Original size L; kernel-Δ forecast 0; writes its part of the ADR-062 amendment.
- Unknown: Global migration hold; epic not started. Before refinement completes, the create/refine step must re-measure every cite recorded at HEAD 1a57035e against the current base and may tighten, not add uncited, criteria.
- Re-measured 2026-11-30 at main 2398d24849a71d8f32d4c0790fe5c7b7d6011c18 (cites only; not a refinement): single shared bearer, constant-time compare now crates/maos-control/src/lib.rs:1226 (was :1064); loopback refusal now :862 (was :697); RELEASE-HOLDS v2.2 row 2 now RELEASE-HOLDS.md:80 (was :76). Still open. Exit target crates/maos-bin/tests/operator_plane_24.rs absent (exit still red).
