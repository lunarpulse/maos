---
id: 1
type: story
title: "MCP OAuth client"
parent: epic-23-standards-interop-w8
covers: [R4]
sources: ["_bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-1-mcp-oauth-client.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/23-1-butler-mcp-execution-design-2026-11-26.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-1-mcp-oauth-client-evidence/README.md"]
companions: []
after: [0, "0b", 2]
refined: true
hitl: false
risk: high
---

# MCP OAuth client

## Description

MCP obtains resource-bound client-credentials tokens without disclosing secrets or crossing server boundaries.

## Requirements

Verify: Exercise original AC1–AC9 except AC6g, which moved to 23.9 (operator split 2026-11-30); independent review of the OAuth hardening evidence.

The frozen original contains the complete, verbatim criteria and subcriteria; each reference below incorporates that criterion, not just its heading. Later operator rulings and review dispositions in Notes govern conflicts.

1. **AC1** (R4): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-1-mcp-oauth-client.md#acceptance-criteria — original AC1 and all its subcriteria and proof obligations.
2. **AC2** (R4): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-1-mcp-oauth-client.md#acceptance-criteria — original AC2 and all its subcriteria and proof obligations.
3. **AC3** (R4): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-1-mcp-oauth-client.md#acceptance-criteria — original AC3 and all its subcriteria and proof obligations.
4. **AC4** (R4): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-1-mcp-oauth-client.md#acceptance-criteria — original AC4 and all its subcriteria and proof obligations.
5. **AC5** (R4): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-1-mcp-oauth-client.md#acceptance-criteria — original AC5 and all its subcriteria and proof obligations.
6. **AC6** (R4): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-1-mcp-oauth-client.md#acceptance-criteria — original AC6 and all its subcriteria and proof obligations except AC6g, owned by 23.9.
7. **AC7** (R4): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-1-mcp-oauth-client.md#acceptance-criteria — original AC7 and all its subcriteria and proof obligations.
8. **AC8** (R4): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-1-mcp-oauth-client.md#acceptance-criteria — original AC8 and all its subcriteria and proof obligations.
9. **AC9** (R4): _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-1-mcp-oauth-client.md#acceptance-criteria — original AC9 and all its subcriteria and proof obligations.

## Boundaries

Keep the parent epic’s lane, security, release and frozen-migration boundaries. Historical test reports are evidence of their stated revisions, not fresh verification.

The Butler execution design is proposed, not accepted or implemented; its kernel delta must be measured and pinned under ADR-069 if approved, not presumed zero.

## References

- parent — _bmad-output/initiative-maos/tickets/epic-23-standards-interop-w8/epic-23-standards-interop-w8.md, Requirements R4
- original story — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-1-mcp-oauth-client.md, Acceptance Criteria and Decisions
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 23-1
- provenance — _bmad-output/initiative-maos/archive-v6/planning-artifacts/23-1-butler-mcp-execution-design-2026-11-26.md
- provenance — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-1-mcp-oauth-client-evidence/README.md

## Notes

Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.

- Historical evidence: Worktree e23-1-mcp-oauth-2026-11-26 based on 41e9cd61; story creation measured at 7628b3b9. MCP 2026-07-28, extension a90221ae4e42. D-23-1-01–05 and 06–21 were ruled, but D-23-1-08 redesign and AC6g remain open.
- Deferred: hosted Linux/macOS and macOS runtime evidence, exact-landing-revision independent review, AC6g owned by 23.9, and `RELEASE-HOLDS.md` 23-1.a–e. AC9 hold rows require landing-time re-derivation and do not establish the held claims. The full positive HTTPS resource-POST journey is unproved and remains a release hold; a live operator HTTPS run is only a release-time exception.
- Decision (operator 2026-11-30): split. This ticket is OAuth hardening (Rev231G2 findings and AC1–AC9 except AC6g). The D-23-1-08 Butler execution redesign v2 and the production AC6g proof are ticket 23.9. The v6 story 23-1 closes only when both 23.1 and 23.9 are done.
- Decision (operator 2026-11-30): legacy initialize 403 — a typed insufficient-scope refusal is selected only from explicit evidence in the same 403 response (its WWW-Authenticate challenge); unrelated headers or earlier responses are never used to infer it.
- Operator rulings 2026-12-06: D-23-1-13-R A amends D-23-1-06 A narrowly to select `WWW-Authenticate` only from the same legacy initialize 403 and type only Bearer `insufficient_scope`, without mint or initialize replay; measured kernel delta +40 physical lines. D-23-1-22 A accepts the loopback-HTTP OAuth journey plus the separate hermetic-CA HTTPS transport exchange; original AC8 did not require a full positive HTTPS resource-POST journey.
- Size: the individual stripped binary measured 39,293,528 B. The 48,836,277 B in-tree ceiling supersedes the older 41,943,040 B ruling for that gate; D-23-1-16 A's edit prohibition is lifted and the orchestrator changed the limit file. Re-measure the integrated binary at landing.
