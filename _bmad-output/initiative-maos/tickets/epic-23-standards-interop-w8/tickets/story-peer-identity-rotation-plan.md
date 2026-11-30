---
title: "Peer identity rotation"
type: feature
ticket: 7
status: in-progress
blocked_at: "2026-11-29"
blocked_reason: "Global migration hold; revision 3 section 6 operator decisions and revised acceptance criteria remain required before implementation on a fresh main branch; resolve applicable policy gaps and secure independent design approval, not merely engineering review."
risk: high
---

# Peer identity rotation — migrated historical plan

## Intent

Operators can perform honest best-effort single-leaf identity rotation with typed refusal and explicit manual recovery.

## Boundaries & Constraints

The exact original acceptance criteria and decisions remain in _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-7-peer-identity-rotation.md#acceptance-criteria; preserve all subcriteria and later rulings. This record does not represent a new plan approval.

## Implementation Notes

Paused branch e23-7-peer-rotation-2026-11-25 at 0ecb87ee is not a landing base. ALT-1 only, H=0, manual recovery; ALT-2 out of scope, v1.1.0 excludes 23-7. Revision 2 found unsound; revision 3 records independent engineering re-review but is not approved for implementation. ADR-062 remains intact; ADR-063 is ratified and requires a dated amendment where appropriate.

## Verification

Obtain outstanding protocol and revised-AC decisions, then independently review and prove the resulting production protocol.

Historical tracker: _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml.

- _bmad-output/initiative-maos/archive-v6/planning-artifacts/23-7-rotation-protocol-design-2026-11-26.md
- _bmad-output/initiative-maos/archive-v6/planning-artifacts/23-7-rotation-protocol-design-revision-3.md
- _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-7-peer-identity-rotation-evidence/README.md
