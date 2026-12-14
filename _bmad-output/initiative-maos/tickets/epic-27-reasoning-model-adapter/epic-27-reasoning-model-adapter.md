---
type: epic
title: "Reasoning-model adapter"
parent: initiative-maos
covers: [R5]
sources: [_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-27-reasoning-model-adapter.md, _bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md, _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml]
companions: []
after: []
status: done
risk: high
---

# Reasoning-model adapter

## Description
Manifest model pins reach the provider wire and usage reflects billable provider output; the post-GA model profile slices are filed as Epics 31–34.

## Outcome
Operators receive the declared model and accurately accounted provider usage; later profile work makes reasoning behavior data-driven.

## Requirements
- R1 (parent R5; design S1/Q6): carry admitted manifest model pins to every serving and staging path and transparency attribution.
- R2 (parent R5; design S2/NFR-Cost-1): fail closed on invalid usage and count Gemini thinking output; preserve provider-specific rules.
- R3 (parent R5; design §7 S3a–S9): evolve profiles, resolver, intent, dialects, cassette and continuation behavior only as separately approved post-GA slices. Re-homed 2026-12-14: the approved slices are filed as Epics 31–34 (parent R9).

## Constraints
Post-GA slices were filed only after v1.0.0 GA and a preflight (2026-12-14); S3b/S3c and S9 follow S3a, S6 follows S4, and they live in Epics 31–34.

## Done when
- Filed S1 and S2 satisfy their recorded criteria and exact hermetic exits.
- Retrospective and acceptance are recorded (`epic-27-reasoning-model-adapter-retrospective.md`). The post-GA scope is filed and re-homed in Epics 31–34; its implementation is not an Epic 27 exit.

## Boundaries
S3a profiles/defaults; S3b sampling resolver; S3c unknown-id refusal; S4 intent/Applied, incomplete text and reasoning-token breakdown; S5 Responses and Kimi; S6 cassette v2; S7 Anthropic flip; S8 continuations; S9 profile steward. Do not file keys by migration. Runtime discovery, a WireDialect framework and streaming are excluded.

## Preflight (Epic 26 outgoing)

- 26.3 observes Worker CLI egress usage separately from 27.2's provider usage fixes. The latter establishes canned-transport counting semantics, not invoice reconciliation; Worker spend remains unpriced until a daemon-configured model is bound. Raw usage is priced at read time, not debited again to the 24.6 reservation ledger; guarded priced driver budgets do not establish CLI egress enforcement.
- 26.1 supplies concurrent Worker fan-out and the fixture CLI `journey_fleet` exit; 26.2 adds crash reconciliation and 26.4 workspace quota. The fixture CLI makes no provider call. On this host signed-T3/XFS-quota live witnesses skip; release holds 10 and 20 remain open. The hermetic `cargo test -p maos-journey-test --test journey_fleet` passes with live legs skipping; [integrated verification](../epic-26-worker-fleet-w11/epic-26-worker-fleet-w11-retrospective.md#epic-summary-and-evidence-inventory) records the candidate, gates and baseline reds. This is not live provider or billing evidence.
- Kernel: 22,919 tokei against the 23,000 alarm, 81 lines headroom; Epic 26 added zero. Avoid assuming headroom for kernel growth.
- Readiness (2026-12-14): 27.1 **done**, 27.2 **done**. The post-GA slices are filed as Epics 31–34; this epic has no further filed work.

## References
- parent — _bmad-output/initiative-maos/initiative-maos.md, Requirements R5
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-27-reasoning-model-adapter.md
- design — _bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md, §§3–9
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml

## Notes
- Decision (2026-12-10, orchestrator, operator delegated): Epic 27 was NOT closed at that date. Filed scope S1 (27.1) and S2 (27.2) was complete and done under the local-evidence ruling, while the post-GA slices were blocked from filing until after v1.0.0 GA and the retrospective refinement and approval. Superseded by the 2026-12-14 decision below.
- Decision: S1 and S2 are done; their hosted JUnit target results are not standalone invocations or GA candidate proof.
- **RULED 2026-12-06 — attribution:** record the provider-requested model and provider-returned model separately; refuse an unapproved mismatch. Never retroactively authenticate or reclassify prior receipts. This is a policy ruling, not evidence that the fix has landed.
- The epic retrospective was first drafted 2026-12-01 with verdict rejected; the 2026-12-14 retrospective supersedes it with verdict accepted-with-open-items under an operator decision (see the retrospective).
- Exit: `cargo test -p maos-bin --test manifest_model_pin_s1`.
- Exit: `cargo test -p maos-providers --test usage_s2`.
- Decision (2026-12-14, operator): close Epic 27 and file the post-GA slices. The retrospective refinement (preflight of S3a–S9 against revision `f9d3a8b9`, record: `preflight-post-ga-slices-2026-12-14.md` in this folder) found the design table still sound but under-sized and mis-cut in places, and the operator approved filing the slices as Epics 31–34 (initiative requirement R9): 31 model identity and profiles (S3a, S3b, S3c, S9 and the retrospective's attribution and provider-error findings), 32 reasoning intent, Applied and replay (S4, S6), 33 provider dialects (S5, S7), 34 continuations (S8, deferred behind an explicit consumer trigger). R3 and the second Done-when line are re-homed there; this epic's own scope (27.1, 27.2) is complete.
- Decision (2026-12-14, operator): the attribution policy item above is owned by 31.1 (requested and returned model recorded separately), not by S3c; the retrospective's F2–F4 provider-error findings are owned by 31.2. Both are carried as open items of the retrospective's acceptance-with-open-items verdict, not as blockers of the two done stories' filed exits.
- Verified 2026-12-14 at `f9d3a8b9`: `cargo test -p maos-providers --test usage_s2` 16/16 and `cargo test -p maos-bin --test manifest_model_pin_s1` 10/10 pass.
