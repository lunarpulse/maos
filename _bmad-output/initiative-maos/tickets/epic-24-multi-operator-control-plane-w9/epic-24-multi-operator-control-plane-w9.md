---
type: epic
title: "Multi-Operator Control Plane (W9)"
parent: initiative-maos
covers: [R2]
sources: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-24-multi-operator-control-plane-w9.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/sprint-change-proposal-2026-11-13.md"]
companions: []
after: [epic-23-standards-interop-w8]
risk: high
---

# Multi-Operator Control Plane (W9)

## Description
Third Enterprise-Fit lane epic. A named operator and a policy decision on every door command; one inbox; approvals that wait for a human; budgets; automatic containment. Created by correct-course 2026-11-13 (SCP 2026-11-13, operator-approved). 6 stories keep their original keys; the archived tracker is the status authority and records all of them as backlog.

## Outcome
Every mutating door command names an operator and passes an operator-policy decision; pending decisions surface in one inbox; approvals hold for a human; budgets and containment act as policy.

## Requirements
- R1 (parent R2; v6 24-1-operator-principal-and-door-authz): Operator principal and door authorization — closes FR70, NFR-Ops-13, RELEASE-HOLDS v2.2 row 2.
- R2 (parent R2; v6 24-2-needs-you-inbox): The needs-you inbox — closes FR71 (inbox).
- R3 (parent R2; v6 24-3-interactive-approval-hold): Interactive approval hold — closes FR72.
- R4 (parent R2; v6 24-4-policy-driven-containment): Policy-driven containment — closes FR74.
- R5 (parent R2; v6 24-5-per-spirit-pdp-subjects): Per-Spirit PDP subjects — closes runbook docs/runbooks/ent-1-enterprise-daemon-posture.md:181 ("PDP subject granularity is per-posture").
- R6 (parent R2; v6 24-6-budgets-as-policy): Budgets as policy — closes FR73, NFR-Cost-2.

## Constraints
- Epic 23 closed and the Epic 23 retrospective preflights this epic (lane rule 6).
- 24.1 comes first: it creates the exit target and the operator principal; 24.3 AC1 and 24.6 AC2 write approval rows that name an operator.
- 24.6 reads spend from cost frames produced by 27.2 (reasoning-model adapter S2).
- Decision 2 (SCP 2026-11-13 §3): interactive approval is built with no Spirit-contract change; the Spirit keeps receiving capability-denied and succeeds on retry once approved. The unused auto-allow path is removed inside 21-10a I4 work.
- ADR-062 amendment: 22-4, 24.1. ADR-046 amendment: 24.6, 26.3.
- Lane rules (SCP 2026-11-13 §4): adapters stay outside the kernel behind existing ports (24.3 is the only kernel-touching story); no new xtask gate; one hermetic exit per epic; each external standard pinned by version and re-read; a control is wired or labelled; each epic preflighted at the previous retrospective.
- Confidence rules 1–11 of the Epic 21 file bind and are not repeated.
- Kernel-Δ: 24.3 only, forecast 0…+120 tokei [INFERENCE]; every other story forecast 0; measured at landing.

## Done when
- Each story's original acceptance criteria hold with independent review and recorded limits.
- `cargo test -p maos-bin --test operator_plane_24` passes. Created by 24.1 AC1 and extended by each later Epic 24 story; red at 1a57035e (no such target).
- The epic retrospective is held as a refinement session that preflights the next epic; it is not implied by story completion.

## Boundaries
Closes: FR70 and NFR-Ops-13, FR71, FR72, FR74, FR73 and NFR-Cost-2; runbook ent-1-enterprise-daemon-posture.md:181 (PDP subject granularity per posture); RELEASE-HOLDS v2.2 Reza claim-boundary row 2 → 24.1. The migration changes records only; archived inputs are frozen evidence, not dispatch authority.

## References
- parent — _bmad-output/initiative-maos/initiative-maos.md, Requirements R2
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-24-multi-operator-control-plane-w9.md, Stories and Dependencies
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, epic-24
- proposal — _bmad-output/initiative-maos/archive-v6/planning-artifacts/sprint-change-proposal-2026-11-13.md, §3–§6

## Notes
- Unknown: Global migration hold; epic not started. Before refinement completes, the create/refine step must re-measure every cite recorded at HEAD 1a57035e against the current base and may tighten, not add uncited, criteria.
- Decision: ticket risk is mapped from the original size (L→high, M→medium, S–M→low); it is a migration assessment, not a source ruling.
