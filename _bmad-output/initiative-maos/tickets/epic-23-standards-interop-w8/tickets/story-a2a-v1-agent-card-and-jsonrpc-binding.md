---
id: 5
type: story
title: "A2A v1 Agent Card and JSON-RPC binding"
parent: epic-23-standards-interop-w8
covers: [R8]
sources: ["_bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-5-a2a-v1-agent-card-and-jsonrpc-binding.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/release-v1.1.0-runbook-2026-11-26.md"]
companions: []
after: [2]
refined: true
hitl: false
risk: high
---

# A2A v1 Agent Card and JSON-RPC binding

## Description

Signed per-Spirit cards and consented A2A v1 tasks interoperate with authorized MCP and ACP in one hermetic session.

## Requirements

Verify: Run original AC1–AC10, including cargo test -p maos-journey-test --test interop_session_23.

The frozen original contains the complete, verbatim criteria and subcriteria; each reference below incorporates that criterion, not just its heading. Later operator rulings and review dispositions in Notes govern conflicts.

1. **AC1** (R8): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-5-a2a-v1-agent-card-and-jsonrpc-binding.md#acceptance-criteria — original AC1 and all its subcriteria and proof obligations.
2. **AC2** (R8): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-5-a2a-v1-agent-card-and-jsonrpc-binding.md#acceptance-criteria — original AC2 and all its subcriteria and proof obligations.
3. **AC3** (R8): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-5-a2a-v1-agent-card-and-jsonrpc-binding.md#acceptance-criteria — original AC3 and all its subcriteria and proof obligations.
4. **AC4** (R8): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-5-a2a-v1-agent-card-and-jsonrpc-binding.md#acceptance-criteria — original AC4 and all its subcriteria and proof obligations.
5. **AC5** (R8): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-5-a2a-v1-agent-card-and-jsonrpc-binding.md#acceptance-criteria — original AC5 and all its subcriteria and proof obligations.
6. **AC6** (R8): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-5-a2a-v1-agent-card-and-jsonrpc-binding.md#acceptance-criteria — original AC6 and all its subcriteria and proof obligations.
7. **AC7** (R8): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-5-a2a-v1-agent-card-and-jsonrpc-binding.md#acceptance-criteria — original AC7 and all its subcriteria and proof obligations.
8. **AC8** (R8): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-5-a2a-v1-agent-card-and-jsonrpc-binding.md#acceptance-criteria — original AC8 and all its subcriteria and proof obligations.
9. **AC9** (R8): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-5-a2a-v1-agent-card-and-jsonrpc-binding.md#acceptance-criteria — original AC9 and all its subcriteria and proof obligations.
10. **AC10** (R8): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-5-a2a-v1-agent-card-and-jsonrpc-binding.md#acceptance-criteria — original AC10 and all its subcriteria and proof obligations.

## Boundaries

Keep the parent epic’s lane, security, release and frozen-migration boundaries. Historical test reports are evidence of their stated revisions, not fresh verification.

## References

- parent — _bmad-output/initiative-maos/tickets/epic-23-standards-interop-w8/epic-23-standards-interop-w8.md, Requirements R8
- original story — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-5-a2a-v1-agent-card-and-jsonrpc-binding.md, Acceptance Criteria and Decisions
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 23-5
- provenance — _bmad-output/initiative-maos/archive-v6/planning-artifacts/release-v1.1.0-runbook-2026-11-26.md

## Notes

- Historical evidence: A2A v1.0.1 tag 3303592588e3, wire 1.0; D-23-5-09–29 confirmed 2026-11-26 (26 B with T0 fallback, rest A). AC5 creates the epic exit and absorbs 21-8; D-23-5-08 A means repository maos-acp NDJSON, not a Zed compatibility claim.
- Size boundary: 23-1 must merge and D-23-5-09 A requires an independent listener-size spike; it is not waived. The historical 41,943,040-byte ceiling is superseded for the in-tree gate by the 2026-12-06 ceiling of 48,836,277 bytes; re-measure the integrated binary at landing.
- Decision (operator, 2026-12-05): planning and the mandatory D-23-5-09 A pre-development listener size spike can start without the 23.1 merge. Stop above 41,943,040 bytes. AC5 must use the real authorized 23.1 MCP path and 23.2; verify the combined hermetic session and 23.1 landing before declaring completion.
