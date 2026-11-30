---
id: 3
type: story
title: "Interactive approval hold"
parent: epic-24-multi-operator-control-plane-w9
covers: [R3]
sources: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-24-multi-operator-control-plane-w9.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml"]
companions: []
after: [1]
refined: false
hitl: false
risk: high
---

# Interactive approval hold

## Description
Interactive approval hold — closes FR72.

## Requirements
Verify: Original AC1–AC3 hold; `cargo test -p maos-bin --test operator_plane_24` passes.

Criteria as recorded in the archived epic (section `24-3-interactive-approval-hold`); refinement re-measures every cite and may tighten, not add uncited criteria.

1. AC1 (command): a RequireApproval decision records a pending approval with a TTL; `maosctl approve <id> --intent "<why>"` or `deny` resolves it; the approval row names the operator and intent and is written before any mint.
2. AC2: the Spirit receives the existing capability-denied and succeeds on retry inside the approved window; no contract change (decision 2).
3. AC3: expiry is a denial.

## Boundaries
Keep the parent epic's lane rules, decision 2 and exclusions. Code cites were measured at HEAD 1a57035e: RequireApproval → CapError::PolicyDenied (crates/maos-kernel-core/src/capability/mod.rs:221-223); auto-allow ApprovalManager constructed at crates/maos-bin/src/main.rs:3443 with no production prompt caller.

## References
- parent — _bmad-output/initiative-maos/tickets/epic-24-multi-operator-control-plane-w9/epic-24-multi-operator-control-plane-w9.md, Requirements R3
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-24-multi-operator-control-plane-w9.md, section 24-3-interactive-approval-hold
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 24-3-interactive-approval-hold

## Notes
- Original size L; kernel-Δ forecast 0…+120 tokei [INFERENCE]; the lane's only kernel-touching story (lane rule 1).
- Unknown: Global migration hold; epic not started. Before refinement completes, the create/refine step must re-measure every cite recorded at HEAD 1a57035e against the current base and may tighten, not add uncited, criteria.
- Re-measured 2026-11-30 at main 2398d24849a71d8f32d4c0790fe5c7b7d6011c18 (cites only; not a refinement): RequireApproval → CapError::PolicyDenied unchanged at crates/maos-kernel-core/src/capability/mod.rs:221-223. The auto-allow ApprovalManager and crates/maos-kernel-core/src/security/approval.rs were deleted by 1bf300c7 (21-10, I4), so the main.rs:3443 cite is obsolete and the decision-2 precondition holds. Spirit contract capability-denied at wit/spirit.wit:347 and :381.
