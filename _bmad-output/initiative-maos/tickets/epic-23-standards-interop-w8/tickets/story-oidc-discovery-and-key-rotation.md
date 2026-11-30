---
id: 2
type: story
title: "OIDC discovery and key rotation"
parent: epic-23-standards-interop-w8
covers: [R3]
sources: ["_bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-2-oidc-discovery-and-key-rotation.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-2-oidc-discovery.md"]
companions: []
after: [0, "0b"]
refined: true
hitl: false
risk: high
---

# OIDC discovery and key rotation

## Description

OIDC discovery refreshes rotated keys and fails closed while preserving static-key posture.

## Requirements

Verify: Review original AC1–AC5, acceptance limits, and merged PR #68.

The frozen original contains the complete, verbatim criteria and subcriteria; each reference below incorporates that criterion, not just its heading. Later operator rulings and review dispositions in Notes govern conflicts.

1. **AC1** (R3): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-2-oidc-discovery-and-key-rotation.md#acceptance-criteria — original AC1 and all its subcriteria and proof obligations.
2. **AC2** (R3): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-2-oidc-discovery-and-key-rotation.md#acceptance-criteria — original AC2 and all its subcriteria and proof obligations.
3. **AC3** (R3): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-2-oidc-discovery-and-key-rotation.md#acceptance-criteria — original AC3 and all its subcriteria and proof obligations.
4. **AC4** (R3): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-2-oidc-discovery-and-key-rotation.md#acceptance-criteria — original AC4 and all its subcriteria and proof obligations.
5. **AC5** (R3): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-2-oidc-discovery-and-key-rotation.md#acceptance-criteria — original AC5 and all its subcriteria and proof obligations.

## Boundaries

Keep the parent epic’s lane, security, release and frozen-migration boundaries. Historical test reports are evidence of their stated revisions, not fresh verification.

## References

- parent — _bmad-output/initiative-maos/tickets/epic-23-standards-interop-w8/epic-23-standards-interop-w8.md, Requirements R3
- original story — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-2-oidc-discovery-and-key-rotation.md, Acceptance Criteria and Decisions
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 23-2
- provenance — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-2-oidc-discovery.md

## Notes

- Historical evidence: PR #68 merge 41e9cd61; independent GPT reviews are the basis. Operator accepted items A–I as documented limitations on 2026-11-26; see tracker and RELEASE-HOLDS 23-2.a–g.
- Source conflict: the short-name original is a moved-file pointer, not a second story; the tracker and long-name original name the one landed story.
