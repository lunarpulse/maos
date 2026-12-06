---
type: epic
title: "Standards interoperability for enterprise operators"
parent: initiative-maos
covers: [R1]
sources: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-23-standards-interop-w8.md", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/epic-23-preflight-2026-11-24.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/release-v1.1.0-runbook-2026-11-26.md"]
companions: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/23-1-butler-mcp-execution-design-2026-11-26.md", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/23-7-rotation-protocol-design-2026-11-26.md", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/23-7-rotation-protocol-design-revision-3.md"]
after: []
status: in-progress
risk: high
---

# Standards interoperability (W8)

## Description

Enterprise-Fit lane W8 joins MCP authorization, OIDC, OTLP/GenAI, SIEM, A2A v1, external KMS, the air-gap posture and peer rotation. Ten historical stories retain their original IDs and tracker status; the tracker supersedes stale story headers. See the archived epic and preflight for source detail.

## Outcome

Enterprise operators can use the supported standards with explicit security and delivery boundaries, witnessed together in one hermetic session.

## Requirements

- R1 (parent R1): Online adapters share a default-on feature umbrella and a fail-closed endpoint policy. Original story 0.
- R2 (parent R1): Host-name connections use only addresses vetted by the outbound policy. Original story 0b.
- R3 (parent R1): OIDC discovery refreshes rotated keys and fails closed while preserving static-key posture. Original story 2.
- R4 (parent R1): MCP obtains resource-bound client-credentials tokens without disclosing secrets or crossing server boundaries. Original story 1.
- R5 (parent R1): A TLS-only SIEM network sink persists its network export cursor without falsely claiming collector receipt. Original story 4.
- R6 (parent R1): A generic external KMS wraps and unwraps keys and configured-down sealed writes fail closed. Original story 8.
- R7 (parent R1): Configured OTLP exports redacted GenAI task traces with matching cost-frame token counts. Original story 3.
- R8 (parent R1): Signed per-Spirit cards and consented A2A v1 tasks interoperate with authorized MCP and ACP in one hermetic session. Original story 5.
- R9 (parent R1): The shipped default build supports enterprise posture under a zero-outbound netns witness and online adapters are separately removable. Original story 6.
- R10 (parent R1): Operators can perform honest best-effort single-leaf identity rotation with typed refusal and explicit manual recovery. Original story 7.

## Constraints

- External prerequisite: Epic 22 completion and its retrospective preflight; the source tracker still records epic-22-retrospective as backlog. Do not represent an invented Epic 22 ticket as closure.
- Release v1.1.0 is Epic 22's release; formal release and post-publication closure and explicit operator go are distinct gates. Its runbook freezes 23-x merges until the `v1.1.0` tag. The PR #69 and tag preparation records are not proof of a release. Release dispatch and tagging are separate operator approvals.
- One hermetic exit per epic, no secrets, key, human, wall-clock or network: fixture authorization, MCP and A2A peers. Every external standard is version-pinned and re-read; controls must be wired or labelled. No new xtask exit gate.
- Adapters stay outside the kernel behind existing ports except the ruled 23-0b connection-binding seam; kernel ceiling 24,000 tokei with alarm 23,000, non-kernel per-crate ceilings removed. A proposed 23-1 design requires a newly measured kernel delta and ADR-069 process; the old zero forecast is not a grant.
- Size ceiling 41,943,040 bytes was ruled for the release; it does not waive 23-5's independently required pre-development listener-size spike.

## Done when

- Each owned requirement is delivered and its explicit original acceptance and independent review obligations are satisfied, with recorded limits and release claims updated honestly.
- `cargo test -p maos-journey-test --test interop_session_23` passes: one session with an editor over ACP, an authorized MCP server and an A2A v1.0 peer. 23-5 AC5 creates the test and absorbs 21-8; no Zed compatibility claim is implied.
- Formal Epic 22/release gates and all story-specific holds are resolved; a dependency edge alone is not proof of a merge or approval.
- Epic 23 retrospective preflights Epic 24 before its first story.

## Boundaries

- No vendor-specific KMS backend, browser OAuth grant, unapproved ALT-2 rotation, or unqualified outage-free rotation claim.
- File-sink durability was split from 23-4; keep legacy process-local watermark and simple append. 23-6 starts after 23-2, not 23-5.
- The native migration changes records only; archived v6 inputs are frozen evidence, not a dispatch authority.

## References

- parent — _bmad-output/initiative-maos/initiative-maos.md, Requirements R1
- epic source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-23-standards-interop-w8.md, Stories, Dependencies, hermetic exit
- design and rulings — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epic-23-preflight-2026-11-24.md, sections 3 and 7
- historical tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, Epic 22 and Epic 23
- release runbook — _bmad-output/initiative-maos/archive-v6/planning-artifacts/release-v1.1.0-runbook-2026-11-26.md, sections 0A and 10
- designs — _bmad-output/initiative-maos/archive-v6/planning-artifacts/23-1-butler-mcp-execution-design-2026-11-26.md; _bmad-output/initiative-maos/archive-v6/planning-artifacts/23-7-rotation-protocol-design-2026-11-26.md; _bmad-output/initiative-maos/archive-v6/planning-artifacts/23-7-rotation-protocol-design-revision-3.md

## Notes

- Source conflict: the archived epic's backlog and proposed-decision text is stale where the later tracker and dated rulings differ; preserve the original wording, use the tracker for historical status.
- Unknown: external Epic 22 / v1.1.0 release closure; 23-x merges wait for it, and each story keeps its own recorded blocker.
- Decision (operator, 2026-12-05): `after` blocks local construction only for a required available contract, not a hosted result or merge by itself. Keep planning, independent code and focused hermetic checks moving in parallel. A downstream integration may use an unmerged predecessor only with its exact local revision and delta, the consumed contract and targeted evidence. Revalidate the affected slice on the canonical predecessor. Do not change a required policy, platform witness, release freeze, independent review or final-tree acceptance to make a local start look complete.
- Decision (operator, 2026-12-05): 23.7 ALT-1, H=0, best effort and manual recovery only. The operator accepted revision 3's revised ACs, C5 limits and C6 use of existing triggers. The isolated local build does not establish completion or change the v1.1.0 exclusion.
