---
type: epic
title: "Reasoning-model adapter"
parent: initiative-maos
covers: [R5]
sources: [_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-27-reasoning-model-adapter.md, _bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md, _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml]
companions: []
after: []
status: in-progress
risk: high
---

# Reasoning-model adapter

## Description
Manifest model pins reach the provider wire, usage reflects billable provider output, and the post-GA model profile slices are scoped but not yet filed.

## Outcome
Operators receive the declared model and accurately accounted provider usage; later profile work makes reasoning behavior data-driven.

## Requirements
- R1 (parent R5; design S1/Q6): carry admitted manifest model pins to every serving and staging path and transparency attribution.
- R2 (parent R5; design S2/NFR-Cost-1): fail closed on invalid usage and count Gemini thinking output; preserve provider-specific rules.
- R3 (parent R5; design §7 S3a–S9): evolve profiles, resolver, intent, dialects, cassette and continuation behavior only as separately approved post-GA slices.

## Constraints
S3a–S9 remain unfiled until after v1.0.0 GA. The mandatory Epic 27 retrospective is a refinement session that preflights and obtains approval for these slices before the first is created. S3b/S3c and S9 follow S3a; S6 follows S4. No retrospective completion is implied.

## Done when
- Filed S1 and S2 satisfy their recorded criteria and exact hermetic exits.
- Approved post-GA scope and its later-created stories and exits are completed; retrospective and acceptance are recorded.

## Boundaries
S3a profiles/defaults; S3b sampling resolver; S3c unknown-id refusal; S4 intent/Applied, incomplete text and reasoning-token breakdown; S5 Responses and Kimi; S6 cassette v2; S7 Anthropic flip; S8 continuations; S9 profile steward. Do not file keys by migration. Runtime discovery, a WireDialect framework and streaming are excluded.

## Preflight (Epic 26 outgoing)

- 26.3 observes Worker CLI egress usage separately from 27.2's provider usage fixes. The latter establishes canned-transport counting semantics, not invoice reconciliation; Worker spend remains unpriced until a daemon-configured model is bound. Raw usage is priced at read time, not debited again to the 24.6 reservation ledger; guarded priced driver budgets do not establish CLI egress enforcement.
- 26.1 supplies concurrent Worker fan-out and the fixture CLI `journey_fleet` exit; 26.2 adds crash reconciliation and 26.4 workspace quota. The fixture CLI makes no provider call. On this host signed-T3/XFS-quota live witnesses skip; release holds 10 and 20 remain open. The hermetic `cargo test -p maos-journey-test --test journey_fleet` passes with live legs skipping; [integrated verification](../epic-26-worker-fleet-w11/epic-26-worker-fleet-w11-retrospective.md#epic-summary-and-evidence-inventory) records the candidate, gates and baseline reds. This is not live provider or billing evidence.
- Kernel: 22,919 tokei against the 23,000 alarm, 81 lines headroom; Epic 26 added zero. Avoid assuming headroom for kernel growth.
- Readiness: 27.1 **done**, no dispatch; 27.2 **done**, no dispatch. S3a–S9 are **blocked from filing** until post-v1.0.0 GA and the mandatory retrospective refinement and approval; S3b/S3c and S9 follow S3a, and S6 follows S4.
- Dispatch-ready: no filed Epic 27 development story. After GA, dispatch the retrospective/refinement for approval before creating a slice; separately provision live Worker and billing evidence if a future scope requires it.

## References
- parent — _bmad-output/initiative-maos/initiative-maos.md, Requirements R5
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-27-reasoning-model-adapter.md
- design — _bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md, §§3–9
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml

## Notes
- Decision (2026-12-10, orchestrator, operator delegated): Epic 27 is NOT closed. Filed scope S1 (27.1) and S2 (27.2) is complete and done under the local-evidence ruling; the epic Done-when also requires the approved post-GA slices S3a-S9 and a recorded retrospective/acceptance, and those are blocked from filing until after v1.0.0 GA and the mandatory retrospective refinement and approval. Closing now would overclaim. The epic stays in-progress with no dispatchable story; the attribution policy item (provider-requested vs provider-returned model, ruled 2026-12-06) remains [OPEN] for ownership by S3c. Revisit trigger: v1.0.0 GA plus operator approval of the post-GA slices.
- Decision: S1 and S2 are done; their hosted JUnit target results are not standalone invocations or GA candidate proof.
- **RULED 2026-12-06 — attribution:** record the provider-requested model and provider-returned model separately; refuse an unapproved mismatch. Never retroactively authenticate or reclassify prior receipts. This is a policy ruling, not evidence that the fix has landed.
- The epic retrospective verdict remains rejected. **[OPEN]** Propose S3c (unknown-id refusal) as the post-GA slice to own the attribution fix because it addresses model identity refusal; the operator is accountable for deciding ownership. S3a–S9 remain unfiled and require the existing retrospective preflight and approval.
- Exit: `cargo test -p maos-bin --test manifest_model_pin_s1`.
- Exit: `cargo test -p maos-providers --test usage_s2`.
