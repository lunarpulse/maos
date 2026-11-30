---
id: 7
type: story
title: "Peer identity rotation"
parent: epic-23-standards-interop-w8
covers: [R10]
sources: ["_bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-7-peer-identity-rotation.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/23-7-rotation-protocol-design-2026-11-26.md", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/23-7-rotation-protocol-design-revision-3.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-7-peer-identity-rotation-evidence/README.md"]
companions: []
after: [0]
refined: false
hitl: false
risk: high
---

# Peer identity rotation

## Description

Operators can perform honest best-effort single-leaf identity rotation with typed refusal and explicit manual recovery.

## Requirements

Verify: Obtain outstanding protocol and revised-AC decisions, then independently review and prove the resulting production protocol.

The frozen original contains the complete, verbatim criteria and subcriteria; each reference below incorporates that criterion, not just its heading. Later operator rulings and review dispositions in Notes govern conflicts.

1. **AC1** (R10): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-7-peer-identity-rotation.md#acceptance-criteria — original AC1 and all its subcriteria and proof obligations.
2. **AC2** (R10): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-7-peer-identity-rotation.md#acceptance-criteria — original AC2 and all its subcriteria and proof obligations.
3. **AC3** (R10): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-7-peer-identity-rotation.md#acceptance-criteria — original AC3 and all its subcriteria and proof obligations.
4. **AC4** (R10): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-7-peer-identity-rotation.md#acceptance-criteria — original AC4 and all its subcriteria and proof obligations.
5. **AC5** (R10): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-7-peer-identity-rotation.md#acceptance-criteria — original AC5 and all its subcriteria and proof obligations.
6. **AC6** (R10): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-7-peer-identity-rotation.md#acceptance-criteria — original AC6 and all its subcriteria and proof obligations.
7. **AC7** (R10): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-7-peer-identity-rotation.md#acceptance-criteria — original AC7 and all its subcriteria and proof obligations.
8. **AC8** (R10): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-7-peer-identity-rotation.md#acceptance-criteria — original AC8 and all its subcriteria and proof obligations.
9. **AC9** (R10): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-7-peer-identity-rotation.md#acceptance-criteria — original AC9 and all its subcriteria and proof obligations.
10. **AC10** (R10): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-7-peer-identity-rotation.md#acceptance-criteria — original AC10 and all its subcriteria and proof obligations.

## Boundaries

Keep the parent epic’s lane, security, release and frozen-migration boundaries. Historical test reports are evidence of their stated revisions, not fresh verification.

No claim of outage-free or bounded-outage recovery; ALT-2 and a new operator mutation verb are outside this story. Old AC text is historical and conflicts with the later ruling; revised ACs need approval.

## References

- parent — _bmad-output/initiative-maos/tickets/epic-23-standards-interop-w8/epic-23-standards-interop-w8.md, Requirements R10
- original story — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-7-peer-identity-rotation.md, Acceptance Criteria and Decisions
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 23-7
- provenance — _bmad-output/initiative-maos/archive-v6/planning-artifacts/23-7-rotation-protocol-design-2026-11-26.md
- provenance — _bmad-output/initiative-maos/archive-v6/planning-artifacts/23-7-rotation-protocol-design-revision-3.md
- provenance — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-7-peer-identity-rotation-evidence/README.md

## Notes

- Historical evidence: Paused branch e23-7-peer-rotation-2026-11-25 at 0ecb87ee is not a landing base. ALT-1 only, H=0, manual recovery; ALT-2 out of scope, v1.1.0 excludes 23-7. Revision 2 found unsound; revision 3 records independent engineering re-review but is not approved for implementation. ADR-062 remains intact; ADR-063 is ratified and requires a dated amendment where appropriate.
- Unknown: Global migration hold; revision 3 section 6 operator decisions and revised acceptance criteria remain required before implementation on a fresh main branch; resolve applicable policy gaps and secure independent design approval, not merely engineering review.
