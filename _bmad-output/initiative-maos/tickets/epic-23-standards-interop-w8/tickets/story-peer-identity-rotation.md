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

Verify: Obtain independent design approval for the operator-ratified revision-3 protocol, then prove its revised AC1–AC10 and preserved historical obligations on the production path from a fresh base.

The operator-ratified [revision 3, §§6–7](../../../archive-v6/planning-artifacts/23-7-rotation-protocol-design-revision-3.md#6-acceptance-changes-and-decision-boundary) and dated rulings in the [plan](story-peer-identity-rotation-plan.md) control conflicts. The 2026-12-06 ruling amends AC5 to `peer_san = off` only; `required` is unimplemented and unclaimed. Original criteria supply unchanged obligations.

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

No claim of outage-free or bounded-outage recovery; ALT-2 and a new operator mutation verb are outside this story. The revised ACs and closure claim boundaries are now approved; actual proof and the technical plan checkpoint remain required.

## References

- parent — _bmad-output/initiative-maos/tickets/epic-23-standards-interop-w8/epic-23-standards-interop-w8.md, Requirements R10
- original story — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-7-peer-identity-rotation.md, Acceptance Criteria and Decisions
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 23-7
- provenance — _bmad-output/initiative-maos/archive-v6/planning-artifacts/23-7-rotation-protocol-design-2026-11-26.md
- provenance — _bmad-output/initiative-maos/archive-v6/planning-artifacts/23-7-rotation-protocol-design-revision-3.md
- provenance — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-7-peer-identity-rotation-evidence/README.md

## Notes

- Historical evidence: Paused branch e23-7-peer-rotation-2026-11-25 at 0ecb87ee is not a landing base. ALT-1 only, H=0, manual recovery; ALT-2 out of scope, v1.1.0 excludes 23-7. Revision 2 found unsound; revision 3 records independent engineering re-review but is not approved for implementation. ADR-062 remains intact; ADR-063 is ratified and requires a dated amendment where appropriate.
- Decision (operator, 2026-12-05): The revision-3 acceptance criteria and eight policy defaults are recorded in the plan. No change to the release exclusion or existing proof gates.
- Decision (operator, 2026-12-06): AC5 is amended to flat `peer_san = off` only. SAN-required witnesses are not required for this story; `required` is unimplemented and unclaimed.
- Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.
- Residuals: P12a/P12b/P12c remain GREEN without a TLS validity-clock witness; A8 is an absence-witness limit; R60 and P19 are timeout-red, not proof. The unconfirmed `apply_exclusive` RepairOnly→Advance observation awaits operator decision; L6, L1–L3 and the ungated no-arbiter arm remain open. SAN-required is unimplemented and unclaimed. The same 28 no-default test targets fail on base and candidate, and the cert-rotation-trigger gate is unregistered on both; `check-test-budget` awaits nextest junit and hosted confirmation. See the plan for named evidence and boundaries.
