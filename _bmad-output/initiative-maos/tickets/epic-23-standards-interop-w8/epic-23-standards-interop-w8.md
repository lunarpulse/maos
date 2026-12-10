---
type: epic
title: "Standards interoperability for enterprise operators"
parent: initiative-maos
covers: [R1]
sources: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-23-standards-interop-w8.md", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/epic-23-preflight-2026-11-24.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/release-v1.1.0-runbook-2026-11-26.md"]
companions: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/23-1-butler-mcp-execution-design-2026-11-26.md", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/23-7-rotation-protocol-design-2026-11-26.md", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/23-7-rotation-protocol-design-revision-3.md"]
after: []
status: done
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
- Release v1.1.0 is Epic 22's release; formal release and post-publication closure and explicit operator go are distinct gates. The historical runbook froze 23-x merges until the `v1.1.0` tag; the 2026-12-06 ruling places merge at the operator-chosen landing and defers release. The PR #69 and tag preparation records are not proof of a release. Release dispatch and tagging are separate operator approvals.
- One hermetic exit per epic, no secrets, key, human, wall-clock or network: fixture authorization, MCP and A2A peers. Every external standard is version-pinned and re-read; controls must be wired or labelled. No new xtask exit gate.
- Adapters stay outside the kernel behind existing ports except the ruled 23-0b connection-binding seam; kernel ceiling 24,000 tokei with alarm 23,000, non-kernel per-crate ceilings removed. A proposed 23-1 design requires a newly measured kernel delta and ADR-069 process; the old zero forecast is not a grant.
- The 2026-12-06 in-tree size ceiling is 48,836,277 B, superseding the older ruled 41,943,040 B ceiling for that gate. It is not an integrated binary measurement: re-measure at landing. It does not waive 23-5's independently required listener-size spike.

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

- **Closure (2026-12-10):** done by operator approval after a lenient subagent risk check (DONE-WITH-RISK: 23.7 rotation evidence lacks a TLS validity-clock witness and leaves a prior-apply concern unconfirmed; 23.9 unresolved write keeps the lane closed until restart and remote read-error text can reach stderr; no blocking-class defect found in a default deployment; no must-fix), at the level of local candidate implementation and recorded local evidence. Hermetic exit `cargo test -p maos-journey-test --test interop_session_23` green in the Epic 26/28/29 integrated runs; `airgap_posture_23_6` passes 7/7 in default and `network,wasm-host`; the compile-only `air-gap` feature builds after Epic 29 story 29.6. Exact-landing review, hosted/macOS and netns evidence and the positive HTTPS resource-POST witness remain deferred; closure authorizes no merge, tag or release. Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred. This decision supersedes earlier epic-closure status statements below.

