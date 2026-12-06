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

## References
- parent — _bmad-output/initiative-maos/initiative-maos.md, Requirements R5
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-27-reasoning-model-adapter.md
- design — _bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md, §§3–9
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml

## Notes
- Decision: S1 and S2 are done; their hosted JUnit target results are not standalone invocations or GA candidate proof.
- **RULED 2026-12-06 — attribution:** record the provider-requested model and provider-returned model separately; refuse an unapproved mismatch. Never retroactively authenticate or reclassify prior receipts. This is a policy ruling, not evidence that the fix has landed.
- The epic retrospective verdict remains rejected. **[OPEN]** Propose S3c (unknown-id refusal) as the post-GA slice to own the attribution fix because it addresses model identity refusal; the operator is accountable for deciding ownership. S3a–S9 remain unfiled and require the existing retrospective preflight and approval.
- Exit: `cargo test -p maos-bin --test manifest_model_pin_s1`.
- Exit: `cargo test -p maos-providers --test usage_s2`.
