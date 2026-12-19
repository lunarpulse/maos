---
type: initiative
title: "MAOS: Standards Interop and remaining epics"
status: in-progress
sources:
  - _bmad-output/initiative-maos/archive-v6/planning-artifacts/sprint-change-proposal-2026-11-13.md
  - _bmad-output/initiative-maos/archive-v6/planning-artifacts/sprint-change-proposal-2026-11-17.md
  - _bmad-output/initiative-maos/archive-v6/planning-artifacts/decisions-2026-11-15-spirit-quality.md
  - _bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md
companions:
  - _bmad-output/initiative-maos/archive-v6/planning-artifacts/prd/index.md
  - _bmad-output/planning-artifacts/architecture-maos-minimal-opus/index.md
---

# MAOS: Standards Interop and remaining epics

## Description

E23–E30 retain their recorded acceptance limits. The remaining work protects model selection and makes incomplete answers and judge evidence trustworthy on existing provider endpoints.

## Remaining delivery order

| Start | Deliverable | Evidence required before the next dependent change |
|---|---|---|
| Now, in parallel | [31.6 — retirement review](tickets/epic-31-model-identity-and-profiles/tickets/story-the-model-profile-steward-procedure.md) | Separate the default from the pinned evaluation model. Escalate both before the recorded shutdown; do not substitute either. |
| Now | [31.4 — request compatibility](tickets/epic-31-model-identity-and-profiles/tickets/story-one-resolver-decides-sampling-and-the-anthropic-off-switch.md) | Compare actual request bytes against pre-change captures. |
| After 31.4 | [31.5 — model refusal](tickets/epic-31-model-identity-and-profiles/tickets/story-unknown-model-ids-are-refused-before-any-network-call.md) | Refuse unsupported IDs before transport; account for every intentional change. |
| After 31.5 | [32.1 — incomplete answers](tickets/epic-32-reasoning-intent-and-replay/tickets/story-reasoning-intent-and-applied-reach-every-caller.md) | Observe usage once and explicit outcomes at all seven callers. |
| After 32.1 | [32.2 — judge evidence](tickets/epic-32-reasoning-intent-and-replay/tickets/story-the-judge-and-evaluation-reports-record-what-was-applied.md) | Report observed settings separately from unrecorded history. Prove strict replay without changing archived bytes. |

## Outcome

Operators can run a standards-integrated MAOS deployment, control and verify it offline, and run a bounded Worker fleet, while model selection, accounting, and Spirit evaluation remain reproducible.

## Requirements

R1 (Enterprise-Fit W8; E23): Integrate the pinned MCP, OIDC, OpenTelemetry, SIEM, A2A and external KMS contracts with the ruled peer-rotation and air-gap boundaries.

R2 (Enterprise-Fit W9; E24): Attribute mutating operator actions, route decisions and approvals, and enforce operator policies and spend bounds.

R3 (Enterprise-Fit W10; E25): Expose install-local offline verification and a control map grounded in actual evidence and claim boundaries.

R4 (Enterprise-Fit W11; E26): Run multiple declared-independent CLI Workers in parallel with crash reconciliation, trustworthy metering and workspace bounds.

R5 (model design Q1–Q7 and S1–S9; E27): Keep explicit model pins authoritative at the wire and provider accounting correct; stage later profile and reasoning work only when individually filed.

R6 (2026-11-15 Spirit-quality rulings 1–5; E28): Maintain deterministic, versioned Spirit prompts and measure them using disjoint corpora, bound replay, measured floors and independently reviewed evidence.

R7 (2026-12-10 residual-closure ruling; E29): Close the recorded E24–E28 residuals selected for local work, or name an owner, trigger and evidence for what remains open.

R8 (2026-12-12 production-adoption ruling; E30): Use the measured Mira signal-v2 and Nash phrasing-v2 prompts in production while preserving strict replay of historical evidence.

R9 (E31–E32; 2026-12-19): MAOS shall preserve authoritative model pins and distinguish requested settings from observed provider behavior on existing inference paths.

## Constraints

- The Enterprise-Fit release lane is E23 → E24 → E25 → E26, with the preceding retrospective used to preflight each epic. E27 and E28 do not wait on that lane unless an explicit story dependency says otherwise.
- Keep the Enterprise-Fit kernel, adapter, version-pin and hermetic-exit rules from the November 13 ruling; do not treat migration as a grant, waiver, new gate, or release approval.
- Use `docs/testing/proof-contract.md` and existing MAOS governance: re-derived acceptance evidence, independent review, and required landed/hosted proof or a named operator exception before closure. The board's entry-level `after` allows a prerequisite in review; it is not a substitute for a stricter acceptance, landing, or tag gate.
- Migration itself started no implementation. Cutover 2026-11-30: the migration hold is ended and this tree is the only tracker for E23–E28. Work starts only on tickets whose own recorded blockers are clear (the operator ruling of 2026-11-30 cleared 23.1, 23.4, 28.1 and 28.3 for local work). Merges stay after the `v1.1.0` tag; release actions, hosted dispatch and paid evaluation remain separate approvals.

## Done when