- Source conflict: the archived epic's backlog and proposed-decision text is stale where the later tracker and dated rulings differ; preserve the original wording, use the tracker for historical status.
- External Epic 22 / v1.1.0 release closure remains open; 23-x merges await the operator-chosen landing, and each story keeps its own recorded blocker.
- Decision: 23-7 ALT-1, H=0, best effort and manual recovery only; revision 3 engineering re-review is not operator approval of its open decisions or revised acceptance criteria.
- **Operator rulings 2026-12-06:** Stories 23.1, 23.3, 23.4, 23.5, 23.6 and 23.7 are done under the local-evidence ruling extending the 2026-11-21 ruling, not new hosted or paid evidence. The candidate remains unmerged; the v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review are deferred. For 23.7, AC5 was narrowed to `peer_san = off` and the D-S3 signature gate and journal lanes; residuals are recorded in its plan. Epic 23 remains `in-progress`; Epics 24, 25 and 26.1/26.3 remain gated on its closure. Story 23.9 is the only story still open.
  - **23.6 done:** The second independent re-review closed with changes applied and re-verified; 21 plants were red, and the docs-site build and KO gates passed. The AC2 netns witness and hosted AC7 legs are deferred; AC6 landing integration with 23.4 and the 23-6.b hold rewrite are landing-time obligations. `cargo deny` advisories fail identically on base and are pre-existing.
  - **23.9 done (2026-12-07):** Implemented on the local candidate (S1-S5) with six independent non-Claude code-review rounds (last APPROVE, no HIGH or MED) and plant-proven witnesses, including the production AC6g proof on both transports. Operator ruled D-23-9-47 A: kernel +656 (22,868) and domain +435 stand, below the 23,000 alarm. Done under the 2026-12-06 local-evidence ruling; the hosted legs, v1.1.0 tag and exact-landing-revision review stay deferred.
  - **Integration candidate (2026-12-07, local branch `bmad/e23-integration`, unmerged):** the 23.1 and 23.9 candidate plus the 23.3, 23.4, 23.5 (a2a and interop), 23.6 and 23.7 candidates merged in that order in one tree. `interop_session_23` passes on it (1 test), as do the whole `maos-journey-test` suite, the E23 `maos-bin` suites and the kernel, iac, secrets, mcp, butler and domain suites; the gates (`check-service-boundary`, `check-kernel-baseline`, `kloc-check`, `check-env-contract`, `check-test-cost`, `check-ticket-tree`) pass and the kernel stays at 22,868 of 24,000. Stripped release `maos` is 42,719,672 B against the 48,836,277 B limit (a measured integrated figure, re-measure at the operator-chosen landing). Merge resolutions: the `TimedHttp` move to `maos-secrets/src/timed_http.rs` (23.9) was kept and the other stories' edits to it re-applied; the two `try_append_telemetry_event` writers became the 23.7 one; `IoError::Timeout` has its 23.5 arm. Integration regressions found and fixed (test-side unless noted): the iac table-list witness (23.7 added two tables), the scan roster and anchors of `cohort_daemon_smoke_13_5c`, `cross_team_crossing_13_6b` and `bounded_postures_2b` (23.5, 23.7 and 23.9 moved the scanned code), the home-isolation allow-list, a monotonic-clock init in `airgap_posture_23_6`, and, in production code, the 23.6 posture line now lists the adapters 23.1, 23.3 and 23.4 added (`otel-collector`, `siem-endpoint`, `mcp-oauth`; A2A is host-file configured and has no variable, so it is not listed: open item for the operator).
  - **Retrospective and Epic 24 preflight (2026-12-07):** the retrospective (`epic-23-standards-interop-w8-retrospective.md`) does not yet accept the epic: Epic 22 and release gates, the operator-chosen landing and the deferred hosted legs remain. It preflights Epic 24 (section in the Epic 24 file; six draft plans, 33 D-rows awaiting rulings, first the 24.3 kernel-alarm row). Operator decision 2026-12-07: the enterprise posture line does not list A2A (host-file configured, no variable); the runbook records the reasons and the re-open trigger.
  - **Epic closure remains:** the `interop_session_23` exit at the operator-chosen landing (it now passes on the local integration candidate above); the Epic 22 formal/release gates; the Epic 23 retrospective preflighting Epic 24; and the deferred hosted, tag and release approvals. The operator defers the v1.1.0 release and tag; these are separate approvals.
- Decision (operator, 2026-12-05): `after` blocks local construction only for a required available contract, not a hosted result or merge by itself. Keep planning, independent code and focused hermetic checks moving in parallel. A downstream integration may use an unmerged predecessor only with its exact local revision and delta, the consumed contract and targeted evidence. Revalidate the affected slice on the canonical predecessor. Do not change a required policy, platform witness, release freeze, independent review or final-tree acceptance to make a local start look complete.
- Decision (operator, 2026-12-05): 23.7 ALT-1, H=0, best effort and manual recovery only. The operator accepted revision 3's revised ACs, C5 limits and C6 use of existing triggers. The isolated local build does not establish completion or change the v1.1.0 exclusion.
