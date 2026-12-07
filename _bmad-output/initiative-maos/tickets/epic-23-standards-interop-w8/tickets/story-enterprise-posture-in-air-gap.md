---
id: 6
type: story
title: "Enterprise posture in air-gap"
parent: epic-23-standards-interop-w8
covers: [R9]
sources: ["_bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-6-enterprise-posture-in-air-gap.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/release-v1.1.0-runbook-2026-11-26.md"]
companions: []
after: [2]
refined: true
hitl: false
risk: high
---

# Enterprise posture in air-gap

## Description

The shipped default build supports enterprise posture under a zero-outbound netns witness and online adapters are separately removable.

## Requirements

Verify: Run original AC1–AC7, including default-build netns witness and network,wasm-host without online-adapters.

The frozen original contains the complete, verbatim criteria and subcriteria; each reference below incorporates that criterion, not just its heading. Later operator rulings and review dispositions in Notes govern conflicts.

1. **AC1** (R9): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-6-enterprise-posture-in-air-gap.md#acceptance-criteria — original AC1 and all its subcriteria and proof obligations.
2. **AC2** (R9): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-6-enterprise-posture-in-air-gap.md#acceptance-criteria — original AC2 and all its subcriteria and proof obligations.
3. **AC3** (R9): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-6-enterprise-posture-in-air-gap.md#acceptance-criteria — original AC3 and all its subcriteria and proof obligations.
4. **AC4** (R9): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-6-enterprise-posture-in-air-gap.md#acceptance-criteria — original AC4 and all its subcriteria and proof obligations.
5. **AC5** (R9): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-6-enterprise-posture-in-air-gap.md#acceptance-criteria — original AC5 and all its subcriteria and proof obligations.
6. **AC6** (R9): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-6-enterprise-posture-in-air-gap.md#acceptance-criteria — original AC6 and all its subcriteria and proof obligations.
7. **AC7** (R9): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-6-enterprise-posture-in-air-gap.md#acceptance-criteria — original AC7 and all its subcriteria and proof obligations.

## Boundaries

Keep the parent epic’s lane, security, release and frozen-migration boundaries. Historical test reports are evidence of their stated revisions, not fresh verification.

## References

- parent — _bmad-output/initiative-maos/tickets/epic-23-standards-interop-w8/epic-23-standards-interop-w8.md, Requirements R9
- original story — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-6-enterprise-posture-in-air-gap.md, Acceptance Criteria and Decisions
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 23-6
- provenance — _bmad-output/initiative-maos/archive-v6/planning-artifacts/release-v1.1.0-runbook-2026-11-26.md

## Notes

Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.

Residuals: netns witness and its hosted plants not run; cargo deny advisories fail identically on clean base and candidate (pre-existing wasmtime advisories); shellcheck not run (not installed); LOW findings L2, L4, L5, L7, L8 and L12 remain open. AC6 integration with 23.4 and the 23-6.b hold-row rewrite remain landing-time obligations. Evidence: orchestrator-observed local run (hosted CI not run); details and AC readiness are in the companion plan.

- Historical evidence: D-23-6-01/02 and 03–11 confirmed; D-23-6-03 A starts after 23-2, not 23-5. Static JWKS, local key, file sink; later adapters extend matrix and witness. The air-gap feature is compile-shape only, not the security boundary.
- Decision (operator, 2026-12-05): local baseline starts after 23.2, without waiting for a release tag or another adapter. Keep the default-binary zero-outbound namespace witness separate from the no-online compile profile, and retain release prerequisites for landing.
- The v1.1.0 tag and formal release closure remain external landing gates; the 23-2 merge does not satisfy them. Local completion is qualified by the ruling and residuals above.