- E23 exits through the hermetic `interop_session_23` journey; E24 through `operator_plane_24`; E25 through `maos verify --offline`; E26 through `journey_fleet`.
- E27's filed slices retain their measured exit witnesses. Additional slices are filed and preflighted individually under their existing scope and approval rules.
- E28's protocol and prompt checks retain their named witnesses, and no replay or calibration claim exceeds its provenance and review evidence.
- E29 exits through its hermetic closure test.
- E30 exits when offline captures match the measured v2 bytes and historical v1 archives replay without becoming eligible for new collection.
- For R9, demonstrate a pinned call, an unsupported model with zero sends, and a billed incomplete answer through the existing caller and judge paths using offline fixtures. Replay must not fabricate settings. Require both active epic exits, including the separate retirement review.
- The required retrospective and preflight records exist before opening the next Enterprise-Fit epic, and release-specific approvals remain separate from epic status.

## Boundaries

- E21–E22 are external dependencies, not imported work: E21 invariant predicates for E25, E22 Host/task substrate and the applicable preflight/release gates for E23. `21-8` remains absorbed by the E23 exit, not a new ticket.
- `v1.1.0` readiness is not inferred from this tree or E22 story completion. The release runbook, approval and CI chain are separate.
- Previously closed epics, ops, parking-lot and unfiled work are not bulk-converted. E0–E22 history stays at its legacy paths; the frozen `_bmad-output/implementation-artifacts/sprint-status.yaml` keeps their rows, and `check-rc-readiness` reads its E20 keys.
- E29 closes recorded E24–E28 residuals only. It extends no approval for live or paid evaluation, hosted CI, release, or kernel changes.
- E30 adopts only the two measured prompts. It does not change holdouts, authorize new spend or promote other Spirits.
- No new endpoint, API version, continuation, cassette format, archive migration, automatic model replacement or scheduled network collection. A retirement notice triggers review, not permission to change pins.

## References

- Source PRD — `_bmad-output/initiative-maos/archive-v6/planning-artifacts/prd/index.md`.
- Architecture — `_bmad-output/planning-artifacts/architecture-maos-minimal-opus/index.md`.
- Enterprise-Fit lane — `_bmad-output/initiative-maos/archive-v6/planning-artifacts/sprint-change-proposal-2026-11-13.md`, §§3–6.
- E23 preflight — `_bmad-output/initiative-maos/archive-v6/planning-artifacts/epic-23-preflight-2026-11-24.md`.
- Release and freeze — `_bmad-output/initiative-maos/archive-v6/planning-artifacts/release-v1.1.0-runbook-2026-11-26.md`, §0A.
- Proof contract — `docs/testing/proof-contract.md`.
- Migration crosswalk — `_bmad-output/initiative-maos/migration-record.md`.

## Notes

- Decision: Scoped, additive migration of E23–E28 only, with a pause before implementation. No full-output move, no external tracker sync, no legacy CI path change.
- Decision: Existing completed stories remain done at the granularity of their original proof. An incomplete review, design approval, or local-only test does not move a story to done.
- Decision (operator 2026-11-30): releases are less frequent; a release bundles the stories that have landed instead of one minor release per Enterprise-Fit epic. The RELEASE-HOLDS safety items 26.2 (delegation crash window) and 26.4 (Worker workspace size cap) are pulled forward into the next bundled release and do not wait on E24/E25.
- Decision (operator 2026-11-30): 23.1 is split — OAuth hardening stays 23.1; the Butler execution redesign v2 and production AC6g proof are 23.9. 23.1's legacy initialize 403 rule: typed insufficient-scope only from the same response's explicit challenge. 28.1 AC3: no seed-model exemption.
- Decision (operator 2026-11-30): E24–E26 code cites recorded at `1a57035e` are re-measured against current `main` before each epic's retrospective refinement; results are appended to each leaf's Notes.
- Decision (operator 2026-11-30): local development runs through BMad v7 `bmad-build` with this initiative active (`active_initiative` in `_bmad/custom/config.user.toml`). Plans halt at the plan checkpoint for operator approval.
- Decision (operator 2026-11-30, cutover): this tree is committed in the code repository (repo store, default output folder) and travels with code PRs; it supersedes the absolute shared output folder. The E23–E28 rows and action items are removed from the v6 tracker, and the E23–E28 v6 epic and story files on `main` are moved under `archive-v6/main-2398d248/` (or removed when byte-identical to the archive). `cargo xtask check-ticket-tree` validates the tree in CI. See `migration-record.md` § Cutover.
- Decision (operator 2026-12-12): file production adoption separately from 28.4; use its local evidence, not a new live run.
- Decision (operator 2026-12-14): close Epic 27 on its two filed stories and file the remaining design slices S3a–S9, plus the Epic 27 retrospective's attribution and provider-error findings, as Epics 31–34 (requirement R9). Preflight record: `_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md`.
- Decision: 2026-12-19 — The operator narrowed R9 to 31.4–31.6 and 32.1–32.2. Fold 32.4's custody checks into 32.2. Drop 32.3 and E33–E34 from this delivery; their records specify when to reconsider. Dropped work is not delivered functionality.
- Decision: 2026-12-19 — Only the existing typed refusal is in scope. No new kernel, dependency, release, paid run or hosted dispatch approval. The plan checkpoint still applies.
- Decision: 2026-12-19 — The completed `research-agent-substrate-landscape-and-maos-next` study concerns subsequent initiatives, not changes to this delivery. Do not adopt it as a build contract.
